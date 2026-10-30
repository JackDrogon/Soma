use std::fs::File;
use std::rc::Rc;

use bstr::BString;

use crate::command::CommandBorrow;
use crate::command::parser::CommandParseInput;
use crate::command::queue::queues::CommandQueues;
use crate::kernel::error::Result;
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::language::{CmdList, CmdParseFlags};
use crate::platform::log::LogBytes;
use crate::queue::{QueueState, QueueStateFlags, cmdq_get_command};
use crate::text::c_string_bytes;

/// Borrowed config origin and insertion context, without owning parser or queue state.
struct ConfigCommandSource<'a> {
    path: &'a [u8],
    client: Option<ClientKey>,
    item: Option<QueueItemId>,
    current: Option<&'a ResolvedTarget>,
    flags: CmdParseFlags,
}

/// Loads config text read on a client's behalf (`source-file`) after `item`.
/// Port of `load_cfg_from_buffer()`; parse errors are returned and recorded as causes.
/// Returns the new queue tail, or `None` for parse-only input without insertion.
pub(crate) fn load_cfg_from_buffer(
    command: CommandBorrow<'_>,
    contents: &[u8],
    path: &[u8],
    client: Option<ClientKey>,
    item: QueueItemId,
    current: &ResolvedTarget,
    flags: CmdParseFlags,
) -> Result<Option<QueueItemId>> {
    // Step 1: preserve the caller's insertion point and source for parser diagnostics.
    crate::log_debug!("loading {}", LogBytes::new(c_string_bytes(path)));
    let source = ConfigCommandSource {
        path,
        client,
        item: Some(item),
        current: Some(current),
        flags,
    };
    // Step 2: parse synchronously before admitting any commands.
    parse_config_buffer_commands(command, contents, source)
}

/// Parses an already-open startup file and submits commands at the original queue position.
/// Port of `load_cfg()`'s parsing stage; unreadable open files retain the parser's EOF semantics.
pub(super) fn parse_config_file_commands(
    command: CommandBorrow<'_>,
    file: File,
    path: &[u8],
    client: Option<ClientKey>,
    flags: CmdParseFlags,
) -> Result<Option<QueueItemId>> {
    // Step 1: compile the startup file with its original diagnostic and format context.
    let source = ConfigCommandSource {
        path,
        client,
        item: None,
        current: None,
        flags,
    };
    let mut input = config_parse_input(&source);
    let result = crate::command::parser::parse_config_file(command, file, &mut input);
    // Step 2: record errors or admit the compiled list unless parse-only.
    queue_config_commands(command, result, &input, &source)
}

/// Parses source-file bytes before releasing their diagnostic and insertion context.
/// Port of `load_cfg_from_buffer()`'s parsing stage.
fn parse_config_buffer_commands(
    command: CommandBorrow<'_>,
    contents: &[u8],
    source: ConfigCommandSource<'_>,
) -> Result<Option<QueueItemId>> {
    // Step 1: compile while the source bytes are still borrowed.
    let mut input = config_parse_input(&source);
    let result = crate::command::parser::parse_config(command, contents, &mut input);
    // Step 2: record errors before releasing the parser input, or submit the commands.
    queue_config_commands(command, result, &input, &source)
}

/// Keeps the config path, line origin and caller for diagnostics and `%if` expansion.
fn config_parse_input(source: &ConfigCommandSource<'_>) -> CommandParseInput {
    CommandParseInput {
        flags: source.flags,
        file: Some(BString::from(c_string_bytes(source.path))),
        line: 1,
        item: source.item,
        client: source.client,
        ..Default::default()
    }
}

/// Records parse errors or submits commands with fresh/copied state and the same `current_file`.
/// Port of the queue submission stages in `load_cfg()` and `load_cfg_from_buffer()`.
fn queue_config_commands(
    command: CommandBorrow<'_>,
    result: Result<Rc<CmdList>>,
    input: &CommandParseInput,
    source: &ConfigCommandSource<'_>,
) -> Result<Option<QueueItemId>> {
    // Step 1: rejected or parse-only input cannot enter a queue.
    let clients = command.clients();
    let list = match result {
        Ok(list) => list,
        Err(error) => {
            clients
                .config()
                .add_cause(&error);
            return Err(error);
        }
    };
    if input
        .flags
        .contains(CmdParseFlags::PARSE_ONLY)
    {
        return Ok(None);
    }

    // Step 2: copy the source state with a live current target, or start a clientless state.
    let state = match source.item {
        Some(item) => {
            let queues = CommandQueues::new(command);
            let state = queues
                .item(item)
                .state();
            let mux = command.mux();
            let registry = mux
                .mux()
                .borrow_registry();
            let current = source
                .current
                .copied()
                .unwrap_or_else(|| state.current_target());
            let current = registry
                .target_is_live(&current)
                .then_some(current);
            Rc::new(state.copy(current))
        }
        None => Rc::new(QueueState::new(None, None, QueueStateFlags::empty())),
    };
    state.add_format(b"current_file", |value| {
        value.bytes(
            input
                .file
                .as_ref()
                .expect("config input has a path"),
        )
    });

    // Step 3: preserve the source insertion point and return its new tail.
    let commands = cmdq_get_command(list, Some(state));
    let admission = clients.admission();
    let last_queued = match source.item {
        Some(item) => admission.insert_after(item, commands),
        None => admission.append(None, commands),
    };
    Ok(Some(last_queued))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::startup::load_cfg;
    use super::*;
    use crate::client::KeyEvent;
    use crate::command::queue::cmdq_next;
    use crate::command::table::CmdExec;
    use crate::command::target::{FindFlags, FindState};
    use crate::command::test_support::CommandFixture;
    use crate::command::test_support::{
        config_causes as stored_causes, config_scratch_directory as scratch_directory, has_no_identity,
    };
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::key::Key;
    use crate::kernel::queue_item::QueueFlow;
    use crate::language::test_support::command_from_spec;
    use crate::language::{ArgumentParseSpec, CmdEntryFlags, CommandId, CommandSpec, CommandTargetSpec};
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    static CHECK_STATE_ENTRY: CommandSpec = CommandSpec {
        id: CommandId::SourceFile,
        name: "check-source-state",
        description: "",
        alias: None,
        args: ArgumentParseSpec {
            template: "",
            lower: 0,
            upper: 0,
            cb: None,
        },
        usage: "",
        source: CommandTargetSpec::NONE,
        target: CommandTargetSpec::NONE,
        flags: CmdEntryFlags::empty(),
    };
    pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&CHECK_STATE_ENTRY, |_, ctx| {
        assert!(has_no_identity(&ctx.current_target()));
        assert_eq!(
            ctx.current_target()
                .index(),
            None
        );
        assert_eq!(
            ctx.current_target()
                .flags(),
            FindFlags::empty()
        );
        assert_eq!(ctx.flags(), QueueStateFlags::NO_HOOKS);
        assert_eq!(
            ctx.key_event()
                .key,
            Key::from_char('x')
        );
        Ok(QueueFlow::Normal)
    })];

    /// Given a source item's expired target, both inherited and explicit currents are cleared on copying.
    #[test]
    fn queued_source_commands_revalidate_expired_current() {
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            crate::command::test_support::initialize_options(owner.mux_borrow());
            let root = owner.shared_state();
            let core = root.as_ref();
            let mux = core.mux_borrow();
            let (window, pane, _) = crate::command::test_support::root::split_window(core, 80, 24);
            let session = crate::command::test_support::root::clients::session(core, b"source-current");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 7).unwrap();
            let mut current = FindState::default();
            mux.with_registry(|registry| current.fill_from_winlink_pane(registry, link, pane, FindFlags::QUIET));
            let event = KeyEvent {
                key: Key::from_char('x'),
                ..Default::default()
            };
            let state = mux.with_registry(|registry| {
                QueueState::new(current.live_snapshot(registry), Some(&event), QueueStateFlags::NO_HOOKS)
            });
            let parent =
                crate::command::parser::parse(core.command_borrow(), b"set-buffer parent", None).unwrap();
            let item = core
                .client_borrow()
                .admission()
                .append(None, cmdq_get_command(parent, Some(Rc::new(state))));
            let mut child = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                mux.widths(),
            );
            child.append(command_from_spec(&CHECK_STATE_ENTRY, Default::default(), None, 0, Default::default()));
            let child = Rc::new(child);
            let snapshot = current.snapshot();
            mux.with_registry_mut(|registry| registry.detach_session_indices(session));
            assert!(!current.is_valid(core.command_borrow()));
            for current in [None, Some(&snapshot)] {
                let source = ConfigCommandSource {
                    path: b"source-current.conf",
                    client: None,
                    item: Some(item),
                    current,
                    flags: CmdParseFlags::empty(),
                };
                let input = config_parse_input(&source);
                assert!(
                    queue_config_commands(core.command_borrow(), Ok(Rc::clone(&child)), &input, &source)
                        .unwrap()
                        .is_some()
                );
            }
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 3);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod parse_flags {
        use super::*;
        use crate::command::test_support::completed_item;

        /// Given invalid config commands, when loaded, then causes retain each location in input order.
        #[test]
        fn failures_keep_source_order() {
            let core = crate::command::test_support::test_core();
            let item = completed_item();
            let cases: [(&[u8], &[u8]); 2] = [
                (b"missing-\xfe", b"first-\xff.conf:1: unknown command: missing-\xfe"),
                (b"list-c", b"second.conf:1: ambiguous command: list-c, could be: list-clients, list-commands"),
            ];
            for ((source, _), path) in cases
                .iter()
                .zip([b"first-\xff.conf\0ignored".as_slice(), b"second.conf"])
            {
                assert!(
                    load_cfg_from_buffer(
                        core.command_borrow(),
                        source,
                        path,
                        None,
                        item,
                        &FindState::default().snapshot(),
                        CmdParseFlags::PARSE_ONLY
                    )
                    .is_err()
                );
            }
            assert_eq!(stored_causes(core.client_borrow()), cases.map(|(_, message)| message.to_vec()));
        }

        /// Given quiet parse-only input, when syntax fails, then quiet does not suppress the diagnostic.
        #[test]
        fn quiet_parse_only_still_reports_syntax_errors() {
            let core = crate::command::test_support::test_core();
            let item = completed_item();
            let result = load_cfg_from_buffer(
                core.command_borrow(),
                b"}",
                b"raw\xfe.conf",
                None,
                item,
                &FindState::default().snapshot(),
                CmdParseFlags::QUIET | CmdParseFlags::PARSE_ONLY,
            );
            assert!(result.is_err(), "quiet must not accept invalid syntax");
            assert_eq!(stored_causes(core.client_borrow()), [b"raw\xfe.conf:1: syntax error".to_vec()]);
        }

        /// Given verbose parse-only input, when loaded, then source lines print without queuing commands.
        #[test]
        fn verbose_parse_only_prints_each_source_line() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                crate::command::test_support::initialize_options(owner.mux_borrow());
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = crate::command::test_support::root::control::queued_client(core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let item = core
                    .client_borrow()
                    .admission()
                    .append(Some(client), crate::command::test_support::empty_command(core.client_borrow()));
                let result = load_cfg_from_buffer(
                    core.command_borrow(),
                    b"send-keys first\nsend-keys second",
                    b"verbose.conf",
                    Some(client),
                    item,
                    &FindState::default().snapshot(),
                    CmdParseFlags::PARSE_ONLY | CmdParseFlags::VERBOSE,
                );
                assert_eq!(result.unwrap(), None);
                assert_eq!(
                    crate::command::test_support::root::control::replies(core, client),
                    [b"verbose.conf:1: send-keys first".to_vec(), b"verbose.conf:2: send-keys second".to_vec()]
                );
                cmdq_next(core.command_borrow(), Some(client), &mut io);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given parse-only config text, when loaded, then neither assignments nor commands are committed.
        #[test]
        fn parse_only_buffer_returns_no_queued_item() {
            let core = crate::command::test_support::test_core();
            let item = completed_item();
            let result = load_cfg_from_buffer(
                core.command_borrow(),
                b"PIN=value\nsend-keys hello",
                b"pin.conf",
                None,
                item,
                &FindState::default().snapshot(),
                CmdParseFlags::PARSE_ONLY | CmdParseFlags::QUIET,
            );
            assert_eq!(result.unwrap(), None);
            let globals = core
                .mux_borrow()
                .globals();
            let environment = globals
                .global_environment()
                .borrow();
            assert!(
                environment
                    .find(b"PIN")
                    .is_none()
            );
            assert!(stored_causes(core.client_borrow()).is_empty());
        }
    }

    fn path_bytes(path: &Path) -> BString {
        BString::from(
            path.as_os_str()
                .as_bytes(),
        )
    }

    /// Loads `path` only to parse it, so nothing reaches the command queue.
    fn parse_only(core: &CommandFixture, path: &[u8], flags: CmdParseFlags) -> Result<()> {
        load_cfg(core.command_borrow(), path, None, flags | CmdParseFlags::PARSE_ONLY)
    }

    /// `path: <strerror text>`, the cause C recorded for a file it could not use.
    fn open_failure_cause(path: &[u8], reason: &[u8]) -> Vec<u8> {
        let mut expected = path.to_vec();
        expected.extend_from_slice(b": ");
        expected.extend_from_slice(reason);
        expected
    }

    /// A config open error preserves the raw path and strerror reason.
    #[test]
    fn an_unreadable_config_file_reports_its_path_and_reason() {
        let core = crate::command::test_support::test_core();
        let path = b"/nonexistent-soma-cfg/\xff.conf";
        let loaded = parse_only(&core, path, CmdParseFlags::empty());
        assert!(loaded.is_err(), "a missing config file must report failure");
        assert_eq!(
            stored_causes(core.client_borrow()),
            vec![open_failure_cause(path, b"No such file or directory")]
        );
    }

    /// Given a raw-byte symlink loop, when opened quietly, then its libc reason is still reported.
    #[test]
    fn a_symlink_loop_reports_its_raw_path_and_reason() {
        let core = crate::command::test_support::test_core();
        let directory = scratch_directory("symlink-loop");
        let path = directory.join(OsStr::from_bytes(b"loop-\xff"));
        std::os::unix::fs::symlink(&path, &path).unwrap();
        let path_bytes = path_bytes(&path);
        let loaded = parse_only(&core, &path_bytes, CmdParseFlags::QUIET);
        assert!(loaded.is_err(), "a symlink loop must not be skipped");
        let mut expected = path_bytes
            .as_slice()
            .to_vec();
        expected.extend_from_slice(b": Too many levels of symbolic links");
        assert_eq!(stored_causes(core.client_borrow()), vec![expected]);
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// Quiet loading skips only missing files, retaining any other open error.
    #[test]
    fn quiet_loading_skips_only_a_missing_file() {
        let core = crate::command::test_support::test_core();
        let directory = scratch_directory("quiet");
        let not_a_directory = directory.join("plain");
        std::fs::write(&not_a_directory, b"").expect("failed to write plain file");
        let beneath_a_file = path_bytes(&not_a_directory.join("tmux.conf"));
        assert!(parse_only(&core, b"/nonexistent-soma-cfg/tmux.conf", CmdParseFlags::QUIET).is_ok());
        assert!(stored_causes(core.client_borrow()).is_empty(), "a quiet missing file left a cause");
        assert!(parse_only(&core, &beneath_a_file, CmdParseFlags::QUIET).is_err());
        assert_eq!(
            stored_causes(core.client_borrow()),
            vec![open_failure_cause(&beneath_a_file, b"Not a directory")]
        );
        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// Files read 0xff as data, unlike buffer input; the stray brace on line two remains the error.
    #[test]
    fn a_config_file_is_read_as_unsigned_bytes() {
        let core = crate::command::test_support::test_core();
        let directory = scratch_directory("bytes");
        let config = directory.join("high\u{e9}.conf");
        std::fs::write(&config, b"set -g @soma-cfg-test 'a\xffb'\r\n}\n").expect("failed to write config");
        let path = path_bytes(&config);
        assert!(parse_only(&core, &path, CmdParseFlags::empty()).is_err());
        let mut expected = path.to_vec();
        expected.extend_from_slice(b":2: syntax error");
        assert_eq!(stored_causes(core.client_borrow()), vec![expected]);
        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }

    /// As with getc, a directory's read failure is EOF and loads as empty without a cause.
    #[test]
    fn an_unreadable_open_file_loads_as_empty() {
        let core = crate::command::test_support::test_core();
        let directory = scratch_directory("directory");
        assert_eq!(
            std::fs::read(&directory)
                .expect_err("reading a directory fails")
                .raw_os_error(),
            Some(rustix::io::Errno::ISDIR.raw_os_error())
        );
        assert!(parse_only(&core, &path_bytes(&directory), CmdParseFlags::empty()).is_ok());
        assert!(stored_causes(core.client_borrow()).is_empty(), "an unreadable file left a cause");
        std::fs::remove_dir_all(&directory).expect("failed to clean cfg scratch directory");
    }
}
