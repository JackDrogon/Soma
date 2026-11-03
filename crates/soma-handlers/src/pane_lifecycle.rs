use soma_command::command_borrow::CommandBorrow;
use soma_id::model_key::{PaneKey, WindowKey};
use soma_id::queue_item::QueueFlow;
use soma_interaction::spawn::respawn_request::{cancel_respawn_request, commit_respawn_request};
use soma_mux::window::pane_close_slots::PaneCloseAction;
use soma_mux::window::panes::{PaneLifecycleCompletion, Panes};
use soma_mux::window::window_pending_lifecycle::WindowLifecycleStep;
use soma_mux::window::windows::Windows;
use soma_server::server_actions::ServerActions;
use soma_server::server_io::ServerIo;
use soma_server::{pane_wait, window_lifecycle};

use crate::pane::pipe::owned_pipe_pane_request::{
    cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request,
};

/// Drives pane-owned stream closure without keeping registry borrows across effects.
/// Steps indexed window respawns first, then snapshots all pane storage, including detached panes.
/// Collects close completions before applying actions in snapshot order; the app starts eligible streams first.
/// Destruction cancels later owned requests before unpinning.
pub fn dispatch_lifecycle(command: CommandBorrow<'_>, io: &mut ServerIo<'_>) {
    // Step 1: window respawns may replace panes, so finish their pass before taking the pane snapshot.
    let mux = command.mux();
    let windows = Windows::new(mux).keys();
    for window in windows {
        respawn_window(command, window, io);
    }
    // Step 2: include retained detached panes, collecting all completions before any continuation runs.
    let panes = mux.with_registry(|registry| {
        registry
            .pane_storage_keys()
            .collect::<Vec<_>>()
    });
    let mut completed = Vec::with_capacity(panes.len());
    for pane in panes {
        if let Some(completion) = Panes::new(mux).step_pane_lifecycle(pane) {
            completed.push(completion);
        }
    }
    // Step 3: apply actions in snapshot order, rechecking storage after reentrant effects.
    for completion in completed {
        finish_completion(command, completion, io);
    }
}

/// Commits a window respawn whose selected streams closed this turn, then drains the window FIFO behind it.
/// A pending pane lifecycle or an absent request leaves the window lifecycle for a later turn.
pub(crate) fn respawn_window(command: CommandBorrow<'_>, window: WindowKey, io: &mut ServerIo<'_>) {
    let Some(request) = Windows::new(command.mux()).step_window_respawn(window) else {
        return;
    };
    let _ = commit_respawn_request(command, request, io);
    advance_window_lifecycle(command, window, io);
}

/// Moves queued window actions into pane FIFOs one at a time until a later respawn or exhaustion.
/// A vanished pane's respawn goes to commit, which reports the lost target; its pipe command is cancelled.
/// Each continuation runs, and may re-enter, before the next FIFO step.
pub(crate) fn advance_window_lifecycle(command: CommandBorrow<'_>, window: WindowKey, io: &mut ServerIo<'_>) {
    loop {
        match Windows::new(command.mux()).next_window_lifecycle_action(window) {
            WindowLifecycleStep::Forwarded => {}
            WindowLifecycleStep::Unqueued(PaneCloseAction::Respawn(request)) => {
                let _ = commit_respawn_request(command, request, io);
            }
            WindowLifecycleStep::Unqueued(PaneCloseAction::PipeCommand(request)) => {
                let _ = cancel_pipe_pane_request(command, request, io);
            }
            WindowLifecycleStep::Unqueued(
                PaneCloseAction::ServerDestroy {
                    ..
                }
                | PaneCloseAction::Reclaim
                | PaneCloseAction::PipeClose,
            ) => {}
            WindowLifecycleStep::RespawnStarted => return,
            WindowLifecycleStep::Cleared => {
                window_lifecycle::release_window(command.server(), window, b"window lifecycle");
                return;
            }
        }
    }
}

/// Cancels a destroyed pane's later respawn/pipe requests in FIFO order, then releases its initial pin.
/// Other queued teardown actions need no continuation; cancellation runs outside registry borrows.
fn finish_destroyed_pane(command: CommandBorrow<'_>, pane: PaneKey, io: &mut ServerIo<'_>) {
    let actions = Panes::new(command.mux()).take_destroyed_pane_lifecycle(pane);
    for action in actions {
        match action {
            PaneCloseAction::Respawn(request) => {
                let _ = cancel_respawn_request(command, request, io);
            }
            PaneCloseAction::PipeCommand(request) => {
                let _ = cancel_pipe_pane_request(command, request, io);
            }
            PaneCloseAction::ServerDestroy {
                ..
            }
            | PaneCloseAction::Reclaim
            | PaneCloseAction::PipeClose => {}
        }
    }
    Panes::new(command.mux()).finish_pane_destroy(pane);
}

/// Runs the action whose streams the lifecycle step already released, then advances or cancels the remaining FIFO.
fn finish_completion(command: CommandBorrow<'_>, completion: PaneLifecycleCompletion, io: &mut ServerIo<'_>) {
    let mux = command.mux();
    let PaneLifecycleCompletion {
        pane,
        action,
    } = completion;
    if !mux.with_registry(|registry| {
        registry
            .pane(pane)
            .is_some()
    }) {
        match action {
            PaneCloseAction::Respawn(request) => {
                let _ = cancel_respawn_request(command, request, io);
            }
            PaneCloseAction::PipeCommand(request) => {
                let _ = cancel_pipe_pane_request(command, request, io);
            }
            PaneCloseAction::ServerDestroy {
                ..
            }
            | PaneCloseAction::Reclaim
            | PaneCloseAction::PipeClose => {}
        }
        return;
    }
    let mut destroyed = false;
    let mut check_destroyed = false;
    match action {
        PaneCloseAction::ServerDestroy {
            notify,
        } => {
            ServerActions::new(command.server()).destroy_pane_after_close(pane, notify);
            check_destroyed = true;
        }
        PaneCloseAction::Reclaim => destroyed = true,
        PaneCloseAction::Respawn(request) => {
            let _ = commit_respawn_request(command, request, io);
        }
        PaneCloseAction::PipeClose => {
            if Panes::new(mux).is_destroy_ready(pane, pane_wait::awaits_exit_status(command.server(), pane)) {
                ServerActions::new(command.server()).destroy_pane_after_close(pane, true);
                check_destroyed = true;
            }
        }
        PaneCloseAction::PipeCommand(request) => {
            if Panes::new(mux).is_destroy_ready(pane, pane_wait::awaits_exit_status(command.server(), pane)) {
                ServerActions::new(command.server()).destroy_pane_after_close(pane, true);
                check_destroyed = true;
                let _ = complete_pipe_pane_request(command, request, Ok(QueueFlow::Normal), io);
            } else {
                let _ = commit_pipe_pane_request(command, request, pane, io);
            }
        }
    }
    if Panes::new(mux).advance_completed_lifecycle(pane, destroyed, check_destroyed) {
        finish_destroyed_pane(command, pane, io);
    }
}

#[cfg(test)]
mod tests {
    use soma_test_harness::local_runtime::run_local as run_role;

    use super::*;
    use crate::test_fixtures::{IoFixture, root, test_core};

    /// A close keeps framing open, then finishes its queue before starting the next window respawn.
    #[test]
    fn respawn_commit_frames_result_and_drains_before_next_window_close() {
        use std::env;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
        use soma_client::client_flags::ClientFlags;
        use soma_command::parser::entry;
        use soma_command::queue::executor::Executor;
        use soma_command::queue::queues;
        use soma_control::control_clients::ControlClients;
        use soma_id::resolved_target::ResolvedTarget;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item_batch;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::session_links;
        use soma_test_harness::child_test;

        use crate::table::registration;
        use crate::test_fixtures::root::{clients, control};
        use crate::test_fixtures::{self, CommandFixture, mock};

        const CHILD_ENV: &str = "SOMA_RESPAWN_COMMIT_ORDER_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "pane_lifecycle::tests::respawn_commit_frames_result_and_drains_before_next_window_close",
            );
            return;
        }

        static EXECUTOR: Executor = Executor::new(
            |id, command, context| {
                if id != CommandId::WaitFor {
                    return mock::command(id, command, context);
                }

                let window = context
                    .state()
                    .current_target()
                    .window
                    .unwrap();
                let windows = Windows::new(
                    context
                        .command_borrow()
                        .mux(),
                );
                assert!(
                    windows
                        .step_window_respawn(window)
                        .is_none(),
                    "FIFO advanced before queue drain"
                );
                ControlClients::new(
                    context
                        .command_borrow()
                        .server()
                        .control(),
                )
                .context(
                    context
                        .client_key()
                        .unwrap(),
                )
                .write_fmt(|line| line.bytes(b"%tail"));
                mock::command(id, command, context)
            },
            mock::continuation,
            mock::prompt_input,
        )
        .with_async(|id| match id {
            CommandId::WaitFor => None,
            _ => registration::async_command(id),
        });

        run_role(|| async {
            for fails_spawn in [false, true] {
                // Step 1: two queues target one window, with a successor witnessing FIFO advancement.
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                let mut driver = IoFixture::start(owner).unwrap();
                test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
                let mux = core.mux_borrow();
                let (window, pane, _) = root::split_window(&core, 81, 24);
                mux.with_pane_process_mut(pane, |record| {
                    let process = record.process_mut();
                    process.set_shell(b"/bin/sh".into());
                    process.set_cwd(b"/".into());
                });
                let session = clients::session(&core, b"respawn-order");
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                session_links::set_current(core.server_borrow(), session, Some(link));
                let (pty, _peer) = UnixStream::pair().unwrap();
                test_fixtures::install_pty(mux, pane, pty.into());
                let client = control::queued_client(&core);
                let clients = core.client_borrow();
                clients.with_registry_and_clients_mut(|models, clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.set_session(models.session(session));
                    client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
                let state = Rc::new(QueueState::new(
                    Some(ResolvedTarget {
                        window: Some(window),
                        ..ResolvedTarget::EMPTY
                    }),
                    None,
                    QueueStateFlags::CONTROL,
                ));
                let flags = if fails_spawn { "-k" } else { "-Ek" };
                let line = format!("respawn-window {flags} -t respawn-order:0");
                let list = entry::parse(core.command_borrow(), line.as_bytes(), None).unwrap();
                clients
                    .admission()
                    .append(Some(client), queue_item_batch::cmdq_get_command(list, Some(Rc::clone(&state))));
                clients
                    .admission()
                    .append(
                        Some(client),
                        test_fixtures::catalogue_command(
                            clients,
                            &[b"wait-for", b"tail"],
                            Some(Rc::clone(&state)),
                        ),
                    );
                assert_eq!(queues::cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                let before = control::replies(&core, client);
                assert_eq!(before.len(), 1, "close must leave only %begin");
                let identity = before[0]
                    .strip_prefix(b"%begin ")
                    .unwrap();
                let list =
                    entry::parse(core.command_borrow(), b"respawn-window -Ek -t respawn-order:0", None).unwrap();
                clients
                    .admission()
                    .append(None, queue_item_batch::cmdq_get_command(list, None));
                assert_eq!(queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);

                // Step 2: exhausted descriptors force spawn failure after closure, not during admission.
                let limit = getrlimit(Resource::Nofile);
                if fails_spawn {
                    setrlimit(
                        Resource::Nofile,
                        Rlimit {
                            current: Some(0),
                            ..limit
                        },
                    )
                    .unwrap();
                }

                respawn_window(core.command_borrow(), window, &mut driver.io_context());
                setrlimit(Resource::Nofile, limit).unwrap();

                // Step 3: the command's guard and successor precede the FIFO's new active request.
                let lines = control::replies(&core, client);
                let closing = if fails_spawn {
                    b"%error ".as_slice()
                } else {
                    b"%end ".as_slice()
                };
                let guard = [closing, identity].concat();
                let guard_position = lines
                    .iter()
                    .position(|line| *line == guard)
                    .unwrap();
                let tail_position = lines
                    .iter()
                    .position(|line| line.as_slice() == b"%tail")
                    .unwrap();
                assert!(guard_position < tail_position);
                assert_eq!(test_fixtures::queue_trace(&state), ["tail"]);
                assert!(Windows::new(mux).respawn_needs_close(window));
                respawn_window(core.command_borrow(), window, &mut driver.io_context());
                assert!(!Windows::new(mux).respawn_needs_close(window));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            }
        })
        .unwrap();
    }

    /// A completed request returns both its window pin and its session pin.
    #[test]
    fn respawn_window_completion_balances_model_pins() {
        assert_respawn_pin_balance(false);
    }

    /// A killed queued target completes before its final close and returns its request pins.
    #[test]
    fn respawn_window_killed_lifecycle_balances_model_pins() {
        assert_respawn_pin_balance(true);
    }

    fn assert_respawn_pin_balance(killed: bool) {
        use std::rc::Rc;

        use soma_cell::geometry::Size;
        use soma_command::{parser, queue};
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_queue::queue_item_batch;
        use soma_queue::queue_owner::QueueOwner;
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::{session_links, window_lifecycle};

        use crate::test_fixtures;
        use crate::test_fixtures::CommandFixture;
        use crate::test_fixtures::root::clients;

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            |server, notification| {
                let queue = server
                    .clients()
                    .queue();
                let items = queue.with_queue(QueueOwner::Global, |order| {
                    order
                        .items()
                        .clone()
                });
                for item in items {
                    assert!(
                        !server
                            .clients()
                            .admission()
                            .is_current(item)
                    );
                }
                let window = notification
                    .data()
                    .window_key(b"window")
                    .unwrap();
                server
                    .mux()
                    .with_registry(|registry| {
                        assert_eq!(
                            registry
                                .window_usage(window)
                                .unwrap()
                                .pins,
                            1
                        );
                        assert!(
                            !registry
                                .window(window)
                                .unwrap()
                                .destroyed()
                        );
                    });
                server
                    .mux()
                    .globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@closed", b"1", false);
            },
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        run_role(|| async move {
            let core = Rc::new(CommandFixture::with_tables(&test_fixtures::mock::EXECUTOR, &SINKS));
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            mux.globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@closed", b"0", false);
            let (window, pane, _) = root::split_window(&core, 81, 24);
            mux.with_pane_process_mut(pane, |record| {
                record
                    .process_mut()
                    .set_shell(b"/bin/sh".into());
                record
                    .process_mut()
                    .set_cwd(b"/".into());
            })
            .unwrap();
            let session = clients::session(&core, b"release-witness");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            // Keep the session alive: this witness owns window/request lifetime, not session teardown.
            let quiet_pane = root::pane(&core, Size::default());
            let quiet_window = mux.with_registry(|registry| {
                registry
                    .pane(quiet_pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            session_links::attach(core.server_borrow(), session, quiet_window, 1).unwrap();
            window_lifecycle::release_window(core.server_borrow(), window, b"fixture owner");
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            let before = mux.with_registry(|registry| {
                registry
                    .window_usage(window)
                    .unwrap()
            });
            Panes::enqueue_pane_lifecycle(mux, pane, PaneCloseAction::PipeClose);
            let root = core.shared_state();
            let mut driver = IoFixture::start(core).unwrap();
            let mux = root.mux_borrow();
            test_fixtures::finish_loading(root.command_borrow(), &mut driver.io_context());
            let list =
                parser::entry::parse(root.command_borrow(), b"respawn-window -Ek -t release-witness:0", None)
                    .unwrap();
            let item = root
                .client_borrow()
                .admission()
                .append(None, queue_item_batch::cmdq_get_command(list, None));
            assert_eq!(queue::queues::cmdq_next(root.command_borrow(), None, &mut driver.io_context()), 1);
            mux.with_registry(|registry| {
                let usage = registry
                    .window_usage(window)
                    .unwrap();
                assert_eq!(usage.pins, before.pins + 2);
            });
            let closed = || {
                root.options(OptionOwner::Global)
                    .string(b"@closed")
                    == b"1"
            };
            if killed {
                Events::new(
                    root.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"window-closed", SinkKind::HookEvent);
                ServerActions::new(root.server_borrow()).kill_window(window, false);
                assert!(!closed());
            }
            // The first pass settles the independent pane close; the second commits/cancels the request.
            dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
            dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
            assert!(
                !root
                    .client_borrow()
                    .admission()
                    .is_current(item)
            );
            if killed {
                assert!(closed());
                assert!(mux.with_registry(|registry| {
                    registry
                        .window(window)
                        .is_none()
                }));
            } else {
                mux.with_registry(|registry| {
                    let usage = registry
                        .window_usage(window)
                        .unwrap();
                    assert_eq!((usage.links, usage.pins), (before.links, before.pins));
                });
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod lifecycle {
        mod advancement {
            use crate::test_fixtures::{CommandFixture, IoFixture};

            /// Leaves the real window owner between its completed request and FIFO advancement.
            fn completed_close(
                core: &CommandFixture,
                driver: &mut IoFixture,
                window: WindowKey,
                session: SessionKey,
            ) {
                use soma_command::queue::queues::cmdq_next;
                use soma_interaction::spawn::respawn_request::cancel_respawn_request;
                use soma_mux::spawn::owned_respawn_request::{OwnedRespawnRequest, RespawnInputs};
                use soma_mux::window::windows::Windows;

                use crate::test_fixtures;

                // The request's item has already finished, so cancelling only returns its pins.
                let clients = core.client_borrow();
                let item = clients
                    .admission()
                    .append(None, test_fixtures::empty_command(clients));
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                let mux = core.mux_borrow();
                let request =
                    OwnedRespawnRequest::pin(mux, item, session, window, 0, None, RespawnInputs::default());
                let windows = Windows::new(mux);
                windows.request_respawn(window, request);
                let request = windows
                    .step_window_respawn(window)
                    .unwrap();
                assert!(!cancel_respawn_request(core.command_borrow(), request, &mut driver.io_context()));
            }

            use soma_id::model_key::{SessionKey, WindowKey};

            /// A later window respawn keeps the lifecycle pin until the new close pass and commit finish.
            #[test]
            fn queued_respawn_starts_a_fresh_close_before_releasing_the_lifecycle_pin() {
                use soma_command::{parser, queue};
                use soma_mux::window::windows::Windows;
                use soma_queue::queue_item_batch;
                use soma_server::session_links;
                use soma_test_harness::local_runtime::run_local as run_role;

                use crate::test_fixtures::root::clients;
                use crate::test_fixtures::{IoFixture, root, test_core};
                use crate::{pane_lifecycle, test_fixtures};
                run_role(|| async {
                    let core = test_core();
                    let mux = core.mux_borrow();
                    test_fixtures::initialize_options(core.mux_borrow());
                    let (window, first, _) = root::split_window(&core, 81, 24);
                    mux.with_pane_process_mut(first, |record| {
                        let process = record.process_mut();
                        process.set_shell(b"/bin/sh".into());
                        process.set_cwd(b"/".into());
                    })
                    .unwrap();
                    let session = clients::session(&core, b"queued-respawn");
                    let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link))
                    });
                    let root = core.shared_state();
                    let mux = root.mux_borrow();
                    let mut driver = IoFixture::start(core).unwrap();
                    test_fixtures::finish_loading(root.command_borrow(), &mut driver.io_context());
                    completed_close(&root, &mut driver, window, session);
                    let list = parser::entry::parse(
                        root.command_borrow(),
                        b"respawn-window -Ek -t queued-respawn:0",
                        None,
                    )
                    .unwrap();
                    root.client_borrow()
                        .admission()
                        .append(None, queue_item_batch::cmdq_get_command(list, None));
                    assert_eq!(
                        queue::queues::cmdq_next(root.command_borrow(), None, &mut driver.io_context()),
                        1
                    );
                    assert!(Windows::new(mux).respawn_needs_close(window));
                    pane_lifecycle::advance_window_lifecycle(
                        root.command_borrow(),
                        window,
                        &mut driver.io_context(),
                    );
                    mux.with_registry_mut(|registry| {
                        assert_eq!(
                            registry
                                .window_usage(window)
                                .unwrap()
                                .pins,
                            3
                        );
                    });
                    pane_lifecycle::respawn_window(root.command_borrow(), window, &mut driver.io_context());
                    mux.with_registry(|registry| {
                        let owner = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(
                            owner
                                .pane_keys()
                                .count(),
                            1
                        );
                        assert_eq!(
                            registry
                                .window_usage(window)
                                .unwrap()
                                .pins,
                            1
                        );
                    });
                    assert!(!Windows::new(mux).respawn_needs_close(window));
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// An empty queue releases its lifecycle pin; a forwarded pane queue keeps FIFO order.
            #[test]
            fn empty_and_queued_advancement_balance_pins_and_preserve_actions() {
                use soma_cell::geometry::Size;
                use soma_mux::window::pane_close_slots::PaneCloseAction;
                use soma_mux::window::panes::Panes;
                use soma_mux::window::windows::Windows;
                use soma_server::session_links;
                use soma_test_harness::local_runtime::run_local as run_role;

                use crate::pane_lifecycle;
                use crate::test_fixtures::root::clients;
                use crate::test_fixtures::{IoFixture, root, test_core};
                run_role(|| async {
                    let core = test_core();
                    let pane = root::pane(&core, Size::default());
                    let window = core
                        .mux_borrow()
                        .with_registry(|registry| {
                            registry
                                .pane(pane)
                                .unwrap()
                                .window_key()
                                .unwrap()
                        });
                    Windows::new(core.mux_borrow()).retain_window(window, b"test owner");
                    let session = clients::session(&core, b"advance");
                    session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    let root = core.shared_state();
                    let mux = root.mux_borrow();
                    let mut driver = IoFixture::start(core).unwrap();
                    assert!(
                        Windows::new(mux)
                            .step_window_respawn(window)
                            .is_none()
                    );
                    for queued in [false, true] {
                        completed_close(&root, &mut driver, window, session);
                        if queued {
                            for action in [
                                PaneCloseAction::PipeClose,
                                PaneCloseAction::ServerDestroy {
                                    notify: false,
                                },
                            ] {
                                Panes::enqueue_pane_lifecycle(mux, pane, action);
                            }
                        }
                        pane_lifecycle::advance_window_lifecycle(
                            root.command_borrow(),
                            window,
                            &mut driver.io_context(),
                        );
                        mux.with_registry(|registry| {
                            assert_eq!(
                                registry
                                    .window_usage(window)
                                    .unwrap()
                                    .pins,
                                1
                            );
                        });
                        assert_eq!(Panes::new(mux).respawn_needs_close(pane), queued);
                    }
                    for first in [true, false] {
                        let completion = Panes::new(mux)
                            .step_pane_lifecycle(pane)
                            .unwrap();
                        assert_eq!(completion.pane, pane);
                        if first {
                            assert!(matches!(completion.action, PaneCloseAction::PipeClose));
                        } else {
                            assert!(matches!(
                                completion.action,
                                PaneCloseAction::ServerDestroy {
                                    notify: false
                                }
                            ));
                        }
                        assert!(!Panes::new(mux).advance_completed_lifecycle(pane, false, false));
                    }
                    assert!(!Panes::new(mux).respawn_needs_close(pane));
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }
    }

    mod dispatch {
        use super::*;

        /// With no owners, dispatch has no lifecycle effects.
        #[test]
        fn empty_storage_dispatch_is_a_noop() {
            run_role(|| async {
                let core = test_core();
                let root = core.shared_state();
                let mut driver = IoFixture::start(core).unwrap();
                dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
                root.mux_borrow()
                    .with_registry(|registry| {
                        assert!(
                            registry
                                .pane_storage_keys()
                                .next()
                                .is_none()
                        );
                    });
                assert!(
                    Windows::new(root.mux_borrow())
                        .keys()
                        .is_empty()
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Retained, unindexed panes still advance exactly one queued action per dispatch turn.
        #[test]
        fn detached_storage_keeps_queued_actions_until_the_next_turn() {
            use soma_cell::geometry::Size;
            run_role(|| async {
                let core = test_core();
                let pane = root::pane(
                    &core,
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                Panes::new(core.mux_borrow()).detach_destroyed_pane(pane);
                core.mux_borrow()
                    .with_registry(|registry| {
                        assert!(
                            registry
                                .pane_keys()
                                .next()
                                .is_none()
                        );
                    });
                for _ in 0..2 {
                    Panes::enqueue_pane_lifecycle(core.mux_borrow(), pane, PaneCloseAction::PipeClose);
                }
                let root = core.shared_state();
                let mut driver = IoFixture::start(core).unwrap();
                for still_pending in [true, false] {
                    dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
                    // The detached pane has no streams, so only its queued lifecycle needs closure.
                    assert_eq!(Panes::new(root.mux_borrow()).respawn_needs_close(pane), still_pending);
                    root.mux_borrow()
                        .with_registry(|registry| {
                            assert!(
                                registry
                                    .pane_keys()
                                    .next()
                                    .is_none()
                            );
                        });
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
