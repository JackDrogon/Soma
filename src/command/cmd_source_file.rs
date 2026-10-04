use crate::app::core::CoreState;
use crate::app::file::{ClientFileEvent, ClientFiles};
use crate::app::log::LogBytes;
use crate::app::server_client::{ClientFlags, ClientView, server_client_get_cwd};
use crate::command::cmd::Command;
use crate::command::cmd_parse::CmdParseFlags;
use crate::command::cmd_queue::{QueueItemBatch, QueueItemId, RetainedClient};
use crate::command::command_queues::CommandQueues;
use crate::config::cfg::{ConfigState, cfg_print_causes_by_id, load_cfg_from_buffer};
use crate::error::{ClientError, ConfigError, Error};
use crate::format::format_single_from_target;
use crate::mux::model::ClientKey;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::osdep_linux::glob_matches;

use bstr::{BStr, BString};
use std::io;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

struct SourceFileState {
    item: QueueItemId,
    client: Option<ClientKey>,
    _client_pin: Option<RetainedClient>,
    flags: CmdParseFlags,
    after: QueueItemId,
    /// A file failed to load; the client's exit status reports it.
    failed: bool,
    current: usize,
    files: Vec<BString>,
}

pub const CMD_SOURCE_FILE_DEPTH_LIMIT: usize = 50;
use crate::command::cmd::{CmdEntryFlags, CmdFlow, CmdResult};
use crate::command::cmd_queue::CommandState;
pub static CMD_SOURCE_FILE_ENTRY: CommandEntry = CommandEntry {
    name: c"source-file",
    alias: Some(c"source"),
    args: ArgumentParseSpec {
        template: c"t:Fnqv",
        lower: 1,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-Fnqv] [-t target-pane] path ...",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_source_file_exec,
};
fn cmd_source_file_complete_cb(
    item: QueueItemId,
    data: SourceFileState,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let core = io.core();
    if let Some(key) = data.client {
        let depth = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("source-file retains its client");
            client.leave_source_file()
        });
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    } else {
        let depth = core.with_command_state(CommandState::finish_source_file);
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    }
    cfg_print_causes_by_id(core, item);
    drop(data);
    Ok(CmdFlow::Normal)
}
fn cmd_source_file_complete(core: &CoreState, data: SourceFileState) {
    if !core.with_config_state(ConfigState::is_finished) {
        return;
    }
    if data.failed
        && let Some(key) = data.client
    {
        core.with_registry_mut(|registry| {
            let client = registry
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
    let new_item = QueueItemBatch::callback(b"cmd_source_file_complete_cb", move |item, io| {
        cmd_source_file_complete_cb(item, data, io)
    });
    core.command_queues()
        .insert_after(after, new_item);
}
fn cmd_source_file_done(
    core: &CoreState,
    path: &BStr,
    result: io::Result<&[u8]>,
    mut data: SourceFileState,
) -> usize {
    let item = data.item;
    let target = CommandQueues::new(core)
        .item(item)
        .target();
    if let Err(error) = result {
        let error = Error::from(ClientError::FileIo {
            path: BString::from(path),
            source: error,
        });
        CommandQueues::new(core)
            .item(item)
            .report(&error);
    } else if let Ok(buffer) = result
        && !buffer.is_empty()
    {
        match load_cfg_from_buffer(core, buffer, path, data.client, data.after, &target, data.flags) {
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
        let mut pending = Some(data);
        ClientFiles::new(core).read(
            client,
            &path,
            Some(Box::new(move |core, _client, event| {
                let ClientFileEvent::Done {
                    path,
                    result,
                } = event
                else {
                    return 0;
                };
                cmd_source_file_done(
                    core,
                    path,
                    result,
                    pending
                        .take()
                        .expect("file completion runs once"),
                )
            })),
        );
    } else {
        cmd_source_file_complete(core, data);
        CommandQueues::new(core).continue_item(item);
    };
    0
}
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
fn cmd_source_file_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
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
    let mut retval = Ok(CmdFlow::Normal);
    let control_client = if let Some(key) = client {
        let depth = ctx
            .core()
            .with_registry_mut(|registry| {
                let client = registry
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
        ClientView::new(ctx.core(), key).retain();
        data._client_pin = Some(RetainedClient::from_retained(ctx.core(), key));
        control
    } else {
        let depth = ctx
            .core()
            .with_command_state(|state| state.begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT));
        let Some(depth) = depth else {
            let error = Error::from(ConfigError::ConfigFileNestingLimit);
            ctx.report(&error);
            return Err(error);
        };
        crate::log_debug!("cmd_source_file_exec: depth now {depth}");
        false
    };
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
    let current_directory = server_client_get_cwd(ctx.core(), client, None);
    let cwd = cmd_source_file_quote_for_glob(&current_directory);
    for index in 0..arguments.count() {
        let original_path = arguments
            .string(index)
            .expect("source-file paths must be text");
        let expanded;
        let path = if arguments.flag_count(b'F') != 0 {
            expanded = format_single_from_target(ctx.core(), ctx.item_id(), original_path);
            expanded.as_slice()
        } else {
            original_path.as_ref()
        };
        if path == b"-" {
            data.add_path(BString::from(b"-"));
        } else {
            // Absolute paths are used as given; relative paths join the quoted cwd.
            // `%s` stopped at the first NUL, and so does the C string builder.
            let pattern = if path.first() == Some(&b'/') {
                build_c_string(|output| output.bytes(path))
            } else {
                let relative = build_c_string(|output| output.bytes(path));
                build_c_string(|output| {
                    output.bytes(&cwd);
                    output.bytes(b"/");
                    output.bytes(relative.as_bytes());
                })
            };
            crate::log_debug!("cmd_source_file_exec: {}", LogBytes::new(pattern.as_bytes()));
            if let Err(error) = data.append_glob_matches(pattern.as_bytes(), path)
                && !data
                    .flags
                    .contains(CmdParseFlags::QUIET)
            {
                ctx.report(&error);
                retval = Err(error);
            }
        }
    }
    data.failed = retval.is_err();
    if !data
        .files
        .is_empty()
    {
        let path = data.files[0].clone();
        let mut pending = Some(data);
        ClientFiles::new(ctx.core()).read(
            ctx.client_key(),
            &path,
            Some(Box::new(move |core, _client, event| {
                let ClientFileEvent::Done {
                    path,
                    result,
                } = event
                else {
                    return 0;
                };
                cmd_source_file_done(
                    core,
                    path,
                    result,
                    pending
                        .take()
                        .expect("file completion runs once"),
                )
            })),
        );
        retval = Ok(CmdFlow::Wait);
    } else {
        cmd_source_file_complete(ctx.core(), data);
    }
    retval
}

impl SourceFileState {
    fn add_path(&mut self, path: BString) {
        crate::log_debug!("cmd_source_file_add: {}", LogBytes::new(&path));
        self.files
            .push(path);
    }

    /// Keeps source-file's existing printed errors without changing pending files on a failed expansion.
    fn append_glob_matches(&mut self, pattern: &[u8], path: &[u8]) -> crate::error::Result<()> {
        let paths = glob_matches(pattern, path)?;
        for path in paths {
            self.add_path(path);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;

    mod parse_options {
        use super::*;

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
                let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("_ref/tmp")
                    .join(format!("source-parse-options-{}", std::process::id()));
                std::fs::create_dir_all(&directory).unwrap();
                let path = directory.join("input.conf");
                std::fs::write(&path, b"SOURCE_PIN=assignment\nset-environment -g SOURCE_PIN command\n")
                    .unwrap();
                let core = root.as_ref();
                let session = crate::app::server_client::test_support::session(core, b"source-flags");
                let window = core
                    .windows()
                    .create_window(300, 24, 0, 0);
                let pane = core
                    .panes()
                    .add(window, None, 0, Default::default());
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
                crate::mux::layout::layout_init(core, window, pane);
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                core.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link))
                });
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                let client = crate::app::server_client::create_client_from_fd(core, socket.into(), &mut driver);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::ATTACHED, ClientFlags::empty());
                });
                ClientView::new(core, client).set_session(Some(session));
                {
                    let mut io = driver.io_context();
                    crate::config::cfg::test_support::finish_loading(&mut io);
                    let core = io.core();
                    core.global_environment()
                        .borrow_mut()
                        .set(b"SOURCE_PIN", b"original", false);
                    let source =
                        format!("source-file -n{} '{}'", if verbose { "v" } else { "" }, path.display());
                    let mut input = crate::command::cmd_parse::CommandParseInput {
                        flags: if inherited_verbose {
                            CmdParseFlags::VERBOSE
                        } else {
                            CmdParseFlags::empty()
                        },
                        ..Default::default()
                    };
                    let list = crate::command::cmd::CmdList::parse(core, source.as_bytes(), Some(&mut input))
                        .unwrap_or_else(|error| panic!("{:?}", error.message()));
                    core.command_queues()
                        .append(Some(client), crate::command::cmd_queue::cmdq_get_command(list, None));

                    // When
                    crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
                }
                crate::app::file::file_dispatch(&mut driver, &mut 16);
                {
                    let mut io = driver.io_context();
                    crate::command::cmd_queue::cmdq_next(Some(client), &mut io);

                    // Then
                    let core = io.core();
                    let environment = core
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
                    let lines = core.with_registry(|registry| {
                        registry
                            .pane(pane)
                            .unwrap()
                            .with_screen(|screen| {
                                (0..24)
                                    .filter_map(|y| {
                                        screen
                                            .grid()
                                            .line_text(y)
                                    })
                                    .collect::<Vec<_>>()
                            })
                    });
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
                    crate::command::test_support::initialize_options(&owner);
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let mut io = driver.io_context();
                    crate::config::cfg::test_support::finish_loading(&mut io);
                    let messages_before = crate::app::server_actions::ServerActions::new(io.core())
                        .messages_newest_first()
                        .len();
                    let source = if quiet {
                        b"source-file -q /nonexistent-soma-source-flags/missing.conf".as_slice()
                    } else {
                        b"source-file /nonexistent-soma-source-flags/missing.conf".as_slice()
                    };
                    let list = crate::command::cmd::CmdList::parse(io.core(), source, None)
                        .unwrap_or_else(|error| panic!("{:?}", error.message()));
                    io.core()
                        .command_queues()
                        .append(None, crate::command::cmd_queue::cmdq_get_command(list, None));

                    // When
                    crate::command::cmd_queue::cmdq_next(None, &mut io);

                    // Then
                    let messages =
                        crate::app::server_actions::ServerActions::new(io.core()).messages_newest_first();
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
        use std::os::unix::ffi::OsStrExt;

        /// Given the nesting limit, when sourcing another file, then one refusal is reported before any read.
        #[test]
        fn nesting_limit_reported() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                crate::config::cfg::test_support::finish_loading(&mut io);
                let core = io.core();
                for _ in 0..CMD_SOURCE_FILE_DEPTH_LIMIT {
                    assert!(
                        core.with_command_state(|state| state.begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT))
                            .is_some()
                    );
                }
                let list = crate::command::cmd::CmdList::parse(core, b"source-file /unused.conf", None)
                    .unwrap_or_else(|error| panic!("{:?}", error.message()));
                core.command_queues()
                    .append(None, crate::command::cmd_queue::cmdq_get_command(list, None));

                crate::command::cmd_queue::cmdq_next(None, &mut io);

                let messages = crate::app::server_actions::ServerActions::new(io.core()).messages_newest_first();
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
                crate::command::test_support::initialize_options(&owner);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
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
                    crate::config::cfg::test_support::finish_loading(&mut io);
                    let core = io.core();
                    let list = crate::command::cmd::CmdList::parse(core, &source, None)
                        .unwrap_or_else(|error| panic!("{:?}", error.message()));
                    core.command_queues()
                        .append(None, crate::command::cmd_queue::cmdq_get_command(list, None));
                    crate::command::cmd_queue::cmdq_next(None, &mut io);
                }
                crate::app::file::file_dispatch(&mut driver, &mut 16);
                // Then
                let mut io = driver.io_context();
                crate::command::cmd_queue::cmdq_next(None, &mut io);
                let messages = crate::app::server_actions::ServerActions::new(io.core()).messages_newest_first();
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
            let client = crate::app::server_client::test_support::register_test_client(&core, b"source");
            ClientView::new(&core, client).retain();
            let item = crate::command::cmd_queue::test_support::completed_item();
            let data = SourceFileState {
                item,
                client: Some(client),
                _client_pin: Some(RetainedClient::from_retained(&core, client)),
                flags: CmdParseFlags::empty(),
                after: item,
                failed: false,
                current: 0,
                files: Vec::new(),
            };
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(2));
            // When
            cmd_source_file_complete(&core, data);
            // Then
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(1));
        }
    }

    mod glob_paths {
        use super::*;
        use std::os::unix::ffi::OsStrExt;

        /// Given files, hidden paths and raw names, when expanded, then glob sorts, unescapes and keeps bytes.
        #[test]
        fn ordered_matches_and_refusals() {
            // Given
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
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
            for name in [b"z.conf".as_slice(), b"a.conf", b"raw-\xff.conf", b".hidden.conf", b"literal*.txt"] {
                std::fs::write(root.join(std::ffi::OsStr::from_bytes(name)), b"").unwrap();
            }
            let item = crate::command::cmd_queue::test_support::completed_item();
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
