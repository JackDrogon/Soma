use crate::command::CommandBorrow;
use crate::command::pane::pipe::{
    cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request, fail_pipe_pane_close,
};
use crate::command::spawn::{cancel_respawn_request, commit_respawn_request};
use crate::kernel::model_key::{PaneKey, WindowKey};
use crate::kernel::queue_item::QueueFlow;
use crate::mux::window::{PaneCloseAction, PaneLifecycleCompletion, Panes, WindowLifecycleStep, Windows};
use crate::server::ServerActions;
use crate::server::ServerIo;

/// Drives pane-owned endpoint close barriers without keeping registry borrows across effects.
/// Steps indexed window respawns first, then snapshots all pane storage, including detached panes.
/// Opens only eligible endpoints and collects barrier completions before applying actions in snapshot order.
/// Close failures retain owner state for another turn; destruction cancels later owned requests before unpinning.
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
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        Panes::new(mux).open_lifecycle_endpoints(pane, resources, ready);
        if let Some(completion) = Panes::new(mux).step_pane_lifecycle(
            pane,
            io.io()
                .resources_mut(),
        ) {
            completed.push(completion);
        }
    }
    // Step 3: apply actions in snapshot order, rechecking storage after reentrant effects.
    for completion in completed {
        finish_completion(command, completion, io);
    }
}

/// Commits a window respawn whose barrier closed this turn, then drains the window FIFO behind it.
/// An unfinished, failed or absent barrier leaves the window lifecycle for a later turn.
pub(crate) fn respawn_window(command: CommandBorrow<'_>, window: WindowKey, io: &mut ServerIo<'_>) {
    let Some(request) = Windows::new(command.mux()).step_window_respawn(
        window,
        io.io()
            .resources_mut(),
    ) else {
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
                crate::server::window_lifecycle::release_window(command.server(), window, b"window lifecycle");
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

/// Releases completed endpoint slots before the action, then advances or cancels the remaining FIFO.
fn finish_completion(command: CommandBorrow<'_>, completion: PaneLifecycleCompletion, io: &mut ServerIo<'_>) {
    let mux = command.mux();
    let PaneLifecycleCompletion {
        pane,
        close,
        release_endpoints,
        close_succeeded,
        action,
    } = completion;
    if !mux.with_registry(|registry| {
        registry
            .pane(pane)
            .is_some()
    }) {
        if let PaneCloseAction::Respawn(request) = action {
            crate::command::spawn::release_respawn_pins(command, request);
        }
        return;
    }
    if release_endpoints {
        Panes::finish_pane_close_set(mux, close);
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
            if close_succeeded && Panes::new(mux).is_destroy_ready(pane) {
                ServerActions::new(command.server()).destroy_pane_after_close(pane, true);
                check_destroyed = true;
            }
        }
        PaneCloseAction::PipeCommand(request) => {
            if !close_succeeded {
                let _ = fail_pipe_pane_close(command, request, io);
            } else if Panes::new(mux).is_destroy_ready(pane) {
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
    use super::*;
    use crate::command::test_support::test_core;
    use crate::command::test_support::{IoFixture, run_role};
    use crate::events::Events;
    use crate::mux::test_support::{model_registry, pane_records_mut};
    use crate::server::test_support::probe;

    /// A completed request returns both its window pin and its session pin.
    #[test]
    fn respawn_window_completion_balances_model_pins() {
        assert_respawn_pin_balance(false);
    }

    /// A killed queued target completes before its final close and returns its request pins.
    #[test]
    fn respawn_window_killed_barrier_balances_model_pins() {
        assert_respawn_pin_balance(true);
    }

    fn assert_respawn_pin_balance(killed: bool) {
        run_role(|| async move {
            let core = test_core();
            let mux = core.mux_borrow();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let (window, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            mux.with_pane_process_mut(pane, |record| {
                record
                    .process_mut()
                    .set_shell(b"/bin/sh".into());
                record
                    .process_mut()
                    .set_cwd(b"/".into());
            })
            .unwrap();
            let session = crate::command::test_support::root::clients::session(&core, b"release-witness");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            // Keep the session alive: this witness owns window/request lifetime, not session teardown.
            crate::server::session_links::attach(
                core.server_borrow(),
                session,
                crate::mux::test_support::quiet_window(mux),
                1,
            )
            .unwrap();
            crate::server::window_lifecycle::release_window(core.server_borrow(), window, b"fixture owner");
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            let before = mux.with_registry(|registry| {
                (
                    registry
                        .window_usage(window)
                        .unwrap(),
                    model_registry::session_pins(registry, session),
                )
            });
            Panes::enqueue_pane_lifecycle(mux, pane, PaneCloseAction::PipeClose);
            let root = core.shared_state();
            let mut driver = IoFixture::start(core).unwrap();
            let mux = root.mux_borrow();
            crate::command::test_support::finish_loading(root.command_borrow(), &mut driver.io_context());
            let list = crate::command::parser::parse(
                root.command_borrow(),
                b"respawn-window -Ek -t release-witness:0",
                None,
            )
            .unwrap();
            let item = root
                .client_borrow()
                .admission()
                .append(None, crate::queue::cmdq_get_command(list, None));
            assert_eq!(
                crate::command::queue::cmdq_next(root.command_borrow(), None, &mut driver.io_context()),
                0
            );
            mux.with_registry(|registry| {
                let usage = registry
                    .window_usage(window)
                    .unwrap();
                assert_eq!(
                    usage.pins,
                    before
                        .0
                        .pins
                        + 2
                );
                assert_eq!(
                    model_registry::session_pins(registry, session),
                    before
                        .1
                        .map(|pins| pins + 1)
                );
            });
            let closed = std::rc::Rc::new(std::cell::Cell::new(false));
            if killed {
                let observed = std::rc::Rc::clone(&closed);
                let session_pins_before = before.1;
                Events::new(
                    root.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-closed",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let mux = server.mux();
                        assert!(
                            !clients
                                .admission()
                                .is_current(item)
                        );
                        mux.with_registry(|registry| {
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
                            // The cancelled request already returned its window then session pin; the final
                            // reference is the window lifecycle pin, released when the FIFO is exhausted.
                            assert_eq!(model_registry::session_pins(registry, session), session_pins_before);
                        });
                        observed.set(true);
                    }),
                );
                ServerActions::new(root.server_borrow()).kill_window(window, false);
                assert!(!closed.get());
            }
            // The first pass settles the independent pane barrier; the second commits/cancels the request.
            dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
            dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
            if killed {
                assert!(closed.get());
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
                    assert_eq!(
                        (usage.links, usage.pins),
                        (
                            before
                                .0
                                .links,
                            before
                                .0
                                .pins
                        )
                    );
                    assert_eq!(model_registry::session_pins(registry, session), before.1);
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
            use crate::command::test_support::test_core;
            use crate::command::test_support::{IoFixture, run_role};
            use crate::kernel::geometry::Size;
            use crate::mux::test_support::window_pending_lifecycle::WindowQueuedAction;
            use crate::mux::test_support::{pane, window, window_pending_lifecycle};
            use crate::mux::window::{PaneCloseAction, Panes, Windows};

            /// A later window respawn keeps the lifecycle pin until the new barrier and commit finish.
            #[test]
            fn queued_respawn_starts_a_fresh_barrier_before_releasing_the_lifecycle_pin() {
                run_role(|| async {
                    let core = test_core();
                    let mux = core.mux_borrow();
                    crate::command::test_support::initialize_options(core.mux_borrow());
                    let (window, first, _) = crate::command::test_support::root::split_window(&core, 81, 24);
                    mux.with_pane_process_mut(first, |record| {
                        let process = record.process_mut();
                        process.set_shell(b"/bin/sh".into());
                        process.set_cwd(b"/".into());
                    })
                    .unwrap();
                    let session = crate::command::test_support::root::clients::session(&core, b"queued-respawn");
                    let link =
                        crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link))
                    });
                    Windows::new(mux).retain_window(window, b"window lifecycle");
                    mux.with_registry_mut(|registry| {
                        window::start_pending_lifecycle(
                            registry
                                .window_mut(window)
                                .unwrap(),
                            window_pending_lifecycle::new(window, None),
                        );
                    });
                    let root = core.shared_state();
                    let mux = root.mux_borrow();
                    let mut driver = IoFixture::start(core).unwrap();
                    crate::command::test_support::finish_loading(
                        root.command_borrow(),
                        &mut driver.io_context(),
                    );
                    let list = crate::command::parser::parse(
                        root.command_borrow(),
                        b"respawn-window -Ek -t queued-respawn:0",
                        None,
                    )
                    .unwrap();
                    root.client_borrow()
                        .admission()
                        .append(None, crate::queue::cmdq_get_command(list, None));
                    assert_eq!(
                        crate::command::queue::cmdq_next(root.command_borrow(), None, &mut driver.io_context()),
                        0
                    );
                    mux.with_registry_mut(|registry| {
                        let owner = registry
                            .window_mut(window)
                            .unwrap();
                        let pending = window::pending_lifecycle_mut(owner)
                            .as_mut()
                            .unwrap();
                        assert!(!window_pending_lifecycle::has_respawn(pending));
                        let queued = window_pending_lifecycle::next_action(pending).expect("one queued respawn");
                        assert!(matches!(&queued, WindowQueuedAction::Respawn(_)));
                        assert!(window_pending_lifecycle::next_action(pending).is_none());
                        window_pending_lifecycle::enqueue(pending, queued);
                    });
                    crate::command::pane_lifecycle::advance_window_lifecycle(
                        root.command_borrow(),
                        window,
                        &mut driver.io_context(),
                    );
                    mux.with_registry_mut(|registry| {
                        let owner = registry
                            .window_mut(window)
                            .unwrap();
                        let pending = window::pending_lifecycle_mut(owner)
                            .as_mut()
                            .unwrap();
                        assert!(window_pending_lifecycle::has_respawn(pending));
                        assert!(window_pending_lifecycle::next_action(pending).is_none());
                        assert_eq!(
                            registry
                                .window_usage(window)
                                .unwrap()
                                .pins,
                            3
                        );
                    });
                    crate::command::pane_lifecycle::respawn_window(
                        root.command_borrow(),
                        window,
                        &mut driver.io_context(),
                    );
                    mux.with_registry(|registry| {
                        let owner = registry
                            .window(window)
                            .unwrap();
                        assert!(window::pending_lifecycle(owner).is_none());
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
                run_role(|| async {
                    let core = test_core();
                    let pane = crate::command::test_support::root::pane(&core, Size::default());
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
                    let root = core.shared_state();
                    let mux = root.mux_borrow();
                    let mut driver = IoFixture::start(core).unwrap();
                    assert!(
                        Windows::new(mux)
                            .step_window_respawn(
                                window,
                                driver
                                    .io_context()
                                    .io()
                                    .resources_mut()
                            )
                            .is_none()
                    );
                    for queued in [false, true] {
                        Windows::new(mux).retain_window(window, b"window lifecycle");
                        mux.with_registry_mut(|registry| {
                            let mut pending = window_pending_lifecycle::new(window, None);
                            if queued {
                                for action in [
                                    PaneCloseAction::PipeClose,
                                    PaneCloseAction::ServerDestroy {
                                        notify: false,
                                    },
                                ] {
                                    window_pending_lifecycle::enqueue(
                                        &mut pending,
                                        WindowQueuedAction::Pane {
                                            pane,
                                            action,
                                        },
                                    );
                                }
                            }
                            window::start_pending_lifecycle(
                                registry
                                    .window_mut(window)
                                    .unwrap(),
                                pending,
                            );
                        });
                        crate::command::pane_lifecycle::advance_window_lifecycle(
                            root.command_borrow(),
                            window,
                            &mut driver.io_context(),
                        );
                        mux.with_registry(|registry| {
                            assert!(
                                window::pending_lifecycle(
                                    registry
                                        .window(window)
                                        .unwrap()
                                )
                                .is_none()
                            );
                            assert_eq!(
                                registry
                                    .window_usage(window)
                                    .unwrap()
                                    .pins,
                                1
                            );
                            assert_eq!(
                                pane::pending_lifecycle(
                                    registry
                                        .pane(pane)
                                        .unwrap()
                                )
                                .is_some(),
                                queued
                            );
                        });
                    }
                    for first in [true, false] {
                        let completion = Panes::new(mux)
                            .step_pane_lifecycle(
                                pane,
                                driver
                                    .io_context()
                                    .io()
                                    .resources_mut(),
                            )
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
                        crate::mux::window::Panes::finish_pane_close_set(mux, completion.close);
                        mux.with_registry_and_pane_process_mut(|registry, processes| {
                            pane::advance_lifecycle(
                                registry
                                    .pane_mut(pane)
                                    .unwrap(),
                                processes
                                    .get(pane)
                                    .unwrap()
                                    .io(),
                            )
                        });
                    }
                    mux.with_registry(|registry| {
                        assert!(
                            pane::pending_lifecycle(
                                registry
                                    .pane(pane)
                                    .unwrap()
                            )
                            .is_none()
                        )
                    });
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
                        assert!(
                            model_registry::window_keys(registry)
                                .next()
                                .is_none()
                        );
                    });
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
            run_role(|| async {
                let core = test_core();
                let pane = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        let pane =
                            pane_records_mut::create_pane(registry, crate::mux::test_support::pane::empty());
                        model_registry::detach_pane_index(registry, pane);
                        assert!(
                            registry
                                .pane_keys()
                                .next()
                                .is_none()
                        );
                        pane
                    });
                for _ in 0..2 {
                    Panes::enqueue_pane_lifecycle(core.mux_borrow(), pane, PaneCloseAction::PipeClose);
                }
                let root = core.shared_state();
                let mut driver = IoFixture::start(core).unwrap();
                for still_pending in [true, false] {
                    dispatch_lifecycle(root.command_borrow(), &mut driver.io_context());
                    // The parentless fixture has no endpoints, so only its queued lifecycle needs closure.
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
