use crate::client::file::{ClientFileEvent, ClientFiles};
use crate::client::{ClientView, server_client_get_cwd};
use crate::command::CommandBorrow;
use crate::command::configuration::{cfg_print_causes_by_id, load_cfg_from_buffer};
use crate::command::file_operations::FileOperation;
use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::format::format_single_from_target;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, ConfigError, Error, Result};
use crate::kernel::model_key::{ClientKey, ClientPin, SourceFileId, SourceFileKey};
use crate::kernel::owners::Owners;
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::queue_item::QueueItemId;
use crate::language::CmdParseFlags;
use crate::language::Command;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::glob::glob_matches;
use crate::platform::log::LogBytes;
use crate::queue::Continuation;
use crate::queue::QueueItemBatch;

use bstr::{BStr, BString};
use std::cell::RefCell;
use std::io;

/// Owned source-file operation spanning sequential file reads and the final queue callback.
/// Mirrors `struct cmd_source_file_data`; retains its client until completion or disposal.
/// `current` tracks the file being read, and `after` tracks the last inserted command to preserve file order.
pub(in crate::command) struct SourceFileState {
    item: QueueItemId,
    client: Option<ClientKey>,
    _client_pin: Option<ClientPin>,
    flags: CmdParseFlags,
    after: QueueItemId,
    /// A file failed to load; the client's exit status reports it.
    failed: bool,
    current: usize,
    files: Vec<BString>,
}

/// Command-owned source completions, with no cross-repository effects during shutdown.
#[derive(Default)]
pub struct SourceFiles {
    states: RefCell<Owners<SourceFileId, SourceFileCompletion>>,
}

/// The read callback transfers its existing pin to explicit ownership at queue admission.
struct SourceFileCompletion {
    data: SourceFileState,
    pin: Option<ClientPin>,
}

impl SourceFiles {
    /// Transfers the read-phase pin to explicit completion ownership before enqueueing the token.
    fn insert(&self, mut data: SourceFileState) -> SourceFileKey {
        let pin = data
            ._client_pin
            .take();
        let id = self
            .states
            .borrow_mut()
            .insert(Box::new(SourceFileCompletion {
                data,
                pin,
            }));
        SourceFileKey::new(id)
    }

    /// Retires the key and returns its owner before any depth, output or client-release effects.
    fn take(&self, token: SourceFileKey) -> Box<SourceFileCompletion> {
        self.states
            .borrow_mut()
            .remove(token.into_inner())
            .expect("source-file continuation is registered")
    }

    /// Cancels only ownership, without leaving source depth or printing causes, as capture drop did.
    pub(crate) fn cancel(&self, command: CommandBorrow<'_>, token: SourceFileKey) {
        self.take(token)
            .release(command);
    }
}

impl SourceFileCompletion {
    /// Releases the client before file/state bytes, outside all repository borrows.
    fn release(self, command: CommandBorrow<'_>) {
        if let Some(client) = self.pin {
            ClientView::new(command.clients(), client.client()).release_pin(client);
        }
    }
}

/// Port of `cmd_source_file_complete_cb()`: releases one nesting level after sourced commands run.
/// Prints accumulated config causes before dropping the state and its retained client; resumes normal flow.
pub(crate) fn complete_continuation(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    token: SourceFileKey,
) -> CmdResult {
    let completion = command
        .source_files()
        .take(token);
    let data = &completion.data;
    if let Some(key) = data.client {
        let depth = command
            .clients()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("source-file retains its client");
                client.leave_source_file()
            });
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    } else {
        let depth = command
            .command_state()
            .finish_source_file();
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    }
    cfg_print_causes_by_id(command, item);
    completion.release(command);
    Ok(QueueFlow::Normal)
}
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
    if data.failed
        && let Some(key) = data.client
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
    let after = data.after;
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
    let item = data.item;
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
            data.client,
            data.after,
            &target.snapshot(),
            data.flags,
        ) {
            Err(_) => data.failed = true,
            Ok(Some(last_queued)) => data.after = last_queued,
            Ok(None) => {}
        }
    }
    data.current += 1;
    if data.current
        < data
            .files
            .len()
    {
        let path = data.files[data.current].clone();
        let client = data.client;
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
pub(in crate::command) fn on_file_source(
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
impl SourceFileState {
    /// Initial config disposes the read owner without leaving depth or printing causes.
    fn release(mut self, command: CommandBorrow<'_>) {
        if let Some(pin) = self
            ._client_pin
            .take()
        {
            ClientView::new(command.clients(), pin.client()).release_pin(pin);
        }
    }

    /// Enters `cmd_source_file_exec()`'s nesting scope before taking its optional client pin.
    /// Reports whether that client uses control mode, which suppresses verbose source echoing.
    /// # Errors
    /// Reports and returns the nesting-limit error without incrementing depth or taking a pin.
    /// # Panics
    /// A supplied queue client must remain registered throughout admission.
    fn begin(&mut self, ctx: &CmdCtx<'_, '_>) -> Result<bool> {
        let command = ctx.command_borrow();
        let clients = command.clients();
        let Some(key) = self.client else {
            let depth = command
                .command_state()
                .begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT);
            let Some(depth) = depth else {
                let error = Error::from(ConfigError::ConfigFileNestingLimit);
                ctx.report(&error);
                return Err(error);
            };
            crate::log_debug!("cmd_source_file_exec: depth now {depth}");
            return Ok(false);
        };
        let depth = clients.with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .expect("queued client disappeared");
            if client.source_file_depth() >= CMD_SOURCE_FILE_DEPTH_LIMIT {
                return None;
            }
            Some((
                client.enter_source_file(),
                client
                    .flags()
                    .contains(ClientFlags::CONTROL),
            ))
        });
        let Some((depth, control)) = depth else {
            let error = Error::from(ConfigError::ConfigFileNestingLimit);
            ctx.report(&error);
            return Err(error);
        };
        crate::log_debug!("cmd_source_file_exec: depth now {depth}");
        self._client_pin = Some(
            clients
                .with_clients_mut(|clients| clients.retain(key))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin client")),
        );
        Ok(control)
    }

    /// Collects `cmd_source_file_exec()`'s paths in argument/glob order without starting any reads.
    /// All arguments are attempted; quiet refusals leave prior status intact and the last reported error wins.
    /// # Errors
    /// Reports glob failures unless quiet and returns the last such failure after all path expansions.
    /// # Panics
    /// Every positional path must be text, as required by the command's parser specification.
    fn collect_paths(&mut self, command: &Command, ctx: &CmdCtx<'_, '_>, cwd: &[u8]) -> CmdResult {
        let arguments = command.args();
        let command_pack = ctx.command_borrow();
        let mut retval = Ok(QueueFlow::Normal);
        for index in 0..arguments.count() {
            let original_path = arguments
                .string(index)
                .expect("source-file paths must be text");
            let expanded;
            let path = if arguments.flag_count(b'F') != 0 {
                expanded = format_single_from_target(command_pack.formats(), ctx.item_id(), original_path);
                expanded.as_slice()
            } else {
                original_path.as_ref()
            };
            if path == b"-" {
                self.add_path(BString::from(b"-"));
                continue;
            }
            // Absolute paths are used as given; relative paths join the quoted cwd.
            // `%s` stopped at the first NUL, and so does the C string builder.
            let pattern = if path.first() == Some(&b'/') {
                build_c_string(|output| output.bytes(path))
            } else {
                let relative = build_c_string(|output| output.bytes(path));
                build_c_string(|output| {
                    output.bytes(cwd);
                    output.bytes(b"/");
                    output.bytes(relative.as_bytes());
                })
            };
            crate::log_debug!("cmd_source_file_exec: {}", LogBytes::new(pattern.as_bytes()));
            if let Err(error) = self.append_glob_matches(pattern.as_bytes(), path)
                && !self
                    .flags
                    .contains(CmdParseFlags::QUIET)
            {
                ctx.report(&error);
                retval = Err(error);
            }
        }
        retval
    }

    /// Port of `cmd_source_file_add()`: logs and appends one owned path in source execution order.
    fn add_path(&mut self, path: BString) {
        crate::log_debug!("cmd_source_file_add: {}", LogBytes::new(&path));
        self.files
            .push(path);
    }

    /// Keeps source-file's existing printed errors without changing pending files on a failed expansion.
    fn append_glob_matches(&mut self, pattern: &[u8], path: &[u8]) -> Result<()> {
        let paths = glob_matches(pattern, path)?;
        for path in paths {
            self.add_path(path);
        }
        Ok(())
    }
}

pub const CMD_SOURCE_FILE_DEPTH_LIMIT: usize = 50;

pub(in crate::command) const CMD_SOURCE_FILE_EXEC: CmdExec = cmd_source_file_exec;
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
    let mut data = SourceFileState {
        item: ctx.item_id(),
        client: ctx.client_key(),
        _client_pin: None,
        flags: CmdParseFlags::empty(),
        after: ctx.item_id(),
        failed: false,
        current: 0,
        files: Vec::new(),
    };
    let client = data.client;
    // Step 1: enforce nesting and retain the caller before selecting parse policy or expanding paths.
    let control_client = data.begin(ctx)?;
    if arguments.flag_count(b'q') != 0 {
        data.flags |= CmdParseFlags::QUIET;
    }
    if arguments.flag_count(b'n') != 0 {
        data.flags |= CmdParseFlags::PARSE_ONLY;
    }
    let parse_flags = command.parse_flags();
    if !control_client && (arguments.flag_count(b'v') != 0 || parse_flags.contains(CmdParseFlags::VERBOSE)) {
        data.flags |= CmdParseFlags::VERBOSE;
    }
    // Step 2: expand every path in order before any asynchronous read can execute sourced commands.
    let command_pack = ctx.command_borrow();
    let current_directory = server_client_get_cwd(command_pack.clients(), client, None);
    let cwd = cmd_source_file_quote_for_glob(&current_directory);
    let mut retval = data.collect_paths(command, ctx, &cwd);
    data.failed = retval.is_err();
    // Step 3: transfer the original state to sequential read/completion callbacks, or finish immediately.
    if !data
        .files
        .is_empty()
    {
        let path = data.files[0].clone();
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
    use super::*;
    use crate::command::queue::cmdq_next;

    /// Token execution leaves depth before release; cancellation only disposes ownership, as before.
    #[test]
    fn source_token_execution_and_cancellation_release_records_and_pins_at_their_boundaries() {
        crate::app::driver::run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let command = core.command_borrow();
            let clients = core.client_borrow();
            let client = crate::client::test_support::register_test_client(&core, b"source-owner");
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            for execute in [false, true] {
                let anchor = clients
                    .admission()
                    .append(Some(client), crate::command::test_support::empty_command(&core));
                let pin = clients
                    .with_clients_mut(|clients| clients.retain(client))
                    .unwrap();
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .enter_source_file()
                });
                let data = SourceFileState {
                    item: anchor,
                    client: Some(client),
                    _client_pin: None,
                    flags: CmdParseFlags::empty(),
                    after: anchor,
                    failed: false,
                    current: 0,
                    files: Vec::new(),
                };
                let states = command.source_files();
                let id = states
                    .states
                    .borrow_mut()
                    .insert(Box::new(SourceFileCompletion {
                        data,
                        pin: Some(pin),
                    }));
                let token = SourceFileKey::new(id);
                let batch = QueueItemBatch::continuation(
                    b"cmd_source_file_complete_cb",
                    Continuation::SourceFileDone {
                        token,
                    },
                );
                assert_eq!(
                    states
                        .states
                        .borrow()
                        .keys()
                        .count(),
                    1
                );
                if execute {
                    clients
                        .admission()
                        .append(Some(client), batch);
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 2);
                } else {
                    CommandQueues::new(command).discard_batch(batch);
                    assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                }
                assert_eq!(
                    states
                        .states
                        .borrow()
                        .keys()
                        .count(),
                    0
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                let depth = clients.with_clients(|clients| {
                    clients
                        .client(client)
                        .unwrap()
                        .source_file_depth()
                });
                assert_eq!(depth, usize::from(!execute));
                if !execute {
                    clients.with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .leave_source_file()
                    });
                }
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod source_file_state {
        use super::super::{BString, CmdParseFlags, SourceFileState, cmd_source_file_complete};
        use crate::command::flow::source_file::{CMD_SOURCE_FILE_DEPTH_LIMIT, cmd_source_file_quote_for_glob};
        use crate::config::test_support::finish_loading;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::error::Message;
        use crate::platform::bytes::build_c_string;

        mod parse_options {
            use super::*;
            use crate::client::test_support::{self, create_client_from_fd};
            use crate::command::queue::cmdq_next;
            use crate::queue::cmdq_get_command;
            use crate::server::set_client_session;

            /// Given a config assignment and command, when sourced with -n, then neither changes the environment.
            #[test]
            fn parse_only_does_not_commit_assignments_or_commands() {
                source_parse_only(false, false);
            }

            /// Given a config command, when sourced with -nv, then its source line prints without execution.
            #[test]
            fn verbose_parse_only_prints_the_source_line() {
                source_parse_only(true, false);
            }

            /// Given a verbose parent command, when it sources with -n, then the child inherits verbose output.
            #[test]
            fn parse_only_inherits_verbose_from_the_parent() {
                source_parse_only(false, true);
            }

            /// Sources a real local file through the queue and deferred file completion.
            fn source_parse_only(verbose: bool, inherited_verbose: bool) {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    crate::command::test_support::initialize_options(&owner);
                    let root = owner.shared_state();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let directory = std::path::Path::new(env!("SOMA_REPO_ROOT"))
                        .join("_ref/tmp")
                        .join(format!("source-parse-options-{}", std::process::id()));
                    std::fs::create_dir_all(&directory).unwrap();
                    let path = directory.join("input.conf");
                    std::fs::write(&path, b"SOURCE_PIN=assignment\nset-environment -g SOURCE_PIN command\n")
                        .unwrap();
                    let core = root.as_ref();
                    let command = core.command_borrow();
                    let mux = core.mux_borrow();
                    let globals = mux.globals();
                    let session = test_support::session(core, b"source-flags");
                    let window =
                        crate::server::window_lifecycle::create_window(core.server_borrow(), 300, 24, 0, 0);
                    let pane = crate::server::pane_create::add_pane(
                        core.server_borrow(),
                        window,
                        None,
                        0,
                        Default::default(),
                    );
                    mux.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_active(Some(pane))
                    });
                    crate::server::layout_fix::init(core.server_borrow(), window, pane);
                    let link =
                        crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link))
                    });
                    let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                    let client = create_client_from_fd(core, socket.into(), &mut driver.io_context());
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            clients
                                .client_mut(client)
                                .unwrap()
                                .apply_flags(ClientFlags::ATTACHED, ClientFlags::empty());
                        });
                    set_client_session(core.server_borrow(), client, Some(session));
                    {
                        let mut io = driver.io_context();
                        finish_loading(core, &mut io);
                        globals
                            .global_environment()
                            .borrow_mut()
                            .set(b"SOURCE_PIN", b"original", false);
                        let source =
                            format!("source-file -n{} '{}'", if verbose { "v" } else { "" }, path.display());
                        let mut input = crate::command::parser::CommandParseInput {
                            flags: if inherited_verbose {
                                CmdParseFlags::VERBOSE
                            } else {
                                CmdParseFlags::empty()
                            },
                            ..Default::default()
                        };
                        let list = crate::command::parser::parse(command, source.as_bytes(), Some(&mut input))
                            .unwrap_or_else(|error| panic!("{:?}", error.message()));
                        core.client_borrow()
                            .admission()
                            .append(Some(client), cmdq_get_command(list, None));

                        // When
                        cmdq_next(command, Some(client), &mut io);
                    }
                    driver.dispatch_file_work(&mut 16);
                    {
                        let mut io = driver.io_context();
                        cmdq_next(command, Some(client), &mut io);

                        // Then
                        let environment = globals
                            .global_environment()
                            .borrow();
                        assert_eq!(
                            environment
                                .find(b"SOURCE_PIN")
                                .unwrap()
                                .value(),
                            Some(BString::from("original"))
                        );
                        let expected = format!("{}:2: set-environment -g SOURCE_PIN command", path.display());
                        let screens = core
                            .server_borrow()
                            .visible_screens();
                        let lines = screens
                            .read(pane, |screen| {
                                (0..24)
                                    .filter_map(|y| {
                                        screen
                                            .grid()
                                            .line_text(y)
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap();
                        assert_eq!(
                            lines
                                .iter()
                                .any(|line| line
                                    .to_bytes()
                                    .windows(expected.len())
                                    .any(|bytes| bytes == expected.as_bytes())),
                            verbose || inherited_verbose,
                            "verbose output expected: {expected}; screen: {lines:?}"
                        );
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                    std::fs::remove_dir_all(directory).unwrap();
                })
                .unwrap();
            }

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
                    crate::app::driver::run_role(|| async {
                        // Given
                        let owner = crate::app::core::test_support::test_core();
                        let root = owner.shared_state();
                        let core = root.as_ref();
                        crate::command::test_support::initialize_options(&owner);
                        let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                        let mut io = driver.io_context();
                        finish_loading(core, &mut io);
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
                        let list = crate::command::parser::parse(core.command_borrow(), source, None)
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
            use crate::client::test_support::register_test_client;
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::completed_item;
            use crate::queue::cmdq_get_command;
            use std::os::unix::ffi::OsStrExt;

            /// Given the nesting limit, when sourcing another file, then one refusal is reported before any read.
            #[test]
            fn nesting_limit_reported() {
                crate::app::driver::run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let command = core.command_borrow();
                    crate::command::test_support::initialize_options(&owner);
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let mut io = driver.io_context();
                    finish_loading(core, &mut io);
                    for _ in 0..CMD_SOURCE_FILE_DEPTH_LIMIT {
                        assert!(
                            command
                                .command_state()
                                .begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT)
                                .is_some()
                        );
                    }
                    let list = crate::command::parser::parse(command, b"source-file /unused.conf", None)
                        .unwrap_or_else(|error| panic!("{:?}", error.message()));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));

                    cmdq_next(command, None, &mut io);

                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), 2);
                    assert_eq!(messages[0].text, b"message: too many nested files");
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given a directory source, when its read fails, then the raw path follows its OS reason once.
            #[test]
            fn read_failure_reports_raw_path() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let command = core.command_borrow();
                    crate::command::test_support::initialize_options(&owner);
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let directory = std::path::Path::new(env!("SOMA_REPO_ROOT"))
                        .join("_ref/tmp")
                        .join(format!("source-read-failure-{}", std::process::id()));
                    // The command parser splits a quoted word at an invalid UTF-8 byte, so the name stays ASCII.
                    let path = directory.join(std::ffi::OsStr::from_bytes(b"raw.conf"));
                    std::fs::create_dir_all(&path).unwrap();
                    let mut source = b"source-file -n '".to_vec();
                    source.extend_from_slice(
                        path.as_os_str()
                            .as_bytes(),
                    );
                    source.push(b'\'');
                    // When
                    {
                        let mut io = driver.io_context();
                        finish_loading(core, &mut io);
                        let list = crate::command::parser::parse(command, &source, None)
                            .unwrap_or_else(|error| panic!("{:?}", error.message()));
                        core.client_borrow()
                            .admission()
                            .append(None, cmdq_get_command(list, None));
                        cmdq_next(command, None, &mut io);
                    }
                    driver.dispatch_file_work(&mut 16);
                    // Then
                    let mut io = driver.io_context();
                    cmdq_next(command, None, &mut io);
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    // The command's own `command:` entry, then the one report.
                    assert_eq!(messages.len(), 2);
                    let mut expected = b"message: Is a directory: ".to_vec();
                    expected.extend_from_slice(
                        path.as_os_str()
                            .as_bytes(),
                    );
                    assert_eq!(messages[0].text, expected);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                    std::fs::remove_dir_all(directory).unwrap();
                })
                .unwrap();
            }

            /// Given an unfinished config load, when source completion is discarded, then its extra client pin drops.
            #[test]
            fn unfinished_config_completion_releases_the_client() {
                // Given
                let core = crate::app::core::test_support::shared_core();
                let clients = core.client_borrow();
                let client = register_test_client(&core, b"source");
                let pin = clients
                    .with_clients_mut(|clients| clients.retain(client))
                    .unwrap();
                let item = completed_item();
                let data = SourceFileState {
                    item,
                    client: Some(client),
                    _client_pin: Some(pin),
                    flags: CmdParseFlags::empty(),
                    after: item,
                    failed: false,
                    current: 0,
                    files: Vec::new(),
                };
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                // When
                cmd_source_file_complete(core.command_borrow(), data);
                // Then
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
            }
        }

        mod glob_paths {
            use super::*;
            use crate::command::test_support::completed_item;
            use std::os::unix::ffi::OsStrExt;

            /// Given files, hidden paths and raw names, when expanded, then glob sorts, unescapes and keeps bytes.
            #[test]
            fn ordered_matches_and_refusals() {
                // Given
                let root = std::path::Path::new(env!("SOMA_REPO_ROOT"))
                    .join("_ref/tmp")
                    .join(format!("source-glob-{}", std::process::id()));
                std::fs::create_dir_all(&root).expect("create isolated glob directory");
                struct Cleanup(std::path::PathBuf);
                impl Drop for Cleanup {
                    fn drop(&mut self) {
                        std::fs::remove_dir_all(&self.0).expect("remove isolated glob directory");
                    }
                }
                let _cleanup = Cleanup(root.clone());
                for name in [b"z.conf".as_slice(), b"a.conf", b"raw-\xff.conf", b".hidden.conf", b"literal*.txt"]
                {
                    std::fs::write(root.join(std::ffi::OsStr::from_bytes(name)), b"").unwrap();
                }
                let item = completed_item();
                let mut state = SourceFileState {
                    item,
                    client: None,
                    _client_pin: None,
                    flags: CmdParseFlags::empty(),
                    after: item,
                    failed: false,
                    current: 0,
                    files: Vec::new(),
                };
                let pattern = |suffix: &[u8]| {
                    build_c_string(|out| {
                        out.bytes(
                            root.as_os_str()
                                .as_bytes(),
                        );
                        out.bytes(b"/");
                        out.bytes(suffix);
                    })
                };
                // When
                assert!(
                    state
                        .append_glob_matches(pattern(b"*.conf").as_bytes(), b"*.conf")
                        .is_ok()
                );
                // Then
                let expected: Vec<BString> = [b"a.conf".as_slice(), b"raw-\xff.conf", b"z.conf"]
                    .iter()
                    .map(|name| {
                        BString::from(
                            root.join(std::ffi::OsStr::from_bytes(name))
                                .as_os_str()
                                .as_bytes(),
                        )
                    })
                    .collect();
                assert_eq!(state.files, expected);
                assert!(
                    state
                        .append_glob_matches(pattern(b"literal\\*.txt").as_bytes(), b"literal\\*.txt")
                        .is_ok()
                );
                assert_eq!(
                    state
                        .files
                        .last()
                        .unwrap()
                        .as_slice(),
                    root.join("literal*.txt")
                        .as_os_str()
                        .as_bytes()
                );
                let count = state
                    .files
                    .len();
                assert_eq!(
                    {
                        state
                            .append_glob_matches(pattern(b"missing*").as_bytes(), b"missing*")
                            .unwrap_err()
                            .message()
                    },
                    b"No such file or directory: missing*"
                );
                assert_eq!(
                    state
                        .files
                        .len(),
                    count,
                    "no-match must not append the pattern"
                );
            }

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
