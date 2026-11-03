use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;

use bstr::BString;
use soma_client::client_flags::ClientFlags;
use soma_config::options::option_owner::OptionOwner;
use soma_error::error::{ConfigError, Error, Result};
use soma_id::model_key::ClientKey;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;
use soma_turn::completion::Completion;
use soma_ui::prompt::history_view::PromptHistoryView;

use super::causes::cfg_show_causes;
use super::load::parse_config_file_commands;
use crate::command_borrow::CommandBorrow;
use crate::queue::executor::CommandResult;
use crate::queue::queues::CommandQueues;
use crate::queue::task_cx::TaskCx;

/// Dead clients drain immediately; a dropped source also releases a live client's barrier.
pub(crate) async fn wait_for_config(cx: TaskCx, client: ClientKey, completed: Completion<()>) -> CommandResult {
    let should_wait = cx
        .step(move |command, _| {
            let clients = command.clients();
            let is_dead = clients.with_clients(|clients| {
                clients
                    .client(client)
                    .expect("queued client is pinned")
                    .flags()
                    .contains(ClientFlags::DEAD)
            });
            !is_dead
                && !clients
                    .config()
                    .is_finished()
        })
        .await;
    if should_wait {
        let _ = completed.await;
    }

    Ok(())
}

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
    // Step 2: retain the completion sender until cause display finishes.
    cfg_show_causes(command, None);
    true
}

/// Port of `cfg_done()`: keeps startup causes, wait release and history loading at their original ordered boundary.
pub(crate) fn startup_done(command: CommandBorrow<'_>) {
    // Step 1: publish completion and show causes before releasing the startup wait.
    if !finish_startup(command) {
        return;
    }
    let clients = command.clients();
    if let Some(completed) = clients
        .config()
        .take_startup_wait()
    {
        completed.complete(());
    }
    // Step 2: history loads only after cause display and wait continuation.
    let options = clients
        .options()
        .at(OptionOwner::Global);
    let history_file = options.string(b"history-file");
    PromptHistoryView::new(
        command
            .ui()
            .history(),
    )
    .load(
        &history_file,
        || {
            clients
                .home()
                .get()
        },
        || options.number(b"prompt-history-limit") as usize,
    );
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
        queues.queue_startup_barrier(client);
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
    soma_log::log_debug!("loading {}", LogBytes::new(path));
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
    use soma_id::queue_item::QueueFlow;
    use soma_language::command_id::CommandId;
    use soma_queue::queue_item_batch::cmdq_get_command;

    use super::*;
    use crate::queue::executor::Executor;
    use crate::queue::queues::cmdq_next;
    use crate::test_fixtures::mock;

    static EXECUTOR: Executor = Executor::new(
        |id, command, context| {
            if id != CommandId::StartServer {
                return mock::command(id, command, context);
            }
            let clients = context
                .command_borrow()
                .clients();
            assert!(
                clients
                    .config()
                    .is_finished()
            );
            Ok(QueueFlow::Normal)
        },
        mock::continuation,
        mock::prompt_input,
    );

    mod startup_completion {
        use soma_test_harness::local_runtime;

        use super::*;

        #[test]
        fn dropped_startup_sender_wakes_the_barrier_without_finishing_configuration() {
            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;

            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let client = clients::register_test_client(&root, b"startup-source");
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let command = root.command_borrow();
                let item = CommandQueues::new(command).queue_startup_barrier(client);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);

                let config = command
                    .clients()
                    .config();
                drop(
                    config
                        .take_startup_wait()
                        .unwrap(),
                );
                assert!(!config.is_finished(), "dropping the source only wakes the barrier");
                assert!(
                    CommandQueues::new(command)
                        .item(item)
                        .is_current()
                );
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 1);
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
                assert!(!config.is_finished());

                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cfg.c:51–64 shows causes with the wait retained, then resumes startup and loads history once.
        #[test]
        fn causes_precede_wait_release_and_history_loading_before_client_commands_resume() {
            use std::fs;
            use std::rc::Rc;

            use soma_client::client_view::ClientView;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_server::event_dispatch::{self, SinkExecutor};
            use soma_server::server_borrow::ServerBorrow;
            use soma_ui::prompt::history_view::PromptHistoryView;
            use soma_ui::prompt::prompt_kind::PromptKind;

            use crate::test_fixtures;
            use crate::test_fixtures::root::clients;
            use crate::test_fixtures::{
                config_cause_target as cause_target, config_scratch_directory as scratch_directory,
                record_config_cause as record_cause,
            };

            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe_display,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );

            fn observe_display(server: ServerBorrow<'_>, notification: &Notification) {
                let clients = server.clients();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                assert_eq!(
                    notification
                        .data()
                        .pane_key(b"pane"),
                    ClientView::new(clients, client)
                        .notification_target()
                        .pane
                );
                let config = clients.config();
                assert!(config.is_finished());
                // Snapshot through the public take/restore steps without changing the wait or running work.
                let wait = config
                    .take_startup_wait()
                    .expect("cause display precedes taking the startup wait");
                config.set_startup_wait(wait);
                assert!(
                    PromptHistoryView::new(
                        server
                            .ui()
                            .history()
                    )
                    .entries(PromptKind::PROMPT_TYPE_COMMAND)
                    .is_empty()
                );
                let path = server
                    .formats()
                    .options(OptionOwner::Global)
                    .string(b"@history-path");
                let globals = server
                    .mux()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                options.set_string(b"history-file", &path, false);
                options.set_string(b"@startup-observed", b"yes", false);
            }

            local_runtime::run_local(|| async {
                let owner = Rc::new(test_fixtures::CommandFixture::with_tables(&EXECUTOR, &SINKS));
                let root = owner.shared_state();
                let core = root.as_ref();
                test_fixtures::initialize_options(owner.mux_borrow());
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                let (session, pane) = cause_target(core.server_borrow(), b"startup-causes");
                let client = clients::register_test_client_with_session(core, b"initial", session);
                let directory = scratch_directory("startup-cause-history");
                let path = directory.join("history");
                fs::write(&path, b"command:loaded-after-causes\n").unwrap();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"history-file", b"", false);
                let history_path = BString::from(
                    path.as_os_str()
                        .as_bytes(),
                );
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@history-path", &history_path, false);
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@startup-observed", b"no", false);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"pane-mode-entered", SinkKind::HookEvent);
                record_cause(core.client_borrow(), |line| line.bytes(b"startup #{session_name}"));
                start_cfg(core.command_borrow());
                assert_eq!(
                    cmdq_next(core.command_borrow(), Some(client), &mut io),
                    1,
                    "initial client must stop at its barrier"
                );
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@startup-observed"),
                    b"no"
                );
                core.client_borrow()
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::catalogue_command(core.client_borrow(), &[b"start-server"], None),
                    );
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut io), 1);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@startup-observed"),
                    b"yes"
                );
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
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut io), 2);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut io), 0);
                fs::write(&path, b"command:must-not-reload\n").unwrap();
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
                fs::remove_dir_all(directory).unwrap();
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn replacement_client_waits_without_loading_configuration_twice() {
            use std::os::unix::net::UnixStream;

            use soma_server::client_loss;

            use crate::test_fixtures;

            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                test_fixtures::initialize_options(owner.mux_borrow());
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let (socket, _first_peer) = UnixStream::pair().unwrap();
                let first = driver.connect(socket.into());
                start_cfg(core.command_borrow());
                assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 1);
                client_loss::server_client_lost(core.server_borrow(), first);
                let clients = core.client_borrow();
                assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 1);
                let (socket, _second_peer) = UnixStream::pair().unwrap();
                let second = driver.connect(socket.into());
                start_cfg(core.command_borrow());
                assert_eq!(cmdq_next(core.command_borrow(), Some(second), &mut driver.io_context()), 1);
                assert_eq!(
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                    1,
                    "only one completion was loaded"
                );
                assert_eq!(cmdq_next(core.command_borrow(), Some(second), &mut driver.io_context()), 1);
                assert!(
                    clients
                        .config()
                        .take_startup_wait()
                        .is_none()
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        #[test]
        fn client_lost_before_barrier_fires_does_not_wait_or_execute_commands() {
            use std::os::unix::net::UnixStream;

            use soma_server::client_loss;

            use crate::{parser, test_fixtures};

            local_runtime::run_local(|| async {
                // The core table fails any command it is asked to run, so a dropped command that ran fails here too.
                let owner = test_fixtures::test_core();
                test_fixtures::initialize_options(owner.mux_borrow());
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let (socket, _peer) = UnixStream::pair().unwrap();
                let client = driver.connect(socket.into());
                start_cfg(core.command_borrow());
                let commands =
                    parser::entry::parse(core.command_borrow(), b"set-option -g @lost-command ran", None)
                        .unwrap();
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(commands, None));
                client_loss::server_client_lost(core.server_borrow(), client);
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
            use std::rc::Rc;

            use crate::test_fixtures;

            local_runtime::run_local(|| async {
                let owner = Rc::new(test_fixtures::CommandFixture::with_executor(&EXECUTOR));
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                test_fixtures::initialize_options(owner.mux_borrow());
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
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
                        test_fixtures::catalogue_command(core.client_borrow(), &[b"start-server"], None),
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
