use std::io;

use bstr::{BStr, BString};
use soma_client::client_view::server_client_get_cwd;
use soma_client::file::client_file::ClientFileEvent;
use soma_client::file::client_files::ClientFiles;
use soma_command::command_borrow::CommandBorrow;
use soma_command::configuration::load::load_cfg_from_buffer;
use soma_command::pending::file_operation::FileOperation;
use soma_command::pending::source_file::SourceFileState;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_kernel::error::{ClientError, Error};
use soma_kernel::queue_item::QueueFlow;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_language::command::Command;
use soma_queue::continuation::Continuation;
use soma_queue::queue_item_batch::QueueItemBatch;
use soma_text::c_string::c_string_bytes;

/// Port of `cmd_source_file_complete()`: schedules cleanup after the last sourced command.
/// During initial config loading, drops the state immediately instead of queuing cleanup.
/// Otherwise marks a failed unattached client's exit status before transferring ownership to the callback.
fn cmd_source_file_complete(command: CommandBorrow<'_>, data: SourceFileState) {
    let clients = command.clients();
    if !clients
        .config()
        .is_finished()
    {
        data.release(command);
        return;
    }
    if data.failed()
        && let Some(key) = data.client()
    {
        clients.with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .expect("source-file retains its client");
            if client
                .session_key()
                .is_none()
            {
                client.set_exit_status(1);
            }
        });
    }
    let after = data.after();
    let token = command
        .source_files()
        .insert(data);
    let new_item = QueueItemBatch::continuation(
        b"cmd_source_file_complete_cb",
        Continuation::SourceFileDone {
            token,
        },
    );
    clients
        .admission()
        .insert_after(after, new_item);
}
/// Port of `cmd_source_file_done()`, called once for a file's terminal read event.
/// Reports I/O errors, parses nonempty successful reads, and records parse failures in the operation.
/// Chains the next read or schedules completion before continuing the original queue item; returns zero
/// because the callback does not consume bytes incrementally.
fn cmd_source_file_done(
    command: CommandBorrow<'_>,
    path: &BStr,
    result: io::Result<&[u8]>,
    mut data: SourceFileState,
) -> usize {
    let clients = command.clients();
    let item = data.item();
    let target = CommandQueues::new(command)
        .item(item)
        .target();
    if let Err(error) = result {
        let error = Error::from(ClientError::FileIo {
            path: BString::from(path),
            source: error,
        });
        CommandQueues::new(command)
            .item(item)
            .report(&error);
    } else if let Ok(buffer) = result
        && !buffer.is_empty()
    {
        match load_cfg_from_buffer(
            command,
            buffer,
            path,
            data.client(),
            data.after(),
            &target.snapshot(),
            data.flags(),
        ) {
            Err(_) => *data.failed_mut() = true,
            Ok(Some(last_queued)) => *data.after_mut() = last_queued,
            Ok(None) => {}
        }
    }
    *data.current_mut() += 1;
    if data.current()
        < data
            .files()
            .len()
    {
        let path = data.files()[data.current()].clone();
        let client = data.client();
        let operation = FileOperation::SourceFile {
            pending: Some(data),
        };
        let admission = ClientFiles::new(clients).read(client, &path, true);
        operation.admit(command, client, admission);
    } else {
        cmd_source_file_complete(command, data);
        clients
            .queue()
            .continue_item(item);
    };
    0
}

/// Consumes source-file's pending state exactly once, at its terminal file event.
pub(crate) fn on_file_source(
    command: CommandBorrow<'_>,
    pending: &mut Option<SourceFileState>,
    event: ClientFileEvent<'_>,
) -> usize {
    let ClientFileEvent::Done {
        path,
        result,
    } = event
    else {
        return 0;
    };
    cmd_source_file_done(
        command,
        path,
        result,
        pending
            .take()
            .expect("file completion runs once"),
    )
}
pub(crate) const CMD_SOURCE_FILE_EXEC: CmdExec = cmd_source_file_exec;
/// Port of `cmd_source_file_quote_for_glob()`: makes cwd bytes literal within a glob pattern.
/// Stops at the first NUL, escapes ASCII punctuation except `/`, and preserves non-ASCII bytes unchanged.
fn cmd_source_file_quote_for_glob(path: &[u8]) -> Vec<u8> {
    let path = c_string_bytes(path);
    let mut quoted = Vec::with_capacity(path.len() * 2);
    for &byte in path {
        if byte.is_ascii() && !byte.is_ascii_alphanumeric() && byte != b'/' {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }
    quoted
}
/// Port of `cmd_source_file_exec()`: expands source paths and starts sequential config reads.
/// Enforces nesting before retaining the client, preserves argument/glob order, and applies parse flags.
/// Returns Wait when reading starts, otherwise Normal or the reported nesting/glob error; quiet suppresses
/// unmatched-path errors. Completion owns the state until commands finish or initial config discards it.
fn cmd_source_file_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let mut data = SourceFileState::new(ctx.item_id(), ctx.client_key(), None);
    let client = data.client();
    // Step 1: enforce nesting and retain the caller before selecting parse policy or expanding paths.
    let control_client = data.begin(ctx)?;
    if arguments.flag_count(b'q') != 0 {
        *data.flags_mut() |= CmdParseFlags::QUIET;
    }
    if arguments.flag_count(b'n') != 0 {
        *data.flags_mut() |= CmdParseFlags::PARSE_ONLY;
    }
    let parse_flags = command.parse_flags();
    if !control_client && (arguments.flag_count(b'v') != 0 || parse_flags.contains(CmdParseFlags::VERBOSE)) {
        *data.flags_mut() |= CmdParseFlags::VERBOSE;
    }
    // Step 2: expand every path in order before any asynchronous read can execute sourced commands.
    let command_pack = ctx.command_borrow();
    let current_directory = server_client_get_cwd(command_pack.clients(), client, None);
    let cwd = cmd_source_file_quote_for_glob(&current_directory);
    let mut retval = data.collect_paths(command, ctx, &cwd);
    *data.failed_mut() = retval.is_err();
    // Step 3: transfer the original state to sequential read/completion callbacks, or finish immediately.
    if !data
        .files()
        .is_empty()
    {
        let path = data.files()[0].clone();
        let operation = FileOperation::SourceFile {
            pending: Some(data),
        };
        let admission = ClientFiles::new(command_pack.clients()).read(ctx.client_key(), &path, true);
        operation.admit(command_pack, ctx.client_key(), admission);
        retval = Ok(QueueFlow::Wait);
    } else {
        cmd_source_file_complete(command_pack, data);
    }
    retval
}

#[cfg(test)]
pub(crate) mod tests {
    mod source_file_state {
        use soma_kernel::error::Message;

        use super::super::{SourceFileState, cmd_source_file_complete};
        use crate::flow::source_file::cmd_source_file_quote_for_glob;
        use crate::test_fixtures::finish_loading;

        mod parse_options {
            use soma_command::parser;
            use soma_command::queue::queues::cmdq_next;
            use soma_queue::queue_item_batch::cmdq_get_command;

            use super::*;
            use crate::test_fixtures;

            /// Given a missing source path, when run without quiet, then its error is reported.
            #[test]
            fn a_missing_path_is_reported() {
                source_missing_path(false);
            }

            /// Given a missing source path, when run with quiet, then its error is suppressed.
            #[test]
            fn quiet_skips_missing_glob_paths_without_a_message() {
                source_missing_path(true);
            }

            // One role driver per test process: each case runs in its own test.
            fn source_missing_path(quiet: bool) {
                {
                    use soma_test_harness::local_runtime;
                    local_runtime::run_local(|| async {
                        // Given
                        let owner = test_fixtures::test_core();
                        let root = owner.shared_state();
                        let core = root.as_ref();
                        test_fixtures::initialize_options(owner.mux_borrow());
                        let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                        let mut io = driver.io_context();
                        finish_loading(core.command_borrow(), &mut io);
                        let message_log = core
                            .ui_borrow()
                            .message_log();
                        let messages_before = message_log
                            .newest_first()
                            .len();
                        let source = if quiet {
                            b"source-file -q /nonexistent-soma-source-flags/missing.conf".as_slice()
                        } else {
                            b"source-file /nonexistent-soma-source-flags/missing.conf".as_slice()
                        };
                        let list = parser::entry::parse(core.command_borrow(), source, None)
                            .unwrap_or_else(|error| panic!("{:?}", error.message()));
                        core.client_borrow()
                            .admission()
                            .append(None, cmdq_get_command(list, None));

                        // When
                        cmdq_next(core.command_borrow(), None, &mut io);

                        // Then
                        let messages = message_log.newest_first();
                        let texts: Vec<_> = messages
                            .iter()
                            .map(|message| &message.text)
                            .collect();
                        assert_eq!(
                            messages.len(),
                            messages_before + 1 + usize::from(!quiet),
                            "quiet={quiet}: {texts:?}"
                        );
                        assert_eq!(
                            messages
                                .last()
                                .unwrap()
                                .text,
                            [b"command: ".as_slice(), source].concat()
                        );
                        if !quiet {
                            let message = &messages[0];
                            assert_eq!(
                            message.text,
                            b"message: No such file or directory: /nonexistent-soma-source-flags/missing.conf"
                        );
                        }
                        driver
                            .shutdown()
                            .await
                            .unwrap();
                    })
                    .unwrap();
                }
            }
        }

        mod completion {
            use super::*;
            use crate::test_fixtures::completed_item;
            use crate::test_fixtures::root::clients::register_test_client;

            /// Given an unfinished config load, when source completion is discarded, then its extra client pin drops.
            #[test]
            fn unfinished_config_completion_releases_the_client() {
                use crate::test_fixtures;
                // Given
                let core = test_fixtures::shared_core();
                let clients = core.client_borrow();
                let client = register_test_client(&core, b"source");
                let pin = clients
                    .with_clients_mut(|clients| clients.retain(client))
                    .unwrap();
                let item = completed_item();
                let data = SourceFileState::new(item, Some(client), Some(pin));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                // When
                cmd_source_file_complete(core.command_borrow(), data);
                // Then
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
            }
        }

        mod glob_paths {
            use super::*;

            /// Given a cwd with glob syntax and non-UTF-8 bytes, when quoted, then only ASCII punctuation is escaped.
            #[test]
            fn punctuation_is_escaped_and_non_utf8_bytes_are_preserved() {
                // Given
                let path = b"/a-z_09/[x]/*?\\/\xff";

                // When
                let quoted = cmd_source_file_quote_for_glob(path);

                // Then
                assert_eq!(quoted, b"/a\\-z\\_09/\\[x\\]/\\*\\?\\\\/\xff", "quoted {quoted:?}");
            }

            /// Given a cwd containing NUL, when quoted, then the old C string boundary discards the tail.
            #[test]
            fn nul_ends_the_quoted_path() {
                // Given
                let path = b"/cwd\0ignored[*]";

                // When
                let quoted = cmd_source_file_quote_for_glob(path);

                // Then
                assert_eq!(quoted, b"/cwd", "quoted {quoted:?}");
            }
        }
    }
}
