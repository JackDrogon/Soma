//! Command use-case tests that only complete through the role driver's turns (file, deferred free, endpoint,
//! format start, job, client deadline, pending owner close).

#[cfg(test)]
mod tests {
    mod pane_lifecycle {
        mod barriers {
            mod teardown_order {
                use crate::events::Events;
                use crate::mux::test_support::{model_registry, pane, pane_close_set};
                use crate::mux::window::{PaneCloseAction, Panes, window_pane_request_server_destroy};
                use crate::runtime::NativeEndpoint;
                use crate::server::test_support::probe;
                use crate::ui::prompt::Prompt;
                use crate::ui::prompt::options::PromptOptions;
                use crate::ui::prompt::{
                    PromptContinuation, PromptKind, PromptResult, continuation::probe::PromptProbe,
                };
                use crate::ui::test_support as U;
                use std::cell::RefCell;
                use std::io::{ErrorKind, Read};
                use std::os::unix::net::UnixStream;
                use std::rc::Rc;

                /// Given a blocked server close and queued action, when it fails repeatedly then recovers,
                /// then the same started barrier/action survives, reports once and never releases, calls back or unpins on failure.
                #[test]
                fn failed_pane_close_retains_started_barrier_action_and_pins_until_same_action_recovers() {
                    crate::app::driver::run_role(|| async {
                        // Given
                        let owner = crate::app::core::test_support::test_core();
                        let root = owner.shared_state();
                        let mux = root.mux_borrow();
                        let (_, key, _) = crate::app::test_support::split_window(&root, 81, 24);
                        let (pty, mut pty_peer) = UnixStream::pair().unwrap();
                        pty_peer
                            .set_nonblocking(true)
                            .unwrap();
                        mux.with_registry_and_pane_process_mut(|registry, processes| {
                            let pane = registry
                                .pane_mut(key)
                                .unwrap();
                            processes
                                .get_mut(key)
                                .unwrap()
                                .io_mut()
                                .install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                            pane.record_exit_status(
                                processes
                                    .get_mut(key)
                                    .unwrap()
                                    .process_mut(),
                                1 << 8,
                            );
                            pane.options_mut()
                                .set_number(b"remain-on-exit", 0);
                        });
                        let log = Rc::new(RefCell::new(Vec::new()));
                        let callback_log = Rc::clone(&log);
                        let ui = root.ui_borrow();
                        let prompt = Prompt::new(
                            ui.prompt(),
                            PromptOptions {
                                continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                                    crate::command::test_support::prompt_probe::observer(|_, _, _, _| {
                                        PromptResult::PROMPT_CONTINUE
                                    }),
                                    Some(Box::new(move || {
                                        callback_log
                                            .borrow_mut()
                                            .push("prompt on_free")
                                    })),
                                ))),
                                ..Default::default()
                            },
                        );
                        ui.with_pane_ui_mut(key, |ui| {
                            U::pane_ui::install_prompt(
                                ui,
                                prompt,
                                Rc::new(U::pane_prompt::new(None, PromptKind::PROMPT_TYPE_INVALID)),
                            )
                        });
                        let callback_log = Rc::clone(&log);
                        let sink = Events::new(
                            root.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(
                            b"pane-exited",
                            probe::sink(move |event| {
                                let mux = event
                                    .server()
                                    .mux();
                                mux.with_pane_process(key, |record| {
                                    assert!(
                                        record
                                            .io()
                                            .endpoint()
                                            .is_none()
                                    )
                                });
                                callback_log
                                    .borrow_mut()
                                    .push("PaneExited");
                            }),
                        );
                        let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                        let source = mux
                            .with_pane_process_mut(key, |record| {
                                let endpoint = record
                                    .io_mut()
                                    .endpoint_mut()
                                    .unwrap();
                                let mut io = driver.io_context();
                                let (resources, ready) = io
                                    .io()
                                    .resources_and_endpoint_ready();
                                endpoint.open(resources, ready);
                                endpoint
                                    .source()
                                    .unwrap()
                            })
                            .unwrap();
                        let task = crate::runtime::test_support::block_retirement(
                            driver
                                .io_context()
                                .io(),
                            source,
                        );
                        window_pane_request_server_destroy(mux, key, true);
                        Panes::enqueue_pane_lifecycle(mux, key, PaneCloseAction::PipeClose);
                        let pending_address = mux.with_registry(|registry| {
                            let owner = registry
                                .pane(key)
                                .unwrap();
                            std::ptr::from_ref(pane::pending_lifecycle(owner).unwrap())
                        });

                        // When / Then
                        for label in ["first failure retains action", "repeat failure retains reported barrier"]
                        {
                            assert!(
                                Panes::new(mux)
                                    .step_pane_lifecycle(
                                        key,
                                        driver
                                            .io_context()
                                            .io()
                                            .resources_mut()
                                    )
                                    .is_none()
                            );
                            assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
                            mux.with_registry_and_pane_process_mut(|registry, processes| {
                                let pane = registry
                                    .pane_mut(key)
                                    .unwrap();
                                let pending = pane::pending_lifecycle_mut(pane).unwrap();
                                assert_eq!(std::ptr::from_ref(&*pending), pending_address);
                                let close = pane::take_close(pending);
                                assert!(
                                    pane_close_set::started(&close) && pane_close_set::failure_reported(&close)
                                );
                                assert_eq!(pane_close_set::pane(&close), key);
                                pane::restore_close(pending, close);
                                assert!(matches!(
                                    pane::action(pending),
                                    Some(PaneCloseAction::ServerDestroy {
                                        notify: true
                                    })
                                ));
                                let queued = pane::take_queued(pending);
                                assert!(matches!(queued.front(), Some(PaneCloseAction::PipeClose)));
                                assert_eq!(queued.len(), 1);
                                let io = processes
                                    .get(key)
                                    .unwrap()
                                    .io();
                                for action in queued {
                                    pane::enqueue_lifecycle(pane, io, action);
                                }
                                assert_eq!(
                                    processes
                                        .get(key)
                                        .unwrap()
                                        .io()
                                        .endpoint()
                                        .unwrap()
                                        .source(),
                                    Some(source)
                                );
                                assert_eq!(model_registry::pane_pins(registry, key), Some(1));
                            });
                            assert_eq!(
                                pty_peer
                                    .read(&mut [0])
                                    .unwrap_err()
                                    .kind(),
                                ErrorKind::WouldBlock
                            );
                            assert!(!driver.has_deferred_frees());
                            log.borrow_mut()
                                .push(label);
                        }
                        assert_eq!(
                            *log.borrow(),
                            ["first failure retains action", "repeat failure retains reported barrier"]
                        );
                        crate::runtime::test_support::settle_barrier(
                            driver
                                .io_context()
                                .io(),
                            task,
                        )
                        .await;
                        crate::command::pane_lifecycle::dispatch_lifecycle(
                            root.command_borrow(),
                            &mut driver.io_context(),
                        );
                        assert_eq!(
                            pty_peer
                                .read(&mut [0])
                                .unwrap(),
                            0
                        );
                        assert_eq!(
                            mux.with_registry(|registry| model_registry::pane_pins(registry, key)),
                            Some(0)
                        );
                        assert!(driver.has_deferred_frees());
                        log.borrow_mut()
                            .push("same action completes then unpins");
                        assert_eq!(
                            *log.borrow(),
                            [
                                "first failure retains action",
                                "repeat failure retains reported barrier",
                                "PaneExited",
                                "prompt on_free",
                                "same action completes then unpins"
                            ]
                        );
                        driver.dispatch_deferred_frees();
                        Events::new(
                            root.events_borrow()
                                .dispatch(),
                        )
                        .remove_sink(sink);
                        driver
                            .shutdown()
                            .await
                            .unwrap();
                    })
                    .unwrap();
                }
            }
        }
        mod teardown_order {
            use crate::app::core::CoreState;
            use crate::app::core::test_support::test_core;
            use crate::app::driver::{RoleDriver, run_role};
            use crate::command::queue::cmdq_next;
            use crate::deadline::{DeadlineKind, DeadlineOwner, InputDeadlineOwner};
            use crate::emulator::input::{InputOwner, InputParserHandle};
            use crate::emulator::screen::Screen;
            use crate::emulator::test_support::pane_screens::sync_dirty_rows;
            use crate::events::Events;
            use crate::kernel::geometry::Size;
            use crate::kernel::model_key::PaneKey;
            use crate::mux::test_support::{model_registry, pane};
            use crate::mux::window::{PaneCloseAction, PaneFlags, Panes};
            use crate::runtime::{EndpointEvent, StreamTerminalCause};
            use crate::server::test_support::probe;
            use crate::server::window_pane_endpoint_event;
            use crate::ui::mode::ModeCtx;
            use crate::ui::mode::descriptor::probe::ModeFixture;
            use crate::ui::mode::panes::WindowPanesFlags;
            use crate::ui::prompt::{PromptContinuation, PromptResult, continuation::probe::PromptProbe};
            use crate::ui::test_support as U;
            use crate::ui::test_support::mode_state::ModeStateScreen;
            use std::cell::RefCell;
            use std::io::{ErrorKind, Read};
            use std::rc::Rc;
            use std::sync::Arc;
            use std::time::Duration;

            type Trace = Rc<RefCell<Vec<&'static str>>>;

            fn install_prompt(core: &CoreState, key: PaneKey, on_free: impl FnOnce() + 'static) {
                let callbacks = PromptContinuation::Probe(PromptProbe::new(
                    crate::command::test_support::prompt_probe::observer(|_, _, _, _| {
                        PromptResult::PROMPT_CONTINUE
                    }),
                    Some(Box::new(on_free)),
                ));
                crate::app::test_support::install_prompt_callbacks(core, key, callbacks);
            }

            struct CleanupMode {
                screen: Option<Box<Screen>>,
                log: Trace,
                input: InputDeadlineOwner,
            }

            impl ModeStateScreen for CleanupMode {
                fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
                    read(
                        self.screen
                            .as_deref()
                            .unwrap(),
                    )
                }

                fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
                    access(&mut self.screen)
                }
            }

            fn free_mode(context: &mut ModeCtx<'_>, (): ()) {
                let state = context.state::<CleanupMode>();
                let state = state.borrow();
                let ui = context.ui();
                assert_eq!(ui.with_pane_ui(context.pane_key(), |ui| ui.has_prompt()), Some(false));
                let mux = ui.mux();
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let mut screens = mux
                        .screens()
                        .borrow_mut();
                    let screen = screens
                        .get_mut(context.pane_key())
                        .unwrap();
                    let pane = registry
                        .pane_mut(context.pane_key())
                        .unwrap();
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::DESTROYED)
                    );
                    assert!(
                        ui.with_pane_ui(context.pane_key(), |ui| ui
                            .mode_ids()
                            .is_empty())
                            .unwrap(),
                        "stack removal precedes free"
                    );
                    assert!(!sync_dirty_rows(screen).is_empty(), "parser cleanup must follow modes");
                    assert!(
                        processes
                            .get(context.pane_key())
                            .unwrap()
                            .io()
                            .has_pending_resizes()
                    );
                    assert!(
                        processes
                            .get(context.pane_key())
                            .unwrap()
                            .io()
                            .descriptor()
                            .is_some()
                            && processes
                                .get(context.pane_key())
                                .unwrap()
                                .io()
                                .pipe_descriptor()
                                .is_some()
                    );
                    assert!(pane::pending_lifecycle(pane).is_none());
                });
                assert_eq!(
                    ui.emulator()
                        .with_input_parser(state.input, |_| ()),
                    Some(())
                );
                let deadlines = mux
                    .deadlines()
                    .records()
                    .borrow();
                assert!(deadlines.is_armed(DeadlineOwner::Pane(context.pane_key()), DeadlineKind::PaneResize));
                state
                    .log
                    .borrow_mut()
                    .push("mode free");
            }

            static CLEANUP_MODE: ModeFixture =
                ModeFixture::new(&CLEANUP_MODE, "cleanup-trace-mode", WindowPanesFlags::empty(), free_mode);

            /// Given a waiting pane with prompt, mode and parser, when explicitly destroyed,
            /// then detach precedes reentrant UI cleanup and parser/deadline/resize cleanup precedes reclaim admission.
            #[test]
            fn explicit_destroy_detaches_before_prompt_and_modes_then_cleans_parser_before_reclaim() {
                run_role(|| async {
                    // Given
                    let owner = test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let ui = core.ui_borrow();
                    let clients = core.client_borrow();
                    let key = crate::app::test_support::pane(&core, Size::default());
                    let mut peers = crate::mux::test_support::install_endpoints(core.mux_borrow(), key);
                    let log: Trace = Rc::new(RefCell::new(Vec::new()));
                    let parser = core
                        .server_borrow()
                        .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(key)));
                    let input = parser.owner();
                    let instance = U::ui_borrow::new_mode_instance(ui);
                    let (mode, state) = U::mode_state::new(
                        CleanupMode {
                            screen: Some(Box::default()),
                            log: Rc::clone(&log),
                            input,
                        },
                        false,
                    );
                    drop(state);
                    let entry = mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let mut screens = mux
                            .screens()
                            .borrow_mut();
                        let screen = screens
                            .get_mut(key)
                            .unwrap();
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        assert!(
                            screen
                                .install_input_parser(parser)
                                .is_none()
                        );
                        sync_dirty_rows(screen).push(true);
                        pane::queue_resize(
                            pane,
                            processes
                                .get_mut(key)
                                .unwrap()
                                .io_mut(),
                            1,
                            1,
                        );
                        let mut entry = U::mode_entry::new(pane, None, CLEANUP_MODE.descriptor(), instance);
                        U::mode_entry::install_state(&mut entry, mode);
                        U::mode_entry::finish_initialization(&mut entry);
                        entry
                    });
                    ui.with_pane_ui_mut(key, |ui| U::pane_ui::insert_mode_entry(ui, 0, entry));
                    mux.deadlines()
                        .arm(
                            DeadlineOwner::Pane(key),
                            DeadlineKind::PaneResize,
                            mux.deadlines()
                                .new_deadline_order(),
                            tokio::time::Instant::now() + Duration::from_secs(60),
                        );
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let wait = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Global),
                        None
                    );
                    mux.with_pane_process_mut(key, |record| {
                        record
                            .process_mut()
                            .set_wait_item(Some(wait))
                    })
                    .unwrap();
                    let cleanup = Arc::downgrade(&core);
                    let callback_log = Rc::clone(&log);
                    install_prompt(&core, key, move || {
                        let core = cleanup
                            .upgrade()
                            .unwrap();
                        let ui = core.ui_borrow();
                        assert_eq!(
                            core.client_borrow()
                                .queue()
                                .running(crate::queue::QueueOwner::Global),
                            Some(wait)
                        );
                        assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(false));
                        core.mux_borrow()
                            .with_registry(|registry| {
                                let screens = core
                                    .mux_borrow()
                                    .screens()
                                    .borrow();
                                let screen = screens
                                    .get(key)
                                    .unwrap();
                                let pane = registry
                                    .pane(key)
                                    .unwrap();
                                assert_eq!(registry.pane_key_by_id(pane.id()), None);
                                assert!(
                                    pane.flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                                assert_eq!(
                                    ui.with_pane_ui(key, U::pane_ui::mode_count)
                                        .unwrap(),
                                    1
                                );
                                assert!(
                                    screen
                                        .input_parser_owner()
                                        .is_some()
                                );
                                assert!(pane::pending_lifecycle(pane).is_none());
                                assert_eq!(model_registry::pane_pins(registry, key), Some(1));
                            });
                        for peer in &mut peers {
                            assert_eq!(
                                peer.read(&mut [0])
                                    .unwrap_err()
                                    .kind(),
                                ErrorKind::WouldBlock
                            );
                        }
                        assert_eq!(
                            ui.emulator()
                                .with_input_parser(input, |_| ()),
                            Some(())
                        );
                        callback_log
                            .borrow_mut()
                            .extend([
                                "wait continued at prompt",
                                "identity detached at prompt",
                                "prompt on_free",
                            ]);
                    });

                    // When
                    crate::server::test_support::window_lifecycle::destroy_pane(core.server_borrow(), key);

                    // Then: snapshots here do not imply a total order between these non-callback steps.
                    assert_eq!(
                        ui.emulator()
                            .with_input_parser(input, |_| ()),
                        None
                    );
                    assert_eq!(crate::app::test_support::registered_parser_count(&core), 0);
                    log.borrow_mut()
                        .push("parser unregistered after destroy");
                    assert!(
                        !mux.deadlines()
                            .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneResize)
                    );
                    log.borrow_mut()
                        .push("pane deadlines removed after destroy");
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let mut screens = mux
                            .screens()
                            .borrow_mut();
                        let screen = screens
                            .get_mut(key)
                            .unwrap();
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        assert!(sync_dirty_rows(screen).is_empty());
                        assert!(
                            !processes
                                .get(key)
                                .unwrap()
                                .io()
                                .has_pending_resizes()
                        );
                        assert!(
                            screen
                                .input_parser_owner()
                                .is_none()
                        );
                        assert!(
                            processes
                                .get(key)
                                .unwrap()
                                .io()
                                .descriptor()
                                .is_some()
                                && processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .pipe_descriptor()
                                    .is_some()
                        );
                        assert!(pane::pending_lifecycle(pane).is_some());
                    });
                    log.borrow_mut()
                        .extend(["resizes cleared after destroy", "Reclaim pending"]);
                    assert!(!driver.has_deferred_frees());
                    assert_eq!(
                        *log.borrow(),
                        [
                            "wait continued at prompt",
                            "identity detached at prompt",
                            "prompt on_free",
                            "mode free",
                            "parser unregistered after destroy",
                            "pane deadlines removed after destroy",
                            "resizes cleared after destroy",
                            "Reclaim pending"
                        ]
                    );
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        core.command_borrow(),
                        &mut driver.io_context(),
                    );
                    driver.dispatch_deferred_frees();
                    // The continued waiter stays queued until the queue runs; drop requires an empty queue.
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
            /// Runs the real server lifecycle, observing descriptor closure at each notification boundary.
            fn server_destroy_trace(status_ready: bool, remain: bool) -> Vec<&'static str> {
                run_role(|| async {
                    let owner = test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let (_, key, _) = crate::app::test_support::split_window(&core, 81, 24);
                    let peers = Rc::new(RefCell::new(crate::mux::test_support::install_endpoints(
                        core.mux_borrow(),
                        key,
                    )));
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        if status_ready {
                            pane.record_exit_status(
                                processes
                                    .get_mut(key)
                                    .unwrap()
                                    .process_mut(),
                                7 << 8,
                            );
                        }
                        pane.options_mut()
                            .set_number(b"remain-on-exit", i64::from(remain));
                        pane.options_mut()
                            .set_string(b"remain-on-exit-format", b"", false);
                    });
                    let log: Trace = Rc::new(RefCell::new(Vec::new()));
                    let mut sinks = Vec::new();
                    for (name, label) in
                        [(b"pane-died".as_slice(), "PaneDied"), (b"pane-exited".as_slice(), "PaneExited")]
                    {
                        let callback_log = Rc::clone(&log);
                        let callback_peers = Rc::clone(&peers);
                        sinks.push(
                            Events::new(
                                core.events_borrow()
                                    .dispatch(),
                            )
                            .add_sink(
                                name,
                                probe::sink(move |event| {
                                    let mux = event
                                        .server()
                                        .mux();
                                    mux.with_registry_and_pane_process(|registry, processes| {
                                        let pane = registry
                                            .pane(key)
                                            .unwrap();
                                        assert!(
                                            processes
                                                .get(key)
                                                .unwrap()
                                                .io()
                                                .endpoint()
                                                .is_none()
                                                && processes
                                                    .get(key)
                                                    .unwrap()
                                                    .io()
                                                    .pipe_endpoint()
                                                    .is_none()
                                        );
                                        assert!(
                                            !pane
                                                .flags()
                                                .contains(PaneFlags::DESTROYED)
                                        );
                                        assert!(
                                            pane.flags()
                                                .contains(PaneFlags::STATUSREADY)
                                        );
                                        assert_eq!(registry.pane_key_by_id(pane.id()), Some(key));
                                        assert_eq!(
                                            processes
                                                .get(key)
                                                .unwrap()
                                                .process()
                                                .dead_time()
                                                .is_some(),
                                            remain
                                        );
                                    });
                                    for peer in callback_peers
                                        .borrow_mut()
                                        .iter_mut()
                                    {
                                        assert_eq!(
                                            peer.read(&mut [0])
                                                .unwrap(),
                                            0
                                        );
                                    }
                                    callback_log
                                        .borrow_mut()
                                        .extend([
                                            "PTY closed at notification",
                                            "pipe closed at notification",
                                            label,
                                        ]);
                                }),
                            ),
                        );
                    }
                    let callback_log = Rc::clone(&log);
                    let cleanup = Arc::downgrade(&core);
                    install_prompt(&core, key, move || {
                        let core = cleanup
                            .upgrade()
                            .unwrap();
                        core.mux_borrow()
                            .with_registry_and_pane_process(|registry, processes| {
                                let pane = registry
                                    .pane(key)
                                    .unwrap();
                                assert!(
                                    processes
                                        .get(key)
                                        .unwrap()
                                        .io()
                                        .endpoint()
                                        .is_none()
                                        && processes
                                            .get(key)
                                            .unwrap()
                                            .io()
                                            .pipe_endpoint()
                                            .is_none()
                                );
                                assert_eq!(
                                    pane.flags()
                                        .contains(PaneFlags::DESTROYED),
                                    status_ready && !remain
                                );
                                assert_eq!(
                                    registry.pane_key_by_id(pane.id()),
                                    if status_ready && !remain { None } else { Some(key) }
                                );
                            });
                        callback_log
                            .borrow_mut()
                            .push(if status_ready && !remain {
                                "prompt on_free"
                            } else {
                                "retained prompt cleanup"
                            });
                    });
                    let mut driver = RoleDriver::start(owner).unwrap();
                    crate::server::ServerActions::new(core.server_borrow()).destroy_pane(key, true);
                    assert!(
                        log.borrow()
                            .is_empty()
                    );
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        core.command_borrow(),
                        &mut driver.io_context(),
                    );
                    if status_ready && !remain {
                        assert_eq!(
                            mux.with_registry(|registry| model_registry::pane_pins(registry, key)),
                            Some(0)
                        );
                        assert!(driver.has_deferred_frees());
                        log.borrow_mut()
                            .push("DeferredFree queued");
                        driver.dispatch_deferred_frees();
                        assert!(mux.with_registry(|registry| {
                            registry
                                .pane(key)
                                .is_none()
                        }));
                        log.borrow_mut()
                            .push("pane reclaimed");
                    } else {
                        let ui = core.ui_borrow();
                        assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
                        mux.with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .endpoint()
                                    .is_none()
                                    && processes
                                        .get(key)
                                        .unwrap()
                                        .io()
                                        .pipe_endpoint()
                                        .is_none()
                            );
                            assert!(pane::pending_lifecycle(pane).is_none());
                            assert_eq!(model_registry::pane_pins(registry, key), Some(1));
                        });
                        log.borrow_mut()
                            .push("pane retained");
                        // Explicit fixture cleanup follows the policy boundary, with no leaked prompt owner.
                        let prompt = ui.with_pane_ui_mut(key, |ui| ui.take_prompt());
                        if let Some(Some((prompt, _))) = prompt {
                            prompt
                                .free()
                                .release(
                                    core.client_borrow()
                                        .queue(),
                                    core.client_borrow()
                                        .pins(),
                                    ui.prompt()
                                        .panes(),
                                );
                        }
                    }
                    for sink in sinks {
                        Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .remove_sink(sink);
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                    log.borrow()
                        .clone()
                })
                .unwrap()
            }

            /// Given a status-ready remaining pane, when server destruction closes it, then FD closure precedes PaneDied.
            #[test]
            fn server_destroy_closes_both_descriptors_before_pane_died() {
                // Given / When
                let log = server_destroy_trace(true, true);
                // Then
                assert_eq!(
                    log,
                    [
                        "PTY closed at notification",
                        "pipe closed at notification",
                        "PaneDied",
                        "pane retained",
                        "retained prompt cleanup"
                    ]
                );
            }

            /// Given a status-ready exiting pane, when server destruction closes it, then notification precedes detach and deferred reclaim.
            #[test]
            fn server_destroy_closes_both_descriptors_before_pane_exited_and_model_cleanup() {
                // Given / When
                let log = server_destroy_trace(true, false);
                // Then
                assert_eq!(
                    log,
                    [
                        "PTY closed at notification",
                        "pipe closed at notification",
                        "PaneExited",
                        "prompt on_free",
                        "DeferredFree queued",
                        "pane reclaimed"
                    ]
                );
            }

            /// Given a pane without wait status, when its server close completes, then no exit notification or model cleanup runs.
            #[test]
            fn server_destroy_without_status_closes_descriptors_but_does_not_notify() {
                // Given / When
                let log = server_destroy_trace(false, false);
                // Then
                assert_eq!(log, ["pane retained", "retained prompt cleanup"]);
            }
            /// Given an open pane without wait status, when PTY EOF arrives first, then EXITED alone permits closure but not notification.
            #[test]
            fn pty_eof_first_preserves_missing_status_until_later_reap_policy() {
                run_role(|| async {
                    // Given
                    let owner = test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let (_, key, _) = crate::app::test_support::split_window(&core, 81, 24);
                    let [pty_peer, mut pipe_peer] =
                        crate::mux::test_support::install_endpoints(core.mux_borrow(), key);
                    let log: Trace = Rc::new(RefCell::new(Vec::new()));
                    let callback_log = Rc::clone(&log);
                    let sink = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        b"pane-died",
                        probe::sink(move |event| {
                            let mux = event
                                .server()
                                .mux();
                            mux.with_registry_and_pane_process(|registry, processes| {
                                let pane = registry
                                    .pane(key)
                                    .unwrap();
                                assert_eq!(
                                    processes
                                        .get(key)
                                        .unwrap()
                                        .process()
                                        .exit_status(),
                                    9 << 8
                                );
                                assert!(
                                    processes
                                        .get(key)
                                        .unwrap()
                                        .io()
                                        .endpoint()
                                        .is_none()
                                        && processes
                                            .get(key)
                                            .unwrap()
                                            .io()
                                            .pipe_endpoint()
                                            .is_none()
                                );
                                assert!(
                                    pane.flags()
                                        .contains(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                                );
                            });
                            callback_log
                                .borrow_mut()
                                .push("PaneDied after status");
                        }),
                    );
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let source = mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        assert!(
                            !pane.is_destroy_ready(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io(),
                                processes
                                    .get(key)
                                    .unwrap()
                                    .process()
                                    .wait_item(),
                                processes
                                    .get(key)
                                    .unwrap()
                                    .process()
                                    .editor_pending()
                            ),
                            "EXITED is required"
                        );
                        let mut io = driver.io_context();
                        let (resources, ready) = io
                            .io()
                            .resources_and_endpoint_ready();
                        let record = processes
                            .get_mut(key)
                            .unwrap();
                        let endpoint = record
                            .io_mut()
                            .endpoint_mut()
                            .unwrap();
                        endpoint.open(resources, ready);
                        processes
                            .get(key)
                            .unwrap()
                            .io()
                            .endpoint()
                            .unwrap()
                            .source()
                            .unwrap()
                    });

                    // When: service a real EOF, then route the terminal event through the production path.
                    drop(pty_peer);
                    let mut terminal = None;
                    for _ in 0..16 {
                        driver.dispatch_endpoint_turn(|_, ready| {
                            if ready != source {
                                return;
                            }
                            terminal = mux
                                .with_pane_process_mut(key, |record| {
                                    record
                                        .io_mut()
                                        .endpoint_mut()
                                        .unwrap()
                                        .service()
                                        .into_iter()
                                        .flatten()
                                        .find(|event| {
                                            matches!(
                                                event,
                                                EndpointEvent::Terminal {
                                                    cause: StreamTerminalCause::Eof
                                                }
                                            )
                                        })
                                })
                                .flatten();
                        });
                        if terminal.is_some() {
                            break;
                        }
                        tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress())
                            .await
                            .unwrap()
                            .unwrap();
                    }
                    let event = terminal.expect("real PTY-slot EOF");
                    window_pane_endpoint_event(core.server_borrow(), key, source, &event);
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::EXITED)
                        );
                        assert!(
                            !pane
                                .flags()
                                .contains(PaneFlags::STATUSREADY)
                        );
                        let process = processes
                            .get(key)
                            .unwrap()
                            .process();
                        assert_eq!(process.exit_status(), 0);
                        assert!(
                            pane.is_destroy_ready(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io(),
                                process.wait_item(),
                                process.editor_pending()
                            )
                        );
                        assert!(pane::pending_lifecycle(pane).is_some());
                    });
                    log.borrow_mut()
                        .push("EOF sets EXITED without status");
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        core.command_borrow(),
                        &mut driver.io_context(),
                    );
                    assert_eq!(
                        pipe_peer
                            .read(&mut [0])
                            .unwrap(),
                        0
                    );
                    assert_eq!(*log.borrow(), ["EOF sets EXITED without status"]);
                    log.borrow_mut()
                        .push("close without notification");

                    // Then: the real reaper entry is tested in the role module; here apply its POD status and policy.
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        pane.record_exit_status(
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut(),
                            9 << 8,
                        );
                        pane.options_mut()
                            .set_number(b"remain-on-exit", 1);
                        pane.options_mut()
                            .set_string(b"remain-on-exit-format", b"", false);
                    });
                    log.borrow_mut()
                        .push("later raw status recorded");
                    crate::server::ServerActions::new(core.server_borrow()).destroy_pane(key, true);
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        core.command_borrow(),
                        &mut driver.io_context(),
                    );
                    assert_eq!(
                        *log.borrow(),
                        [
                            "EOF sets EXITED without status",
                            "close without notification",
                            "later raw status recorded",
                            "PaneDied after status"
                        ]
                    );
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given a destroyed pane with queued teardown actions, when closure completes,
            /// then pending work detaches before initial-pin release and zero pins only enqueue deferred reclaim.
            #[test]
            fn destroyed_completion_removes_pending_fifo_before_unpin_and_defers_final_reclaim() {
                run_role(|| async {
                    // Given
                    let owner = test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let key = crate::app::test_support::pane(&core, Size::default());
                    let mut peers = crate::mux::test_support::install_endpoints(core.mux_borrow(), key);
                    let log: Trace = Rc::new(RefCell::new(Vec::new()));
                    assert_eq!(mux.with_registry(|registry| model_registry::pane_pins(registry, key)), Some(1));
                    let mut driver = RoleDriver::start(owner).unwrap();
                    crate::server::test_support::window_lifecycle::destroy_pane(core.server_borrow(), key);
                    Panes::enqueue_pane_lifecycle(mux, key, PaneCloseAction::PipeClose);
                    Panes::enqueue_pane_lifecycle(
                        mux,
                        key,
                        PaneCloseAction::ServerDestroy {
                            notify: true,
                        },
                    );

                    // When
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        core.command_borrow(),
                        &mut driver.io_context(),
                    );

                    // Then
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert!(pane::pending_lifecycle(pane).is_none());
                        assert!(
                            processes
                                .get(key)
                                .unwrap()
                                .io()
                                .endpoint()
                                .is_none()
                                && processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .pipe_endpoint()
                                    .is_none()
                        );
                        assert_eq!(model_registry::pane_pins(registry, key), Some(0));
                    });
                    for peer in &mut peers {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap(),
                            0
                        );
                    }
                    log.borrow_mut()
                        .extend([
                            "endpoints closed at completion",
                            "pending FIFO removed at completion",
                            "initial pin released",
                        ]);
                    assert!(mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    }));
                    assert!(driver.has_deferred_frees());
                    log.borrow_mut()
                        .push("zero pins enqueue DeferredFree without reclaim");
                    driver.dispatch_deferred_frees();
                    assert!(mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_none()
                    }));
                    log.borrow_mut()
                        .push("DeferredFree reclaims pane");
                    assert_eq!(
                        *log.borrow(),
                        [
                            "endpoints closed at completion",
                            "pending FIFO removed at completion",
                            "initial pin released",
                            "zero pins enqueue DeferredFree without reclaim",
                            "DeferredFree reclaims pane"
                        ]
                    );
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }
        mod hooks_monitor {
            //! What a hook option owns while it monitors, and hands back when it stops.
            //!
            //! A hook's monitor set is named by a key, so replacing or removing the hook
            //! has to destroy the set the old `hooks_monitor` named exactly once: the key
            //! is taken when the set goes, and a stale one would otherwise name whatever
            //! the registry hands out next.

            use std::sync::Arc;

            use crate::app::core::test_support::test_core;
            use crate::config::options::{OptionOwner, OptionScope};
            use crate::deadline::{DeadlineKind, DeadlineOwner};
            use crate::events::hooks::{HookMonitor, HookMonitorSpec, Hooks};
            use crate::events::monitor::{MonitorNotifyFlags, MonitorTargetKind};
            use crate::events::test_support as E;
            use crate::mux::test_support::{model_registry, register_session};

            const HOOK_NAME: &str = "@monitor-test";

            /// Runs production model teardown through its normal lifecycle and deferred-free boundaries.
            fn assert_model_owner_cleanup(scope: OptionScope) {
                crate::app::driver::run_role(|| async {
                    let owner = test_core();
                    let core = Arc::downgrade(&owner.shared_state())
                        .upgrade()
                        .unwrap();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let mux = core.mux_borrow();
                    let events = core.events_borrow();
                    let server = core.server_borrow();
                    let session = mux.with_registry_mut(|models| {
                        crate::command::test_support::insert_session(models, b"owner", 0, 0)
                    });
                    let link =
                        crate::command::test_support::link_window(core.server_borrow(), session, 0, b"owner");
                    let target = mux.with_registry(|models| {
                        models
                            .targets()
                            .winlink_target(link)
                    });
                    let retained = register_session(mux, 99, b"retained", 1);
                    let option_owner = match scope {
                        OptionScope::SESSION => OptionOwner::Session(session),
                        OptionScope::WINDOW => OptionOwner::Window(
                            target
                                .window
                                .unwrap(),
                        ),
                        OptionScope::PANE => OptionOwner::Pane(
                            target
                                .pane
                                .unwrap(),
                        ),
                        _ => unreachable!(),
                    };
                    Hooks::new(events).add_monitor(
                        HookMonitorSpec {
                            name: HOOK_NAME.as_bytes(),
                            kind: MonitorTargetKind::MONITOR_SESSION,
                            id: -1,
                            format: b"#{session_name}",
                            flags: MonitorNotifyFlags::empty(),
                        },
                        target,
                        Some(retained),
                        scope,
                        false,
                    );
                    let key = core
                        .options(option_owner)
                        .with_entry(HOOK_NAME.as_bytes(), |entry| {
                            HookMonitor::new(
                                events.hook_monitors(),
                                entry
                                    .unwrap()
                                    .monitor()
                                    .unwrap(),
                            )
                            .unwrap()
                            .key()
                            .unwrap()
                        });
                    assert_eq!(
                        mux.with_registry(|models| model_registry::session_pins(models, retained)),
                        Some(2)
                    );
                    assert_eq!(
                        events
                            .dispatch()
                            .with_registry_mut(|registry| E::event_registry::sink_count(registry)),
                        1
                    );
                    assert!(
                        mux.deadlines()
                            .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
                    );

                    match scope {
                        OptionScope::SESSION => {
                            crate::server::session_links::destroy(server, session, false, "monitor owner test")
                        }
                        OptionScope::WINDOW => crate::server::window_lifecycle::remove_link(server, link, None),
                        OptionScope::PANE => crate::server::pane_selection::remove_pane(
                            server,
                            target
                                .window
                                .unwrap(),
                            target
                                .pane
                                .unwrap(),
                        ),
                        _ => unreachable!(),
                    }
                    crate::command::pane_lifecycle::dispatch_lifecycle(
                        core.command_borrow(),
                        &mut driver.io_context(),
                    );
                    driver.dispatch_deferred_frees();

                    mux.with_registry(|models| {
                        let removed = match scope {
                            OptionScope::SESSION => models
                                .session(session)
                                .is_none(),
                            OptionScope::WINDOW => models
                                .window_storage(
                                    target
                                        .window
                                        .unwrap(),
                                )
                                .is_none(),
                            OptionScope::PANE => models
                                .pane(
                                    target
                                        .pane
                                        .unwrap(),
                                )
                                .is_none(),
                            _ => unreachable!(),
                        };
                        assert!(removed, "model owner survived teardown: {scope:?}");
                        assert_eq!(model_registry::session_pins(models, retained), Some(1));
                    });
                    assert!(crate::app::core::test_support::with_monitors_mut(&core, |sets| {
                        sets.get_mut(key)
                            .is_none()
                    }));
                    assert_eq!(
                        events
                            .dispatch()
                            .with_registry_mut(|registry| E::event_registry::sink_count(registry)),
                        0
                    );
                    assert!(
                        !mux.deadlines()
                            .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
                    );
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C hooks.c:326 and monitor.c:574 release a session option's monitor when its model owner is freed.
            #[test]
            fn destroying_session_option_owner_releases_its_monitor() {
                assert_model_owner_cleanup(OptionScope::SESSION);
            }

            /// C hooks.c:326 and monitor.c:574 release a window option's monitor when its model owner is freed.
            #[test]
            fn destroying_window_option_owner_releases_its_monitor() {
                assert_model_owner_cleanup(OptionScope::WINDOW);
            }

            /// C hooks.c:326 and monitor.c:574 release a pane option's monitor when its model owner is freed.
            #[test]
            fn destroying_pane_option_owner_releases_its_monitor() {
                assert_model_owner_cleanup(OptionScope::PANE);
            }
        }
    }
    mod owned_pipe_pane_request {
        mod error_text {
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::finish_loading;
            use crate::command::test_support::owned_pipe_pane_request::run_pipe_pane_request;
            use crate::format::{FormatFlags, FormatTag, FormatTree};
            use crate::kernel::geometry::Size;
            use crate::mux::window::pipe_command_request::PipeCommandRequest;

            /// Given an exhausted descriptor limit, when pipe-pane and a format job start, then their errors stay exact.
            #[test]
            fn descriptor_exhaustion_preserves_user_visible_errors() {
                use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

                const CHILD_ENV: &str = "SOMA_PIPE_PANE_ERROR_CHILD";
                if std::env::var_os(CHILD_ENV).is_none() {
                    soma_test_harness::run_isolated_child(
                        CHILD_ENV,
                        "app::driver_turns::tests::owned_pipe_pane_request::error_text::descriptor_exhaustion_preserves_user_visible_errors",
                    );
                    return;
                }

                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).expect("test driver");
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let globals = core
                        .mux_borrow()
                        .globals();
                    for name in [b"message-limit".as_slice(), b"default-terminal"] {
                        globals
                            .global_options()
                            .borrow_mut()
                            .set_default(
                                crate::config::options::OptionDef::find(name).expect("test option"),
                                None,
                            );
                    }
                    let pane = crate::app::test_support::pane(&core, Size::default());
                    let item = core
                        .client_borrow()
                        .admission()
                        .append(None, crate::command::test_support::empty_command(core.client_borrow()));
                    let request = PipeCommandRequest::new(
                        item,
                        pane,
                        Some(
                            b"printf job"
                                .as_slice()
                                .into(),
                        ),
                        false,
                        true,
                    );
                    let mut tree =
                        FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
                    assert!(
                        tree.expand(b"#(printf job)")
                            .is_empty()
                    );
                    let limit = getrlimit(Resource::Nofile);
                    setrlimit(
                        Resource::Nofile,
                        Rlimit {
                            current: Some(0),
                            ..limit
                        },
                    )
                    .expect("limit descriptors");
                    // When
                    let result = run_pipe_pane_request(
                        core.command_borrow(),
                        &request,
                        driver
                            .io_context()
                            .io(),
                    );
                    driver.dispatch_format_starts(&mut 16);
                    setrlimit(Resource::Nofile, limit).expect("restore descriptors");
                    // Then
                    assert!(result.is_err());
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        b"message: socketpair error: Too many open files"
                    );
                    assert_eq!(tree.expand(b"#(printf job)"), b"<'printf job' didn't start>");
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    driver
                        .shutdown()
                        .await
                        .expect("test shutdown");
                })
                .expect("test runtime");
            }
        }

        mod endpoint_routing {
            use crate::app::test_support::receive_input;
            use crate::kernel::geometry::Size;
            use crate::kernel::model_key::PaneKey;
            use crate::runtime::NativeEndpoint;

            /// Given an open pipe and a pending PTY, when dispatch services binary pipe input, then only its pane queues it.
            #[test]
            fn dispatch_routes_pipe_output_to_its_pane() {
                use std::io::Write;
                use std::time::Duration;

                // Given
                crate::app::driver::run_role(|| async {
                    let core = crate::app::core::test_support::test_core();
                    let root = core.shared_state();
                    let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                    let (key, [_pane_peer, mut pipe_peer]) = registered_pipe_pane(&root, &mut driver, b"").await;
                    let mux = root.mux_borrow();
                    mux.with_pane_process_mut(key, |record| {
                        let pane = record.io_mut();
                        let mut io = driver.io_context();
                        let (resources, ready) = io
                            .io()
                            .resources_and_endpoint_ready();
                        pane.pipe_endpoint_mut()
                            .expect("pipe endpoint")
                            .open(resources, ready);
                    });

                    // When
                    pipe_peer
                        .write_all(b"in\0\xff")
                        .expect("binary pipe input");
                    for _ in 0..16 {
                        if let Ok(progress) =
                            tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress()).await
                        {
                            progress.expect("endpoint progress");
                        }
                        driver.dispatch_endpoints();
                        if mux
                            .with_pane_process(key, |record| {
                                let pane = record.io();
                                pane.endpoint()
                                    .expect("pane endpoint")
                                    .pending_write_bytes()
                                    == 4
                            })
                            .unwrap()
                        {
                            break;
                        }
                    }

                    // Then
                    mux.with_pane_process(key, |record| {
                        let pane = record.io();
                        assert_eq!(
                            pane.endpoint()
                                .expect("pane endpoint")
                                .pending_write_bytes(),
                            4
                        );
                        assert!(
                            pane.pipe_endpoint()
                                .expect("pipe endpoint")
                                .ingress()
                                .is_empty()
                        );
                    });
                    driver
                        .shutdown()
                        .await
                        .expect("test shutdown");
                })
                .expect("test runtime");
            }

            /// A retained pane with a pending PTY and a pipe that has read its input from a live peer.
            async fn registered_pipe_pane(
                core: &crate::app::core::CoreState,
                driver: &mut crate::app::driver::RoleDriver,
                input: &[u8],
            ) -> (PaneKey, [std::os::unix::net::UnixStream; 2]) {
                use std::os::unix::net::UnixStream;

                let window = crate::command::test_support::window(
                    core.server_borrow(),
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let key = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                let (pane_socket, pane_peer) = UnixStream::pair().expect("pane socket");
                let (pipe_socket, mut pipe_peer) = UnixStream::pair().expect("pipe socket");
                let mut pipe = NativeEndpoint::create(pipe_socket.into(), true, true);
                if !input.is_empty() {
                    receive_input(driver, |edit| edit(&mut pipe), &mut pipe_peer, input).await;
                }
                core.mux_borrow()
                    .with_pane_process_mut(key, |record| {
                        let pane = record.io_mut();
                        pane.install_endpoint(NativeEndpoint::create(pane_socket.into(), true, true));
                        pane.start_pipe(pipe);
                    });
                (key, [pane_peer, pipe_peer])
            }
        }

        mod completion_order {
            use crate::app::driver::{RoleDriver, run_role};
            use crate::app::test_support::control::queued_client;
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::owned_pipe_pane_request::{
                cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request,
                fail_pipe_pane_close,
            };
            use crate::command::test_support::synthetic::{DEFERRED_PIPE, SIBLING, STDIN_WAIT};
            use crate::command::test_support::{recorded_runs, recording_command, synthetic_command};
            use crate::events::Events;
            use crate::kernel::client_flags::ClientFlags;
            use crate::kernel::queue_item::QueueFlow;
            use crate::language::CmdList;
            use crate::language::test_support::command_from_spec;
            use crate::mux::session::Sessions;
            use crate::mux::window::Panes;
            use crate::mux::window::pipe_command_request::PipeCommandRequest;
            use crate::queue::cmdq_get_command;
            use crate::queue::{QueueState, QueueStateFlags};
            use crate::server::test_support::probe;
            use std::cell::Cell;
            use std::io;
            use std::rc::Rc;

            /// C command completion fires hooks before guards and failed-group removal, then drains successors (cmd-queue.c:629-655,756-775).
            #[test]
            fn pipe_results_finish_hooks_and_guards_before_same_queue_drain() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let events = core.events_borrow();
                    crate::command::test_support::initialize_options(core.mux_borrow());
                    let session = crate::app::test_support::clients::session(&core, b"pipe-completion");
                    let link =
                        crate::command::test_support::link_window(core.server_borrow(), session, 0, b"pipe");
                    Sessions::new(mux).pin(session, b"completion witness");
                    let (pane, other) = mux.with_registry(|registry| {
                        let link = registry
                            .winlink(link)
                            .unwrap();
                        let window = link
                            .window_key()
                            .unwrap();
                        let panes = registry
                            .window(window)
                            .unwrap()
                            .panes();
                        (panes[0], panes[1])
                    });
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let clients = core.client_borrow();
                    for outcome in
                        ["close-only", "complete", "close-failure", "cancelled", "mismatched", "missing"]
                    {
                        let client = queued_client(&core);
                        clients.with_registry_and_clients_mut(|models, clients| {
                            let client = clients
                                .client_mut(client)
                                .unwrap();
                            client.set_session(models.session(session));
                            client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                        });
                        let mut list = CmdList::new(
                            clients
                                .queue()
                                .list_groups(),
                            mux.widths(),
                        );
                        list.append(command_from_spec(
                            &DEFERRED_PIPE,
                            Default::default(),
                            None,
                            0,
                            Default::default(),
                        ));
                        list.append(command_from_spec(
                            &SIBLING,
                            Default::default(),
                            None,
                            0,
                            Default::default(),
                        ));
                        let state =
                            mux.with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::CONTROL));
                        let dispatched = Rc::new(Cell::new(None));
                        let dispatched_item = Rc::clone(&dispatched);
                        let dispatch_sink = Events::new(events.dispatch()).add_sink(
                            b"test-pipe-dispatch",
                            probe::sink(move |context| {
                                dispatched_item.set(crate::events::test_support::notification_data::queue_item(
                                    context.data(),
                                ));
                            }),
                        );
                        clients
                            .admission()
                            .append(Some(client), cmdq_get_command(Rc::new(list), Some(Rc::new(state))));
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        let pending = dispatched
                            .get()
                            .unwrap();
                        Events::new(events.dispatch()).remove_sink(dispatch_sink);
                        let fails = !matches!(outcome, "close-only" | "complete");
                        let observed = Rc::new(Cell::new(0));
                        let hook_observed = Rc::clone(&observed);
                        let hook = if fails {
                            b"command-error".as_slice()
                        } else {
                            b"after-pipe-pane".as_slice()
                        };
                        let sink = Events::new(events.dispatch()).add_sink(
                            hook,
                            probe::sink(move |context| {
                                let server = context.server();
                                let clients = server.clients();
                                assert_eq!(
                                    crate::events::test_support::notification_data::queue_item(context.data()),
                                    Some(pending)
                                );
                                assert!(
                                    clients
                                        .admission()
                                        .is_current(pending)
                                );
                                let lines = crate::control::test_support::reply_lines(
                                    clients,
                                    server
                                        .control()
                                        .store(),
                                    client,
                                );
                                assert!(lines[0].starts_with(b"%begin "));
                                assert_eq!(lines.len(), if fails { 2 } else { 1 });
                                hook_observed.set(hook_observed.get() + 1);
                            }),
                        );
                        let tail_observed = Rc::clone(&observed);
                        let tail_state = Rc::new(QueueState::default());
                        clients
                            .admission()
                            .append(
                                Some(client),
                                crate::command::test_support::synthetic::tail_observer(
                                    core.client_borrow(),
                                    tail_state,
                                    b"pipe-tail",
                                    &[pending],
                                ),
                            );
                        let tail_sink = Events::new(events.dispatch()).add_sink(
                            b"pipe-tail",
                            probe::sink(move |context| {
                                let server = context.server();
                                assert_eq!(tail_observed.get(), 1);
                                let lines = crate::control::test_support::reply_lines(
                                    server.clients(),
                                    server
                                        .control()
                                        .store(),
                                    client,
                                );
                                let identity = lines[0]
                                    .strip_prefix(b"%begin ")
                                    .unwrap();
                                let prefix = if fails {
                                    b"%error ".as_slice()
                                } else {
                                    b"%end ".as_slice()
                                };
                                assert_eq!(lines[if fails { 2 } else { 1 }], [prefix, identity].concat());
                                assert_eq!(
                                    lines
                                        .iter()
                                        .filter(|line| line.as_slice() == b"sibling")
                                        .count(),
                                    usize::from(!fails)
                                );
                                tail_observed.set(2);
                            }),
                        );
                        let target = if outcome == "missing" {
                            let missing = crate::app::test_support::pane(&core, Default::default());
                            crate::mux::test_support::panes::release_pane(
                                &Panes::new(mux),
                                missing,
                                b"pipe target removed",
                            );
                            driver.dispatch_deferred_frees();
                            assert!(mux.with_registry(|registry| {
                                registry
                                    .pane(missing)
                                    .is_none()
                            }));
                            missing
                        } else {
                            pane
                        };
                        let request = PipeCommandRequest::new(pending, target, None, false, false);

                        let completed = match outcome {
                            "close-only" => commit_pipe_pane_request(
                                core.command_borrow(),
                                request,
                                target,
                                &mut driver.io_context(),
                            ),
                            "complete" => complete_pipe_pane_request(
                                core.command_borrow(),
                                request,
                                Ok(QueueFlow::Normal),
                                &mut driver.io_context(),
                            ),
                            "close-failure" => {
                                fail_pipe_pane_close(core.command_borrow(), request, &mut driver.io_context())
                            }
                            "cancelled" => cancel_pipe_pane_request(
                                core.command_borrow(),
                                request,
                                &mut driver.io_context(),
                            ),
                            "mismatched" => commit_pipe_pane_request(
                                core.command_borrow(),
                                request,
                                other,
                                &mut driver.io_context(),
                            ),
                            "missing" => commit_pipe_pane_request(
                                core.command_borrow(),
                                request,
                                target,
                                &mut driver.io_context(),
                            ),
                            _ => unreachable!(),
                        };

                        assert!(completed, "{outcome}");
                        assert_eq!(observed.get(), 2, "completion must drain before returning: {outcome}");
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        assert_eq!(observed.get(), 2);
                        Events::new(events.dispatch()).remove_sink(sink);
                        Events::new(events.dispatch()).remove_sink(tail_sink);
                    }
                    Sessions::new(mux).unpin(session, b"completion witness");
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C window_pane_input_callback resumes EOF/error completion once, including a cancelled read (window.c:2575-2588).
            #[test]
            fn stdin_eof_error_and_cancel_resume_a_waiting_queue_once() {
                use crate::client::file::ClientFiles;
                use crate::mux::window::PaneFlags;
                use std::os::unix::net::UnixStream;

                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    crate::command::test_support::initialize_options(core.mux_borrow());
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let clients = core.client_borrow();
                    for outcome in ["eof", "error", "cancel"] {
                        let pane = crate::app::test_support::pane(&core, Default::default());
                        core.mux_borrow()
                            .with_registry_mut(|registry| {
                                registry
                                    .pane_mut(pane)
                                    .unwrap()
                                    .insert_flags(PaneFlags::EMPTY)
                            });
                        let (socket, _peer) = UnixStream::pair().unwrap();
                        let client = crate::app::test_support::connect_client(&core, &mut driver, socket.into());
                        let state = QueueState::new(
                            Some(crate::kernel::target::ResolvedTarget {
                                pane: Some(pane),
                                ..crate::kernel::target::ResolvedTarget::EMPTY
                            }),
                            None,
                            QueueStateFlags::empty(),
                        );
                        clients
                            .admission()
                            .append(
                                Some(client),
                                synthetic_command(core.client_borrow(), &STDIN_WAIT, &[], Some(Rc::new(state))),
                            );
                        let count = Rc::new(QueueState::default());
                        clients
                            .admission()
                            .append(
                                Some(client),
                                recording_command(core.client_borrow(), Rc::clone(&count), b"tail"),
                            );
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        let file = clients
                            .files()
                            .with_registry(|registry| {
                                registry
                                    .client_file_keys_all()
                                    .next()
                                    .unwrap()
                            });
                        let files = ClientFiles::new(clients);
                        if outcome == "cancel" {
                            files.cancel(file);
                        }
                        let result = if outcome == "error" {
                            Err(io::Error::from(rustix::io::Errno::IO))
                        } else {
                            Ok(())
                        };
                        assert!(files.fire_done(file, result));
                        assert!(!files.fire_done(file, Ok(())), "duplicate terminal delivery must be rejected");
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        assert_eq!(recorded_runs(&count, b"tail"), 0);

                        let mut remaining = driver.file_done_turn_cutoff();
                        driver.dispatch_file_work(&mut remaining);

                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        assert_eq!(recorded_runs(&count, b"tail"), 1, "{outcome}");
                        assert!(!files.fire_done(file, Ok(())));
                        assert_eq!(
                            clients
                                .files()
                                .with_registry(|registry| registry
                                    .client_file_keys_all()
                                    .count()),
                            0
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
    mod key_dispatch {
        mod dispatch_witnesses {
            use crate::app::core::CoreState;
            use crate::app::test_support::clients as test_support;
            use crate::client::ClientView;
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::prompt_probe;
            use crate::config::options::{OPTIONS_TABLE, OptionScope};
            use crate::deadline::{DeadlineKind, DeadlineOwner};
            use crate::kernel::client_flags::ClientFlags;
            use crate::kernel::geometry::Size;
            use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
            use crate::server::terminal_viewport;
            use crate::tty::test_support::term_caps;
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{Prompt, PromptFlags, PromptResult};
            use crate::ui::test_support as U;
            use std::rc::Rc;
            use tokio::time::Instant;

            /// Installs the non-command defaults needed by dispatch and its focus/redraw effects.
            fn default_options(core: &CoreState) {
                let globals = core
                    .mux_borrow()
                    .globals();
                for definition in OPTIONS_TABLE {
                    if definition
                        .kind
                        .is_command()
                    {
                        continue;
                    }
                    let store = if definition
                        .scope
                        .contains(OptionScope::SERVER)
                    {
                        globals.global_options()
                    } else if definition
                        .scope
                        .contains(OptionScope::SESSION)
                    {
                        globals.global_session_options()
                    } else {
                        globals.global_window_options()
                    };
                    store
                        .borrow_mut()
                        .set_default(definition, None);
                }
            }

            /// Creates an attached input target with real geometry and the non-command option defaults.
            fn attached_target(core: &CoreState) -> (WindowKey, PaneKey, ClientKey) {
                default_options(core);
                let mux = core.mux_borrow();
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                crate::server::layout_fix::init(core.server_borrow(), window, pane);
                mux.with_registry_mut(|models| {
                    crate::mux::test_support::window::set_active_key(
                        models
                            .window_mut(window)
                            .unwrap(),
                        Some(pane),
                    )
                });
                let session = test_support::session(core, b"dispatch");
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|models| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link))
                });
                let client = test_support::register_test_client_with_flags_and_session(
                    core,
                    b"dispatch",
                    ClientFlags::TERMINAL,
                    Some(session),
                );
                ClientView::new(core.client_borrow(), client).update(|client| {
                    client
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 20,
                                height: 5,
                            },
                            Size::default(),
                        );
                    let mut term = Box::new(term_caps::unregistered(b"test"));
                    term.apply(b"Sync=S%p1%d;", false);
                    term.apply(b"cup=C%i%p1%d;%p2%d;", false);
                    client
                        .tty_mut()
                        .install_term(term);
                });
                terminal_viewport::update_client(core.server_borrow(), client);
                ClientView::new(core.client_borrow(), client).set_key_table(None);
                (window, pane, client)
            }

            /// Click expiry dispatches synchronously through the driver before clearing even reentrant click state.
            #[test]
            fn click_deadline_dispatches_before_clearing_pending_click_flags() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let (_, _, client) = attached_target(&core);
                let delivered = Rc::new(std::cell::Cell::new(false));
                let callback_delivered = Rc::clone(&delivered);
                let callback_core = core.clone();
                let prompt = Prompt::new(
                    core.ui_borrow()
                        .prompt(),
                    PromptOptions {
                        flags: PromptFlags::KEY | PromptFlags::NO_FORMAT,
                        continuation: Some(prompt_probe::input(move |_, _, _, _| {
                            ClientView::new(callback_core.client_borrow(), client).update(|client| {
                                assert!(
                                    client
                                        .flags()
                                        .contains(ClientFlags::TRIPLE_CLICK)
                                );
                                client.set_click_pending(ClientFlags::DOUBLE_CLICK);
                            });
                            callback_delivered.set(true);
                            PromptResult::PROMPT_CLOSE
                        })),
                        ..PromptOptions::default()
                    },
                );
                core.ui_borrow()
                    .with_client_and_view_mut(client, |client, view| {
                        client.set_click_pending(ClientFlags::TRIPLE_CLICK);
                        U::client_view::install_prompt(view, prompt);
                    })
                    .unwrap();
                let deadlines = core
                    .mux_borrow()
                    .deadlines();
                deadlines.arm(
                    DeadlineOwner::Client(client),
                    DeadlineKind::ClientClick,
                    deadlines.new_deadline_order(),
                    Instant::now(),
                );

                driver.dispatch_client_deadlines();

                assert!(delivered.get());
                ClientView::new(core.client_borrow(), client).read(|client| {
                    assert!(
                        !client
                            .flags()
                            .intersects(ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK)
                    );
                });
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
            }
        }
    }
    mod format_jobs {
        use crate::app::core::CoreState;
        use crate::kernel::model_key::FormatJobKey;

        fn format_job_update(core: &CoreState, lines: Vec<Vec<u8>>, key: FormatJobKey) {
            crate::command::test_support::format_jobs::apply_update(core.command_borrow(), key, lines);
        }

        fn format_job_complete(core: &CoreState, output: Vec<u8>, key: FormatJobKey) {
            crate::command::test_support::format_jobs::apply_complete(core.command_borrow(), key, output);
        }

        mod lifecycle_witness {
            use super::{format_job_complete, format_job_update};
            use crate::app::driver::{RoleDriver, run_role};
            use crate::app::test_support::clients::register_test_client;
            use crate::command::jobs::drive as drive_job;
            use crate::format::test_support as F;
            use crate::format::{FormatFlags, FormatTag, FormatTree};
            use crate::kernel::client_flags::ClientFlags;
            use crate::kernel::environment::Environment;
            use crate::process::{JobOwner, JobRequest};
            use soma_test_harness::run_isolated_child;
            use std::time::Duration;
            use tokio::time::timeout;

            /// C format.c:515 and job.c:269 retire lost-client jobs before client unref (server-client.c:438).
            #[test]
            fn lost_client_close_release_runs_with_real_job_in_a_sandbox() {
                run_isolated_child(
                    "SOMA_FORMAT_LOST_CLIENT_CHILD",
                    "app::driver_turns::tests::format_jobs::lifecycle_witness::lost_client_close_release_child",
                );
            }

            /// C format.c:462,515 detach the client cache before job_free; job.c:269 releases its owner once.
            #[test]
            fn lost_client_close_release_child() {
                if std::env::var_os("SOMA_FORMAT_LOST_CLIENT_CHILD").is_none() {
                    return;
                }
                let core = crate::app::core::test_support::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                *globals
                    .global_environment()
                    .borrow_mut() = Environment::default();
                core.set_socket_path(
                    b"/tmp/soma-format-lost-client-test"
                        .as_slice()
                        .into(),
                );
                run_role(|| async move {
                    let root = core.shared_state();
                    let mut driver = RoleDriver::start(core).unwrap();
                    let core = root.as_ref();
                    let formats = core.format_borrow();
                    let clients = core.client_borrow();
                    let (client, key) = {
                        let client = register_test_client(core, b"lost-job-client");
                        let mut tree =
                            FormatTree::new(formats, Some(client), None, FormatTag::None, FormatFlags::STATUS);
                        assert_eq!(tree.expand(b"#(sleep 30)"), b"");
                        let key = formats
                            .jobs()
                            .with_registry(|jobs| {
                                F::format_job_registry::format_job_key(
                                    jobs,
                                    client,
                                    FormatTag::None,
                                    b"sleep 30",
                                )
                                .unwrap()
                            });
                        drop(tree);
                        (client, key)
                    };
                    let mut starts = driver.format_start_turn_cutoff();
                    assert_eq!(starts, 1);
                    driver.dispatch_format_starts(&mut starts);
                    let job = {
                        let mut io = driver.io_context();
                        let job = formats
                            .jobs()
                            .with_registry(|jobs| {
                                match F::format_job::running_job(
                                    F::format_job_registry::format_job(jobs, key).unwrap(),
                                ) {
                                    Some(job) => job,
                                    None => panic!("real format job did not start"),
                                }
                            });
                        assert_eq!(
                            io.process_io()
                                .jobs()
                                .ids(),
                            [job]
                        );
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        F::format_job::format_lost_client(formats, client);
                        formats
                            .jobs()
                            .with_registry(|jobs| {
                                assert_eq!(
                                    jobs.format_job_keys_all()
                                        .count(),
                                    1
                                );
                                assert!(
                                    F::format_job_registry::format_job_key(
                                        jobs,
                                        client,
                                        FormatTag::None,
                                        b"sleep 30"
                                    )
                                    .is_none()
                                );
                                let owner = F::format_job_registry::format_job(jobs, key).unwrap();
                                assert_eq!(F::format_job::client(owner), None);
                                assert!(
                                    matches!(F::format_job::retiring_job(owner), Some(Some(id)) if id == job)
                                );
                            });
                        format_job_update(core, vec![b"late line".to_vec()], key);
                        format_job_complete(core, b"late tail".to_vec(), key);
                        let flags = clients.with_clients(|clients| {
                            clients
                                .client(client)
                                .unwrap()
                                .flags()
                        });
                        assert!(!flags.contains(ClientFlags::REDRAW_STATUS));
                        job
                    };
                    let mut requests = driver.job_request_turn_cutoff();
                    assert_eq!(requests, 1);
                    assert!(
                        matches!(driver.pop_job_request(&mut requests), Some(JobRequest::Close(id)) if id == job)
                    );
                    let mut io = driver.io_context();
                    crate::process::apply_job_request(
                        io.process_io()
                            .jobs_mut(),
                        JobRequest::Close(job),
                    );
                    assert_eq!(
                        formats
                            .jobs()
                            .with_registry(|jobs| jobs
                                .format_job_keys_all()
                                .count()),
                        1
                    );
                    let released = timeout(Duration::from_secs(3), async {
                        loop {
                            driver
                                .dispatch_io_turn()
                                .unwrap();
                            driver.dispatch_job_turn(|io, event| {
                                crate::command::jobs::event(core.command_borrow(), io, event)
                            });
                            if let Some(released) = drive_job(
                                core.command_borrow(),
                                driver
                                    .io_context()
                                    .process_io(),
                                job,
                            ) {
                                break released;
                            }
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .unwrap();
                    let mut io = driver.io_context();
                    assert!(matches!(released.owner(), JobOwner::FormatJob(owner) if owner == key));
                    assert!(
                        io.process_io()
                            .jobs()
                            .is_empty()
                    );
                    assert_eq!(
                        formats
                            .jobs()
                            .with_registry(|jobs| jobs
                                .format_job_keys_all()
                                .count()),
                        1
                    );
                    crate::command::jobs::release(core.command_borrow(), released);
                    assert_eq!(
                        formats
                            .jobs()
                            .with_registry(|jobs| jobs
                                .format_job_keys_all()
                                .count()),
                        0
                    );
                    assert!(drive_job(core.command_borrow(), io.process_io(), job).is_none());
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                    timeout(Duration::from_secs(3), driver.shutdown())
                        .await
                        .unwrap()
                        .unwrap();
                })
                .unwrap();
            }
        }
    }
    mod run_shell {
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::test_support::clients::{register_test_client, session};
        use crate::command::queue::cmdq_next;
        use crate::command::target::FindState;
        use crate::command::test_support::run_shell::{RunShellInit, cmd_run_shell_start};
        use crate::command::test_support::{recorded_runs, recording_command};
        use crate::kernel::DeferredFree;
        use crate::kernel::target::ResolvedTarget;
        use crate::mux::session::Sessions;
        use crate::mux::test_support::model_registry;
        use crate::process::JobFlags;
        use bstr::BString;
        use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
        use std::rc::Rc;
        use std::time::Duration;

        #[derive(Clone, Copy)]
        enum ReleasePath {
            Complete,
            Cancel,
            FailedLaunch,
            Shutdown,
        }

        #[test]
        fn release_witness_normal_completion() {
            release_witness(ReleasePath::Complete);
        }

        #[test]
        fn release_witness_cancellation() {
            release_witness(ReleasePath::Cancel);
        }

        #[test]
        fn release_witness_failed_launch() {
            release_witness(ReleasePath::FailedLaunch);
        }

        #[test]
        fn release_witness_shutdown() {
            release_witness(ReleasePath::Shutdown);
        }

        /// Real queue, owner and last pins witness the release boundary without running a server.
        fn release_witness(path: ReleasePath) {
            run_role(|| async move {
                // Step 1: retain the final session/client pins and block a real queue item.
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let command = core.command_borrow();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let session = session(&core, b"job-release");
                Sessions::new(mux).pin(session, b"release witness");
                let client = register_test_client(&core, b"job-release");
                let pin = clients
                    .with_clients_mut(|clients| clients.retain(client))
                    .unwrap();
                crate::client::ClientView::new(clients, client).release();
                clients.with_clients_mut(|clients| assert!(clients.detach_client(client)));
                let item = clients
                    .admission()
                    .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                let continued = Rc::new(crate::queue::QueueState::default());
                clients
                    .admission()
                    .append(None, recording_command(core.client_borrow(), Rc::clone(&continued), b"continued"));
                let mut target = FindState::default();
                crate::command::test_support::find_state::import_target(
                    &mut target,
                    ResolvedTarget {
                        session: Some(session),
                        ..ResolvedTarget::EMPTY
                    },
                );
                let key = crate::command::test_support::run_shell::insert(
                    command,
                    RunShellInit {
                        client: Some(pin),
                        command: Some(BString::from(if matches!(path, ReleasePath::Complete) {
                            b":".as_slice()
                        } else {
                            b"exec sleep 30".as_slice()
                        })),
                        prepared: None,
                        cwd: BString::from(b"/"),
                        item: Some(item),
                        target,
                        pane: None,
                        flags: JobFlags::empty(),
                    },
                );
                let mut cutoff = core.deferred_free_turn_cutoff(64);
                while core
                    .pop_deferred_free(&mut cutoff)
                    .is_some()
                {}
                let mut driver = RoleDriver::start(owner).unwrap();
                assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Global),
                    None
                );
                assert_eq!(mux.with_registry(|models| model_registry::session_pins(models, session)), Some(1));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));

                // Step 2: launch, then select the existing completion/cancellation boundary.
                if matches!(path, ReleasePath::FailedLaunch) {
                    crate::process::job_kill_all(
                        driver
                            .io_context()
                            .process_io()
                            .jobs_mut(),
                    );
                }
                cmd_run_shell_start(command, key, &mut driver.io_context());
                if !matches!(path, ReleasePath::FailedLaunch) {
                    assert!(crate::command::test_support::run_shell::contains(command, key));
                    assert_eq!(
                        mux.with_registry(|models| model_registry::session_pins(models, session)),
                        Some(1)
                    );
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                    if matches!(path, ReleasePath::Cancel) {
                        let mut io = driver.io_context();
                        let io = io.process_io();
                        let job = io
                            .jobs()
                            .ids()[0];
                        crate::process::apply_job_request(io.jobs_mut(), crate::process::JobRequest::Close(job));
                        assert!(crate::command::test_support::run_shell::contains(command, key));
                    } else if matches!(path, ReleasePath::Shutdown) {
                        tokio::time::timeout(Duration::from_secs(3), driver.close_pending_owners())
                            .await
                            .unwrap()
                            .unwrap();
                    }
                    tokio::time::timeout(Duration::from_secs(3), async {
                        let mut reaped = false;
                        loop {
                            if !reaped {
                                match waitpid(None, Some(WaitPidFlag::WNOHANG)).unwrap() {
                                    WaitStatus::Exited(pid, code) => {
                                        crate::process::job_check_died(
                                            driver
                                                .io_context()
                                                .process_io()
                                                .jobs_mut(),
                                            pid.as_raw(),
                                            code << 8,
                                        );
                                        reaped = true;
                                    }
                                    WaitStatus::Signaled(pid, signal, _) => {
                                        crate::process::job_check_died(
                                            driver
                                                .io_context()
                                                .process_io()
                                                .jobs_mut(),
                                            pid.as_raw(),
                                            signal as i32,
                                        );
                                        reaped = true;
                                    }
                                    WaitStatus::StillAlive => {}
                                    other => panic!("unexpected child status: {other:?}"),
                                }
                            }
                            driver
                                .dispatch_signal_turn(|_, _| {})
                                .unwrap();
                            driver
                                .dispatch_io_turn()
                                .unwrap();
                            driver.dispatch_jobs();
                            if reaped && {
                                let mut io = driver.io_context();
                                io.process_io()
                                    .jobs()
                                    .is_empty()
                            } {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                    })
                    .await
                    .unwrap();
                }

                // Step 3: finalization returns pins in C order; only completion/failure continues the item.
                assert_eq!(
                    recorded_runs(&continued, b"continued"),
                    0,
                    "continuation must not execute inline with release"
                );
                assert!(!crate::command::test_support::run_shell::contains(command, key));
                assert_eq!(mux.with_registry(|models| model_registry::session_pins(models, session)), Some(0));
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(0));
                let mut cutoff = core.deferred_free_turn_cutoff(64);
                assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Session(session)));
                assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(client)));
                assert_eq!(core.pop_deferred_free(&mut cutoff), None);
                let completes = matches!(path, ReleasePath::Complete | ReleasePath::FailedLaunch);
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Global),
                    completes.then_some(item)
                );
                cmdq_next(command, None, &mut driver.io_context());
                assert_eq!(recorded_runs(&continued, b"continued"), usize::from(completes));
                if !completes {
                    clients
                        .queue()
                        .continue_item(item);
                    cmdq_next(command, None, &mut driver.io_context());
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
    mod copy_ctx {
        mod jobs {
            use crate::app::core::test_support::test_core;
            use crate::app::driver::{RoleDriver, run_role};
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::copy_ctx::queue_copy_job;
            use crate::mux::test_support::{model_registry, register_session};
            use crate::process::{job_kill_all, job_still_running};
            use bstr::BString;
            use soma_test_harness::ChildTest;
            use soma_test_harness::new_run_root;
            use std::sync::Arc;

            const CHILD_ENV: &str = "SOMA_COPY_JOB_CHILD";

            fn in_sandbox(test: &str, scenario: impl FnOnce()) {
                if std::env::var_os(CHILD_ENV).is_some() {
                    scenario();
                    return;
                }
                let root = new_run_root("copy-job");
                let root = std::fs::canonicalize(root).unwrap();
                let name = format!("app::driver_turns::tests::copy_ctx::jobs::{test}");
                let child = ChildTest::new(&name)
                    .sandboxed()
                    .writable(&root)
                    .current_dir(&root);
                let output = child
                    .env(CHILD_ENV, "1")
                    .output();
                assert!(
                    output
                        .status
                        .success(),
                    "copy-job scenario failed: {output:?}"
                );
            }

            fn exercise_start(with_session: bool, reject_start: bool) {
                run_role(|| async {
                    let owner = test_core();
                    let core = owner.shared_state();
                    let root = Arc::downgrade(&core);
                    let session = register_session(core.mux_borrow(), 0, b"copy", 1);
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let target = with_session.then_some(session);
                    queue_copy_job(
                        core.command_borrow(),
                        target,
                        BString::from(b"/bin/cat"),
                        b"copy\0\xff\n".to_vec(),
                    );
                    let pending_pins = if with_session { 2 } else { 1 };
                    assert_eq!(
                        core.mux_borrow()
                            .with_registry(|registry| model_registry::session_pins(registry, session)),
                        Some(pending_pins)
                    );
                    let mut io = driver.io_context();
                    assert!(
                        io.process_io()
                            .jobs()
                            .is_empty(),
                        "copy job started before its queue callback"
                    );
                    if reject_start {
                        job_kill_all(
                            driver
                                .io_context()
                                .process_io()
                                .jobs_mut(),
                        );
                    }
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    assert_eq!(
                        core.mux_borrow()
                            .with_registry(|registry| model_registry::session_pins(registry, session)),
                        Some(1)
                    );
                    {
                        let mut context = driver.io_context();
                        let io = context.process_io();
                        assert_eq!(
                            io.jobs()
                                .ids()
                                .len(),
                            usize::from(!reject_start)
                        );
                        assert_eq!(job_still_running(io.jobs()), 0, "copy job lost NOWAIT");
                    }
                    // No await has run the transport or reaped the child: release precedes job completion.
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    driver
                        .close_pending_owners()
                        .await
                        .unwrap();
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                    drop(driver);
                    drop(core);
                    assert!(
                        root.upgrade()
                            .is_none()
                    );
                })
                .unwrap();
            }

            #[test]
            fn successful_start_releases_the_pin_before_job_completion() {
                in_sandbox("successful_start_releases_the_pin_before_job_completion", || {
                    exercise_start(true, false)
                });
            }
            #[test]
            fn rejected_start_releases_the_pin_and_completes_the_callback() {
                in_sandbox("rejected_start_releases_the_pin_and_completes_the_callback", || {
                    exercise_start(true, true)
                });
            }
            #[test]
            fn sessionless_starts_never_pin_an_unrelated_session() {
                in_sandbox("sessionless_starts_never_pin_an_unrelated_session", || {
                    exercise_start(false, false);
                });
            }
            #[test]
            fn sessionless_rejected_starts_never_pin_an_unrelated_session() {
                in_sandbox("sessionless_rejected_starts_never_pin_an_unrelated_session", || {
                    exercise_start(false, true);
                });
            }
        }
    }
    mod pane_input_request {
        use crate::app::core::CoreState;
        use crate::kernel::model_key::{ClientKey, PaneKey};
        use crate::kernel::queue_item::QueueItemId;
        use crate::mux::test_support::{pane, pane_records_mut};
        use crate::mux::window::PaneFlags;

        /// An unrun global or client command item, without a command parser or peer.
        fn stdin_item(core: &CoreState, client: Option<ClientKey>) -> QueueItemId {
            core.client_borrow()
                .admission()
                .append(client, crate::command::test_support::empty_command(core.client_borrow()))
        }

        /// An indexed empty pane that is eligible for stdin admission.
        fn empty_pane(core: &CoreState) -> PaneKey {
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let mut pane = pane::empty();
                    pane.insert_flags(PaneFlags::EMPTY);
                    pane_records_mut::create_pane(registry, pane)
                })
        }

        mod stdin_admission {
            use super::{empty_pane, stdin_item};
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::pane_input_request as PaneInputRequest;

            /// Given no peer, when an admitted read fails, then completion is deferred and releases both file and request.
            #[test]
            fn a_deferred_read_error_releases_the_callback_and_client_pins() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let clients = core.client_borrow();
                    let (client, pins) = {
                        let client = crate::app::test_support::control::queued_client(core);
                        let item = stdin_item(core, Some(client));
                        let pane = empty_pane(core);
                        let pins = clients.with_clients(|clients| {
                            clients
                                .client_pins(client)
                                .unwrap()
                        });

                        // When
                        let result = PaneInputRequest::start(core.command_borrow(), pane, item);

                        // Then
                        assert!(result.unwrap(), "a read error must not change command admission");
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins + 2));
                        (client, pins)
                    };
                    let mut remaining = driver.file_done_turn_cutoff();
                    driver.dispatch_file_work(&mut remaining);
                    let mut io = driver.io_context();
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins));
                    assert_eq!(
                        clients
                            .files()
                            .with_registry(|registry| registry
                                .client_file_keys_all()
                                .count()),
                        0
                    );
                    cmdq_next(core.command_borrow(), Some(client), &mut io);
                })
                .unwrap();
            }
        }
    }
    mod source_file {
        mod source_file_state {
            mod parse_options {
                use crate::app::test_support::clients as test_support;
                use crate::app::test_support::connect_client;
                use crate::command::queue::cmdq_next;
                use crate::command::test_support::finish_loading;
                use crate::kernel::client_flags::ClientFlags;
                use crate::kernel::error::Message;
                use crate::language::CmdParseFlags;
                use crate::queue::cmdq_get_command;
                use crate::server::set_client_session;
                use bstr::BString;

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
                        crate::command::test_support::initialize_options(owner.mux_borrow());
                        let root = owner.shared_state();
                        let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                        let directory = soma_test_harness::repo_root()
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
                            crate::server::session_links::attach(core.server_borrow(), session, window, 0)
                                .unwrap();
                        mux.with_registry_mut(|registry| {
                            registry
                                .session_mut(session)
                                .unwrap()
                                .set_current_key(Some(link))
                        });
                        let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                        let client = connect_client(core, &mut driver, socket.into());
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
                            finish_loading(core.command_borrow(), &mut io);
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
                            let list = crate::command::test_support::parser::parse(
                                command,
                                source.as_bytes(),
                                Some(&mut input),
                            )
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
                            let expected =
                                format!("{}:2: set-environment -g SOURCE_PIN command", path.display());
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
            }

            mod completion {
                use crate::command::queue::cmdq_next;
                use crate::command::test_support::finish_loading;
                use crate::kernel::error::Message;
                use crate::queue::cmdq_get_command;
                use std::os::unix::ffi::OsStrExt;

                /// Given a directory source, when its read fails, then the raw path follows its OS reason once.
                #[test]
                fn read_failure_reports_raw_path() {
                    crate::app::driver::run_role(|| async {
                        // Given
                        let owner = crate::app::core::test_support::test_core();
                        let root = owner.shared_state();
                        let core = root.as_ref();
                        let command = core.command_borrow();
                        crate::command::test_support::initialize_options(owner.mux_borrow());
                        let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                        let directory = soma_test_harness::repo_root()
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
                            finish_loading(core.command_borrow(), &mut io);
                            let list = crate::command::test_support::parser::parse(command, &source, None)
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
            }
        }
    }
    mod save {
        mod errors {
            use crate::command::queue::cmdq_next;
            use crate::command::test_support::finish_loading;
            use crate::kernel::error::Message;
            use crate::queue::cmdq_get_command;

            /// Given a missing output directory, when save completion fails, then its error and queue continuation survive.
            #[test]
            fn failed_saves_report_and_continue() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    crate::command::test_support::initialize_options(owner.mux_borrow());
                    let root = owner.shared_state();
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                    let core = root.as_ref();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let server = core.server_borrow();
                    server
                        .buffer_use_case()
                        .set(b"payload".to_vec(), Some(b"saved"))
                        .unwrap();
                    let list = crate::command::test_support::parser::parse(
                        core.command_borrow(),
                        b"save-buffer -b saved /nonexistent-soma-save-errors/output; set-buffer -b continued done",
                        None,
                    )
                    .unwrap_or_else(|error| panic!("{:?}", error.message()));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    // When
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    let mut remaining = 16;
                    driver.dispatch_file_work(&mut remaining);
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    // Then
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert!(
                        messages
                            .iter()
                            .any(|message| message
                                .text
                                .as_slice()
                                == b"message: No such file or directory: /nonexistent-soma-save-errors/output")
                    );
                    let buffers = core
                        .format_borrow()
                        .buffers();
                    assert_eq!(
                        buffers
                            .get(b"saved")
                            .unwrap()
                            .data(),
                        b"payload"
                    );
                    assert_eq!(
                        buffers
                            .get(b"continued")
                            .unwrap()
                            .data(),
                        b"done"
                    );
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }
    }
}
