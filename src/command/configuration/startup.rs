use super::causes::cfg_show_causes;
use super::load::parse_config_file_commands;
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::config::ConfigState;
use crate::kernel::error::{ConfigError, Error, Result};
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;
use crate::language::CmdParseFlags;
use crate::platform::log::LogBytes;
use crate::text::c_string_bytes;
use bstr::BString;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;

/// Marks startup complete once and shows causes before queue continuation and history loading.
/// Port of `cfg_done()`'s completion and display stages.
pub(crate) fn finish_startup(command: CommandBorrow<'_>) -> bool {
    // Step 1: publish completion before cause display can reenter.
    if !command
        .clients()
        .config()
        .mark_finished()
    {
        return false;
    }
    // Step 2: retain the wait identity until cause display finishes.
    cfg_show_causes(command, None);
    true
}

/// Takes the waiting identity only after completion has displayed its causes.
/// Port of `cfg_done()`'s wait release stage; continuation itself remains in the queue executor.
pub(crate) fn take_startup_wait(state: &ConfigState) -> Option<QueueItemId> {
    state.take_wait_item()
}

/// Loads the config files named at startup.
/// Port of `start_cfg()`; called before the first client's commands enter its queue.
/// Queues file commands globally in path order, retains errors and appends completion after all files.
pub fn start_cfg(command: CommandBorrow<'_>) {
    // Step 1: block the initial client before MSG_COMMAND, including a replacement initial client.
    let clients = command.clients();
    let config = clients.config();
    let cfg_client = clients.with_clients(|clients| {
        clients
            .client_keys()
            .first()
            .copied()
    });
    clients
        .mux()
        .globals()
        .set_cfg_client(cfg_client);
    let queues = CommandQueues::new(command);
    if let Some(client) = cfg_client {
        let item = queues.queue_startup_barrier(client);
        config.set_wait_item(item);
    }

    // Step 2: replacement clients still wait, but startup files must run only once.
    if !config.mark_started() {
        return;
    }
    let (files, quiet) = (config.files(), config.quiet());
    let mut flags = CmdParseFlags::empty();
    flags.set(CmdParseFlags::QUIET, quiet);
    for path in files {
        // A file that fails has queued its cause; the rest still load.
        let _ = load_cfg(command, &path, cfg_client, flags);
    }

    // Step 3: completion follows every startup file on the global queue.
    queues.queue_startup_done();
}

/// Loads a config file into the global queue; quiet mode skips only missing files.
/// Port of `load_cfg()`; file-open and parse errors are both returned and appended to deferred causes.
/// Parse-only mode validates the file without queueing commands.
pub(super) fn load_cfg(
    command: CommandBorrow<'_>,
    path: &[u8],
    client: Option<ClientKey>,
    flags: CmdParseFlags,
) -> Result<()> {
    // Step 1: open the literal path, suppressing only a quiet missing file.
    let path = c_string_bytes(path);
    crate::log_debug!("loading {}", LogBytes::new(path));
    let file = match File::open(OsStr::from_bytes(path)) {
        Ok(file) => file,
        Err(error) => {
            if error.kind() == io::ErrorKind::NotFound && flags.contains(CmdParseFlags::QUIET) {
                return Ok(());
            }
            let error = Error::from(ConfigError::ConfigFileOpen {
                path: BString::from(path),
                source: error,
            });
            command
                .clients()
                .config()
                .add_cause(&error);
            return Err(error);
        }
    };

    // Step 2: compile at the load point and submit globally unless parse-only.
    parse_config_file_commands(command, file, path, client, flags).map(|_| ())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::command::queue::cmdq_next;
    use crate::command::table::CmdExec;
    use crate::command::test_support::{
        config_cause_target as cause_target, config_scratch_directory as scratch_directory,
        record_config_cause as record_cause,
    };
    use crate::config::test_support::wait_item;
    use crate::kernel::queue_item::QueueFlow;
    use crate::queue::cmdq_get_command;
    use std::cell::Cell;

    static CONFIG_DONE: crate::language::CommandSpec = crate::language::CommandSpec {
        id: crate::language::CommandId::AttachSession,
        name: "test-config-done",
        description: "",
        alias: None,
        args: crate::language::ArgumentParseSpec {
            template: "",
            lower: 0,
            upper: 0,
            cb: None,
        },
        usage: "",
        source: crate::language::CommandTargetSpec::NONE,
        target: crate::language::CommandTargetSpec::NONE,
        flags: crate::language::CmdEntryFlags::empty(),
    };
    static STARTUP_DONE: crate::language::CommandSpec = crate::language::CommandSpec {
        name: "test-startup-done",
        ..CONFIG_DONE
    };
    pub(crate) static HANDLERS: &[(&crate::language::CommandSpec, CmdExec)] = &[
        (&CONFIG_DONE, |_, context| {
            let clients = context
                .command_borrow()
                .clients();
            assert!(
                clients
                    .config()
                    .is_finished()
            );
            Ok(QueueFlow::Normal)
        }),
        (&STARTUP_DONE, |_, context| {
            use crate::ui::prompt::PromptKind;
            use crate::ui::prompt::history_view::PromptHistoryView;
            let command = context.command_borrow();
            assert!(
                !command
                    .clients()
                    .config()
                    .has_causes()
            );
            assert!(
                wait_item(
                    command
                        .clients()
                        .config()
                )
                .is_none()
            );
            assert_eq!(
                PromptHistoryView::new(
                    command
                        .ui()
                        .history()
                )
                .entries(PromptKind::PROMPT_TYPE_COMMAND),
                [BString::from(b"loaded-after-causes")]
            );
            Ok(QueueFlow::Normal)
        }),
    ];

    mod startup_completion {
        use super::*;
        use crate::client::test_support::client;
        use crate::events::Events;
        use crate::server::test_support::probe;

        /// C cfg.c:51–64 shows causes with the wait retained, then resumes startup and loads history once.
        #[test]
        fn causes_precede_wait_release_and_history_loading_before_client_commands_resume() {
            use crate::ui::prompt::PromptKind;
            use crate::ui::prompt::history_view::PromptHistoryView;
            use std::rc::Rc;

            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                crate::command::test_support::initialize_options(owner.mux_borrow());
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                let (session, pane) = cause_target(core.server_borrow(), b"startup-causes");
                let client = crate::command::test_support::root::clients::register_test_client_with_session(
                    core, b"initial", session,
                );
                let directory = scratch_directory("startup-cause-history");
                let path = directory.join("history");
                std::fs::write(&path, b"command:loaded-after-causes\n").unwrap();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"history-file", b"", false);
                let observed = Rc::new(Cell::new(false));
                let during_display = Rc::clone(&observed);
                let history_path = BString::from(
                    path.as_os_str()
                        .as_bytes(),
                );
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"pane-mode-entered",
                    probe::sink(move |context| {
                        let server = context.server();
                        let clients = server.clients();
                        let mux = server.mux();
                        assert_eq!(
                            context
                                .data()
                                .pane_key(b"pane"),
                            Some(pane)
                        );
                        {
                            let state = clients.config();
                            assert!(state.is_finished());
                            assert!(
                                wait_item(state).is_some(),
                                "cause display precedes taking the startup wait"
                            );
                        }
                        assert!(
                            PromptHistoryView::new(
                                server
                                    .ui()
                                    .history()
                            )
                            .entries(PromptKind::PROMPT_TYPE_COMMAND)
                            .is_empty()
                        );
                        let globals = mux.globals();
                        globals
                            .global_options()
                            .borrow_mut()
                            .set_string(b"history-file", &history_path, false);
                        during_display.set(true);
                    }),
                );
                record_cause(core.client_borrow(), |line| line.bytes(b"startup #{session_name}"));
                start_cfg(core.command_borrow());
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut io),
                    0,
                    "initial client must stop at its barrier"
                );
                assert!(!observed.get());
                core.client_borrow()
                    .admission()
                    .append(
                        Some(client),
                        crate::command::test_support::synthetic_command(
                            core.client_borrow(),
                            &STARTUP_DONE,
                            &[],
                            None,
                        ),
                    );
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut io), 1);
                assert!(observed.get());
                let presentation = core
                    .format_borrow()
                    .presentation();
                assert_eq!(
                    presentation
                        .copy_line(pane, 0)
                        .unwrap()
                        .as_slice(),
                    b"startup #{session_name}"
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut io), 1);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut io), 0);
                std::fs::write(&path, b"command:must-not-reload\n").unwrap();
                CommandQueues::new(core.command_borrow()).queue_startup_done();
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut io), 1);
                assert_eq!(
                    PromptHistoryView::new(
                        core.ui_borrow()
                            .history()
                    )
                    .entries(PromptKind::PROMPT_TYPE_COMMAND),
                    [BString::from(b"loaded-after-causes")]
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
                std::fs::remove_dir_all(directory).unwrap();
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn replacement_client_waits_without_loading_configuration_twice() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                crate::command::test_support::initialize_options(owner.mux_borrow());
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                let first = crate::command::test_support::root::clients::register_test_client(core, b"first");
                start_cfg(core.command_borrow());
                assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 0);
                crate::server::test_support::client_loss::cfg_client_lost(core.server_borrow(), first);
                let clients = core.client_borrow();
                clients.with_clients_mut(|clients| {
                    client::mark_dead(
                        clients
                            .client_mut(first)
                            .unwrap(),
                    );
                    assert!(clients.detach_client(first));
                });
                assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 0);
                let second = crate::command::test_support::root::clients::register_test_client(core, b"second");
                start_cfg(core.command_borrow());
                assert_eq!(cmdq_next(core.command_borrow(), Some(second), &mut driver.io_context()), 0);
                assert_eq!(
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                    1,
                    "only one completion was loaded"
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(second), &mut driver.io_context()), 0);
                assert!(wait_item(clients.config()).is_none());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn client_lost_before_barrier_fires_does_not_wait_or_execute_commands() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                crate::command::test_support::initialize_options(owner.mux_borrow());
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                let client = crate::command::test_support::root::clients::register_test_client(core, b"initial");
                start_cfg(core.command_borrow());
                let commands = crate::command::parser::parse(
                    core.command_borrow(),
                    b"set-option -g @lost-command ran",
                    None,
                )
                .unwrap();
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(commands, None));
                crate::server::test_support::client_loss::cfg_client_lost(core.server_borrow(), client);
                clients.with_clients_mut(|clients| {
                    client::mark_dead(
                        clients
                            .client_mut(client)
                            .unwrap(),
                    )
                });
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 2);
                {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let options = globals
                        .global_session_options()
                        .borrow();
                    assert!(
                        options
                            .get_only(b"@lost-command")
                            .is_none()
                    );
                }
                assert_eq!(
                    core.mux_borrow()
                        .globals()
                        .cfg_client(),
                    None
                );
                assert!(
                    !clients
                        .config()
                        .is_finished()
                );
                cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given no startup files, when the config queue runs, then loading finishes before later callbacks.
        #[test]
        fn queued_completion_finishes_loading_before_followup() {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                crate::command::test_support::initialize_options(owner.mux_borrow());
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                assert!(
                    !clients
                        .config()
                        .is_finished()
                );
                start_cfg(core.command_borrow());
                clients
                    .admission()
                    .append(
                        None,
                        crate::command::test_support::synthetic_command(
                            core.client_borrow(),
                            &CONFIG_DONE,
                            &[],
                            None,
                        ),
                    );
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut io), 2);
                assert!(
                    clients
                        .config()
                        .is_finished()
                );
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut io), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
