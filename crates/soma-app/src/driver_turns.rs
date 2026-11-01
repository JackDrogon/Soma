//! Command use-case tests that only complete through the role driver's turns (file, deferred free, endpoint,
//! format start, job, client deadline, pending owner close).

#[cfg(test)]
mod tests {
    mod pane_lifecycle {
        mod teardown_order {
            use std::rc::Weak;

            use soma_kernel::model_key::PaneKey;
            use soma_language::cmd_list::CmdList;

            use crate::core::CoreState;

            /// Tracks the lifetime of the command block owned by a real pane prompt.
            fn pane_prompt_witness(core: &CoreState, key: PaneKey) -> Weak<CmdList> {
                use std::rc::Rc;

                use soma_config::options::option_owner::OptionOwner;
                use soma_queue::prepared_command::PreparedCommand;
                use soma_ui::pane::prompt::{PanePromptSpec, PanePrompts};
                use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
                use soma_ui::prompt::prompt_kind::PromptKind;

                let clients = core.client_borrow();
                let commands = Rc::new(CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                ));
                let witness = Rc::downgrade(&commands);
                let mut state = Box::<PreparedCommand>::default();
                state.set_commands(Some(commands));
                let continuation = PromptContinuation::CommandPrompt(CommandPromptState::new(
                    state,
                    Default::default(),
                    PromptKind::PROMPT_TYPE_INVALID,
                    Some(key),
                    Vec::new(),
                    0,
                    Vec::new(),
                ));
                let ui = core.ui_borrow();
                assert!(
                    PanePrompts::new(ui, ui.prompt())
                        .install(
                            key,
                            None,
                            OptionOwner::GlobalSession,
                            PanePromptSpec::default(),
                            continuation,
                            None,
                        )
                        .is_none()
                );
                witness
            }

            /// Explicit destruction detaches identity before UI cleanup and reclaims only after parser cleanup.
            #[test]
            fn explicit_destroy_detaches_before_prompt_and_modes_then_cleans_parser_before_reclaim() {
                use std::io::Read;
                use std::os::unix::net::UnixStream;
                use std::time::Duration;

                use soma_command::queue::queues::cmdq_next;
                use soma_deadline::deadline_kind::DeadlineKind;
                use soma_deadline::deadline_owner::DeadlineOwner;
                use soma_emulator::input::parser::input_parser::InputOwner;
                use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
                use soma_emulator::screen::screen::Screen;
                use soma_handlers::pane_lifecycle as command_pane_lifecycle;
                use soma_kernel::geometry::Size;
                use soma_mux::window::flags::PaneFlags;
                use soma_process::pane::pane_resizes::PaneResize;
                use soma_queue::queue_item_batch::cmdq_get_command;
                use soma_queue::queue_owner::QueueOwner;
                use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
                use soma_server::{pane_mode, window_lifecycle};
                use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
                use soma_ui::mode::descriptor::ModeInitArgs;
                use tokio::time;

                use crate::core::test_support::test_core;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures::{self, clients as client_fixtures, parser};
                run_role(|| async {
                    // Given
                    let owner = test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let ui = core.ui_borrow();
                    let clients = core.client_borrow();
                    let key = test_fixtures::pane(&core, Size::default());
                    let (pty, pty_peer) = UnixStream::pair().unwrap();
                    let (pipe, pipe_peer) = UnixStream::pair().unwrap();
                    let mut peers = [pty_peer, pipe_peer];
                    for peer in &peers {
                        peer.set_nonblocking(true)
                            .unwrap();
                    }
                    mux.with_pane_process_mut(key, |record| {
                        record
                            .io_mut()
                            .install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                        record
                            .io_mut()
                            .start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                        record
                            .io_mut()
                            .queue_resize(PaneResize::new(1, 1, 0, 0));
                    });
                    let parser_handle = core
                        .server_borrow()
                        .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(key)));
                    let input = parser_handle.owner();
                    assert!(
                        mux.screens()
                            .borrow_mut()
                            .get_mut(key)
                            .unwrap()
                            .install_input_parser(parser_handle)
                            .is_none()
                    );
                    assert!(pane_mode::enter(
                        core.server_borrow(),
                        key,
                        None,
                        &WINDOW_CLOCK_MODE,
                        |context, _| {
                            context.install_state(
                                ClockMode::new(
                                    Some(Box::new(Screen::default())),
                                    0,
                                    mux.deadlines()
                                        .new_deadline_order(),
                                    context
                                        .id()
                                        .deadline_owner(),
                                ),
                                false,
                            );
                            true
                        },
                        ModeInitArgs {
                            item: None,
                            target: None,
                            arguments: None
                        },
                        false
                    ));
                    mux.deadlines()
                        .arm(
                            DeadlineOwner::Pane(key),
                            DeadlineKind::PaneResize,
                            mux.deadlines()
                                .new_deadline_order(),
                            time::Instant::now() + Duration::from_secs(60),
                        );
                    let mut driver = RoleDriver::start(owner).unwrap();
                    test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
                    let client = client_fixtures::register_test_client(&core, b"pane-wait");
                    let command = parser::parse(core.command_borrow(), b"wait-for teardown", None).unwrap();
                    let wait = clients
                        .admission()
                        .append(Some(client), cmdq_get_command(command, None));
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Client(client)),
                        None
                    );
                    mux.with_pane_process_mut(key, |record| {
                        record
                            .process_mut()
                            .set_wait_item(Some(wait))
                    })
                    .unwrap();
                    let prompt = pane_prompt_witness(&core, key);

                    // When
                    let window = mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .unwrap()
                            .window_key()
                            .unwrap()
                    });
                    window_lifecycle::destroy_panes(core.server_borrow(), window);

                    // Then: snapshots here do not imply a total order between these non-callback steps.
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Client(client)),
                        Some(wait)
                    );
                    assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(false));
                    assert!(
                        ui.with_pane_ui(key, |ui| ui
                            .mode_ids()
                            .is_empty())
                            .unwrap()
                    );
                    assert!(
                        prompt
                            .upgrade()
                            .is_none()
                    );
                    assert_eq!(
                        ui.emulator()
                            .with_input_parser(input, |_| ()),
                        None
                    );
                    assert!(
                        !mux.deadlines()
                            .is_armed(DeadlineOwner::Pane(key), DeadlineKind::PaneResize)
                    );
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let mut screens = mux
                            .screens()
                            .borrow_mut();
                        let screen = screens
                            .get_mut(key)
                            .unwrap();
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!(registry.pane_key_by_id(pane.id()), None);
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::DESTROYED)
                        );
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
                    });
                    assert!(!driver.has_deferred_frees());
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                    for peer in &mut peers {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap(),
                            0
                        );
                    }
                    assert!(driver.has_deferred_frees());
                    driver.dispatch_deferred_frees();
                    assert!(mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_none()
                    }));
                    // The continued waiter stays queued until the queue runs; drop requires an empty queue.
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
            /// Runs the real server lifecycle, observing descriptor closure at each notification boundary.
            fn server_destroy_trace(status_ready: bool, remain: bool) -> Vec<&'static str> {
                use std::io::Read;
                use std::os::unix::net::UnixStream;

                use rustix::io as rustix_io;
                use soma_config::options::option_owner::OptionOwner;
                use soma_events::event_registry::SinkKind;
                use soma_events::events::Events;
                use soma_events::payload::notification::Notification;
                use soma_handlers::{pane_lifecycle as command_pane_lifecycle, table};
                use soma_mux::window::flags::PaneFlags;
                use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
                use soma_server::event_dispatch::{self, SinkExecutor};
                use soma_server::server_actions::ServerActions;
                use soma_server::server_borrow::ServerBorrow;

                use crate::core::test_support::tables_core;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures;

                fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                    let key = notification
                        .data()
                        .pane_key(b"pane")
                        .unwrap();
                    server
                        .mux()
                        .with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            let io = processes
                                .get(key)
                                .unwrap()
                                .io();
                            assert!(
                                io.endpoint()
                                    .is_none()
                                    && io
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
                            let window = registry
                                .window(
                                    pane.window_key()
                                        .unwrap(),
                                )
                                .unwrap();
                            let witness = window
                                .pane_keys()
                                .find(|pane| *pane != key)
                                .unwrap();
                            let io = processes
                                .get(witness)
                                .unwrap()
                                .io();
                            assert_eq!(
                                rustix_io::read(
                                    io.descriptor()
                                        .unwrap(),
                                    &mut [0]
                                )
                                .unwrap(),
                                0
                            );
                            assert_eq!(
                                rustix_io::read(
                                    io.pipe_descriptor()
                                        .unwrap(),
                                    &mut [0]
                                )
                                .unwrap(),
                                0
                            );
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .process()
                                    .dead_time()
                                    .is_some(),
                                notification.name() == b"pane-died"
                            );
                        });
                    assert_eq!(
                        server
                            .ui()
                            .with_pane_ui(key, |ui| ui.has_prompt()),
                        Some(true)
                    );
                    server
                        .mux()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@notice", notification.name(), false);
                }
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    observe,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                run_role(|| async {
                    let owner = tables_core(&table::EXECUTOR, &SINKS);
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let (_, key, witness) = test_fixtures::split_window(&core, 81, 24);
                    let (pty, pty_peer) = UnixStream::pair().unwrap();
                    let (pipe, pipe_peer) = UnixStream::pair().unwrap();
                    let mut peers = [pty_peer, pipe_peer];
                    for peer in &peers {
                        peer.set_nonblocking(true)
                            .unwrap();
                    }
                    mux.with_pane_process_mut(witness, |record| {
                        record
                            .io_mut()
                            .install_endpoint(NativeEndpoint::create(
                                peers[0]
                                    .try_clone()
                                    .unwrap()
                                    .into(),
                                false,
                                false,
                            ));
                        record
                            .io_mut()
                            .start_pipe(NativeEndpoint::create(
                                peers[1]
                                    .try_clone()
                                    .unwrap()
                                    .into(),
                                false,
                                false,
                            ));
                    });
                    mux.with_pane_process_mut(key, |record| {
                        record
                            .io_mut()
                            .install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                        record
                            .io_mut()
                            .start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                    });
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
                    let mut log = Vec::new();
                    mux.globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@notice", b"", false);
                    let mut sinks = Vec::new();
                    for name in [b"pane-died".as_slice(), b"pane-exited".as_slice()] {
                        sinks.push(
                            Events::new(
                                core.events_borrow()
                                    .dispatch(),
                            )
                            .add_sink(name, SinkKind::HookEvent),
                        );
                    }
                    let prompt = pane_prompt_witness(&core, key);
                    let mut driver = RoleDriver::start(owner).unwrap();
                    ServerActions::new(core.server_borrow()).destroy_pane(key, true);
                    assert!(
                        core.options(OptionOwner::Global)
                            .string(b"@notice")
                            .is_empty()
                    );
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                    for peer in &mut peers {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap(),
                            0
                        );
                    }
                    if status_ready {
                        assert_eq!(
                            core.options(OptionOwner::Global)
                                .string(b"@notice"),
                            if remain {
                                b"pane-died".as_slice()
                            } else {
                                b"pane-exited".as_slice()
                            }
                        );
                        log.extend([
                            "PTY closed at notification",
                            "pipe closed at notification",
                            if remain { "PaneDied" } else { "PaneExited" },
                        ]);
                    } else {
                        assert!(
                            core.options(OptionOwner::Global)
                                .string(b"@notice")
                                .is_empty()
                        );
                    }
                    mux.with_registry(|registry| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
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
                    if status_ready && !remain {
                        assert!(
                            prompt
                                .upgrade()
                                .is_none()
                        );
                        log.push("prompt captures released");
                        assert!(driver.has_deferred_frees());
                        log.push("DeferredFree queued");
                        driver.dispatch_deferred_frees();
                        assert!(mux.with_registry(|registry| {
                            registry
                                .pane(key)
                                .is_none()
                        }));
                        log.push("pane reclaimed");
                    } else {
                        let ui = core.ui_borrow();
                        assert_eq!(ui.with_pane_ui(key, |ui| ui.has_prompt()), Some(true));
                        mux.with_registry_and_pane_process(|registry, processes| {
                            assert!(
                                registry
                                    .pane(key)
                                    .is_some()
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
                        });
                        assert!(
                            prompt
                                .upgrade()
                                .is_some()
                        );
                        assert!(!driver.has_deferred_frees());
                        log.push("pane retained");
                        // Explicit fixture cleanup follows the policy boundary, with no leaked prompt owner.
                        let removed = ui.with_pane_ui_mut(key, |ui| ui.take_prompt());
                        if let Some(Some((prompt, _))) = removed {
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
                        assert!(
                            prompt
                                .upgrade()
                                .is_none()
                        );
                        log.push("retained prompt cleanup");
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
                    log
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
                        "prompt captures released",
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
                use std::io::Read;
                use std::os::unix::net::UnixStream;
                use std::time::Duration;

                use soma_events::event_registry::SinkKind;
                use soma_events::events::Events;
                use soma_events::payload::notification::Notification;
                use soma_handlers::{pane_lifecycle as command_pane_lifecycle, table};
                use soma_mux::window::flags::PaneFlags;
                use soma_mux::window::panes::Panes;
                use soma_runtime::io_terminal::StreamTerminalCause;
                use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
                use soma_server::event_dispatch;
                use soma_server::event_dispatch::SinkExecutor;
                use soma_server::pane_endpoint::window_pane_endpoint_event;
                use soma_server::server_actions::ServerActions;
                use soma_server::server_borrow::ServerBorrow;
                use tokio::time;

                use crate::core::test_support::tables_core;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures;

                fn record(server: ServerBorrow<'_>, label: &[u8]) {
                    let globals = server
                        .mux()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@trace", label, true);
                }

                fn trace(server: ServerBorrow<'_>) -> Vec<u8> {
                    let globals = server
                        .mux()
                        .globals();
                    let options = globals
                        .global_options()
                        .borrow();
                    options
                        .get_only(b"@trace")
                        .unwrap()
                        .required_string(b"@trace")
                        .to_vec()
                }

                fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                    let key = notification
                        .data()
                        .pane_key(b"pane")
                        .unwrap();
                    server
                        .mux()
                        .with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            let record = processes
                                .get(key)
                                .unwrap();
                            assert_eq!(
                                record
                                    .process()
                                    .exit_status(),
                                9 << 8
                            );
                            assert!(
                                record
                                    .io()
                                    .endpoint()
                                    .is_none()
                                    && record
                                        .io()
                                        .pipe_endpoint()
                                        .is_none()
                            );
                            assert!(
                                pane.flags()
                                    .contains(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                            );
                        });
                    record(server, b"PaneDied after status|");
                }
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    observe,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                run_role(|| async {
                    // Given
                    let owner = tables_core(&table::EXECUTOR, &SINKS);
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let (_, key, _) = test_fixtures::split_window(&core, 81, 24);
                    let (pty, pty_peer) = UnixStream::pair().unwrap();
                    let (pipe, mut pipe_peer) = UnixStream::pair().unwrap();
                    pipe_peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                    mux.with_pane_process_mut(key, |record| {
                        record.io_mut().install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                        record.io_mut().start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                    });
                    let sink = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        b"pane-died",
                        SinkKind::HookEvent,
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
                        time::timeout(Duration::from_millis(250), driver.wait_for_progress())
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
                    });
                    // Pending teardown prevents the unopened pipe from acquiring a new registration.
                    let mut io = driver.io_context();
                    let (resources, ready) = io.io().resources_and_endpoint_ready();
                    Panes::new(mux).open_lifecycle_endpoints(key, resources, ready);
                    assert!(mux.with_pane_process(key, |record| record.io().pipe_endpoint().unwrap().source().is_none()).unwrap());
                    record(core.server_borrow(), b"EOF sets EXITED without status|");
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                    assert_eq!(
                        pipe_peer
                            .read(&mut [0])
                            .unwrap(),
                        0
                    );
                    assert_eq!(trace(core.server_borrow()), b"EOF sets EXITED without status|");
                    record(core.server_borrow(), b"close without notification|");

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
                    record(core.server_borrow(), b"later raw status recorded|");
                    ServerActions::new(core.server_borrow())
                        .destroy_pane(key, true);
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                    assert_eq!(
                        trace(core.server_borrow()),
                        b"EOF sets EXITED without status|close without notification|later raw status recorded|PaneDied after status|"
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
                use std::cell::RefCell;
                use std::io::Read;
                use std::os::unix::net::UnixStream;
                use std::rc::Rc;

                use soma_handlers::pane_lifecycle as command_pane_lifecycle;
                use soma_kernel::geometry::Size;
                use soma_mux::window::pane_close_set::PaneCloseAction;
                use soma_mux::window::panes::Panes;
                use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
                use soma_server::window_lifecycle;

                use crate::core::test_support::test_core;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures;
                type Trace = Rc<RefCell<Vec<&'static str>>>;
                run_role(|| async {
                    // Given
                    let owner = test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let key = test_fixtures::pane(&core, Size::default());
                    let (pty, pty_peer) = UnixStream::pair().unwrap();
                    let (pipe, pipe_peer) = UnixStream::pair().unwrap();
                    let mut peers = [pty_peer, pipe_peer];
                    for peer in &peers {
                        peer.set_nonblocking(true)
                            .unwrap();
                    }
                    mux.with_pane_process_mut(key, |record| {
                        record
                            .io_mut()
                            .install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                        record
                            .io_mut()
                            .start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                    });
                    let log: Trace = Rc::new(RefCell::new(Vec::new()));
                    assert!(mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    }));
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let window = mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .unwrap()
                            .window_key()
                            .unwrap()
                    });
                    window_lifecycle::destroy_panes(core.server_borrow(), window);
                    Panes::enqueue_pane_lifecycle(mux, key, PaneCloseAction::PipeClose);
                    Panes::enqueue_pane_lifecycle(
                        mux,
                        key,
                        PaneCloseAction::ServerDestroy {
                            notify: true,
                        },
                    );

                    // When
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());

                    // Then
                    mux.with_registry_and_pane_process(|registry, processes| {
                        assert!(
                            registry
                                .pane(key)
                                .is_some()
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
                    });
                    for peer in &mut peers {
                        assert_eq!(
                            peer.read(&mut [0])
                                .unwrap(),
                            0
                        );
                    }
                    log.borrow_mut()
                        .push("endpoints closed at completion");
                    assert!(mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    }));
                    assert!(driver.has_deferred_frees());
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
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

            use soma_config::options::option_owner::OptionOwner;
            use soma_config::options::schema::OptionScope;
            use soma_deadline::deadline_kind::DeadlineKind;
            use soma_deadline::deadline_owner::DeadlineOwner;
            use soma_events::hooks::hook_monitor::HookMonitor;
            use soma_events::hooks::hooks::{HookMonitorSpec, Hooks};
            use soma_events::monitor::monitor_ref::MonitorRef;
            use soma_events::monitor::subscription::{MonitorNotifyFlags, MonitorTargetKind};
            use soma_handlers::pane_lifecycle as command_pane_lifecycle;
            use soma_mux::session::sessions::Sessions;
            use soma_server::{pane_selection, session_links, window_lifecycle};

            use crate::core::test_support::test_core;
            use crate::test_fixtures::clients;
            use crate::{driver, test_fixtures};

            const HOOK_NAME: &str = "@monitor-test";

            /// Runs production model teardown through its normal lifecycle and deferred-free boundaries.
            fn assert_model_owner_cleanup(scope: OptionScope) {
                driver::run_role(|| async {
                    let owner = test_core();
                    let core = Arc::downgrade(&owner.shared_state())
                        .upgrade()
                        .unwrap();
                    let mut driver = driver::RoleDriver::start(owner).unwrap();
                    let mux = core.mux_borrow();
                    let events = core.events_borrow();
                    let server = core.server_borrow();
                    let session = clients::session(&core, b"owner");
                    let link = test_fixtures::link_window(&core, session, 0, b"owner");
                    let target = mux.with_registry(|models| {
                        models
                            .targets()
                            .winlink_target(link)
                    });
                    let retained = clients::session(&core, b"retained");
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
                    // Only the monitor retains this session after its creation pin is released.
                    Sessions::new(mux).unpin(retained, b"fixture creation pin");
                    assert!(mux.with_registry(|models| {
                        models
                            .session(retained)
                            .is_some()
                    }));
                    assert!(
                        mux.deadlines()
                            .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
                    );

                    match scope {
                        OptionScope::SESSION => {
                            session_links::destroy(server, session, false, "monitor owner test")
                        }
                        OptionScope::WINDOW => window_lifecycle::remove_link(server, link, None),
                        OptionScope::PANE => pane_selection::remove_pane(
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
                    command_pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                    driver.dispatch_deferred_frees();
                    // Freeing the monitored owner enqueues the retained session for the next turn.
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
                        assert!(
                            models
                                .session(retained)
                                .is_none(),
                            "monitor retained its target session"
                        );
                    });
                    assert!(
                        events
                            .hook_monitors()
                            .keys()
                            .is_empty()
                    );
                    MonitorRef::new(core.monitor_borrow(), key).subscribe(
                        b"after-removal",
                        MonitorTargetKind::MONITOR_SESSION,
                        -1,
                        b"value",
                        MonitorNotifyFlags::empty(),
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
            use soma_command::queue::queues::cmdq_next;
            use soma_format::format_tree::{FormatFlags, FormatTree};
            use soma_format::jobs::cache_identity::FormatTag;
            use soma_queue::queue_item_batch::cmdq_get_command;

            use crate::test_fixtures::{clients, finish_loading, parser};

            /// Given an exhausted descriptor limit, when pipe-pane and a format job start, then their errors stay exact.
            #[test]
            fn descriptor_exhaustion_preserves_user_visible_errors() {
                use std::env;
                use std::os::unix::net::UnixStream;

                use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
                use soma_config::options;
                use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
                use soma_test_harness::child_test;

                use crate::core::test_support;
                use crate::{driver, test_fixtures};

                const CHILD_ENV: &str = "SOMA_PIPE_PANE_ERROR_CHILD";
                if env::var_os(CHILD_ENV).is_none() {
                    child_test::run_isolated_child(
                        CHILD_ENV,
                        "driver_turns::tests::owned_pipe_pane_request::error_text::descriptor_exhaustion_preserves_user_visible_errors",
                    );
                    return;
                }

                driver::run_role(|| async {
                    // Given
                    let owner = test_support::test_core();
                    let core = owner.shared_state();
                    let mut driver = driver::RoleDriver::start(owner).expect("test driver");
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let globals = core
                        .mux_borrow()
                        .globals();
                    for name in [b"message-limit".as_slice(), b"default-terminal"] {
                        globals
                            .global_options()
                            .borrow_mut()
                            .set_default(options::option_def::OptionDef::find(name).expect("test option"), None);
                    }
                    let session = clients::session(&core, b"pipe-error");
                    let link = test_fixtures::link_window(&core, session, 0, b"pipe-error");
                    let (endpoint, _peer) = UnixStream::pair().unwrap();
                    let pane_id = core
                        .mux_borrow()
                        .with_registry_and_pane_process_mut(|registry, processes| {
                            let pane = registry
                                .targets()
                                .winlink_target(link)
                                .pane
                                .unwrap();
                            processes
                                .get_mut(pane)
                                .unwrap()
                                .io_mut()
                                .install_endpoint(NativeEndpoint::create(endpoint.into(), true, true));
                            registry
                                .pane(pane)
                                .unwrap()
                                .id()
                                .get()
                        });
                    let command = format!("pipe-pane -t %{pane_id} 'printf job'");
                    let commands = parser::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(commands, None));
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
                    let completed = cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    driver.dispatch_format_starts(&mut 16);
                    setrlimit(Resource::Nofile, limit).expect("restore descriptors");
                    // Then
                    assert_eq!(completed, 1);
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
            use std::os::unix::net;

            use soma_kernel::geometry::Size;
            use soma_kernel::model_key::PaneKey;
            use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
            use soma_server::pane_create;

            use crate::test_fixtures::receive_input;
            use crate::{core, driver, test_fixtures};

            /// Given an open pipe and a pending PTY, when dispatch services binary pipe input, then only its pane queues it.
            #[test]
            fn dispatch_routes_pipe_output_to_its_pane() {
                use std::io::Write;
                use std::time::Duration;

                use tokio::time;

                use crate::core::test_support;
                use crate::driver;

                // Given
                driver::run_role(|| async {
                    let core = test_support::test_core();
                    let root = core.shared_state();
                    let mut driver = driver::RoleDriver::start(core).expect("test driver");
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
                            time::timeout(Duration::from_millis(250), driver.wait_for_progress()).await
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
                core: &core::CoreState,
                driver: &mut driver::RoleDriver,
                input: &[u8],
            ) -> (PaneKey, [net::UnixStream; 2]) {
                use std::os::unix::net::UnixStream;

                let window = test_fixtures::window(
                    core,
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let key = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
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
            /// C window_pane_input_callback resumes EOF/error completion once, including a cancelled read (window.c:2575-2588).
            #[test]
            fn stdin_eof_error_and_cancel_resume_a_waiting_queue_once() {
                use std::io;
                use std::os::unix::net::UnixStream;

                use rustix::io as rustix_io;
                use soma_client::file::client_files::ClientFiles;
                use soma_command::queue::queues::cmdq_next;
                use soma_config::options::option_owner::OptionOwner;
                use soma_mux::window::flags::PaneFlags;
                use soma_queue::queue_item_batch::cmdq_get_command;

                use crate::core::test_support;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures as app_test_support;
                use crate::test_fixtures::{clients, parser};

                run_role(|| async {
                    let owner = test_support::test_core();
                    let core = owner.shared_state();
                    app_test_support::initialize_options(core.mux_borrow());
                    let mut driver = RoleDriver::start(owner).unwrap();
                    app_test_support::finish_loading(core.command_borrow(), &mut driver.io_context());
                    let session = clients::session(&core, b"stdin-completion");
                    let link = app_test_support::link_window(&core, session, 0, b"stdin-completion");
                    let pane = core
                        .mux_borrow()
                        .with_registry(|registry| {
                            registry
                                .targets()
                                .winlink_target(link)
                                .pane
                                .unwrap()
                        });
                    let pane_id = core
                        .mux_borrow()
                        .with_registry(|registry| {
                            registry
                                .pane(pane)
                                .unwrap()
                                .id()
                                .get()
                        });
                    let clients = core.client_borrow();
                    for outcome in ["eof", "error", "cancel"] {
                        core.mux_borrow()
                            .with_registry_mut(|registry| {
                                registry
                                    .pane_mut(pane)
                                    .unwrap()
                                    .insert_flags(PaneFlags::EMPTY)
                            });
                        let (socket, _peer) = UnixStream::pair().unwrap();
                        let client = app_test_support::connect_client(&core, &mut driver, socket.into());
                        core.mux_borrow()
                            .globals()
                            .global_options()
                            .borrow_mut()
                            .set_string(b"@stdin-tail", b"0", false);
                        let input = format!("display-message -I -t %{pane_id}");
                        let commands = parser::parse(core.command_borrow(), input.as_bytes(), None).unwrap();
                        clients
                            .admission()
                            .append(Some(client), cmdq_get_command(commands, None));
                        let tail =
                            parser::parse(core.command_borrow(), b"set-option -s @stdin-tail 1", None).unwrap();
                        clients
                            .admission()
                            .append(Some(client), cmdq_get_command(tail, None));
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
                            Err(io::Error::from(rustix_io::Errno::IO))
                        } else {
                            Ok(())
                        };
                        assert!(files.fire_done(file, result));
                        assert!(!files.fire_done(file, Ok(())), "duplicate terminal delivery must be rejected");
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        assert_eq!(
                            core.options(OptionOwner::Global)
                                .string(b"@stdin-tail"),
                            b"0"
                        );

                        let mut remaining = driver.file_done_turn_cutoff();
                        driver.dispatch_file_work(&mut remaining);

                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                        assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                        assert_eq!(
                            core.options(OptionOwner::Global)
                                .string(b"@stdin-tail"),
                            b"1",
                            "{outcome}"
                        );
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
            /// Click expiry dispatches before clearing even reentrant click state.
            #[test]
            fn click_deadline_dispatches_before_clearing_pending_click_flags() {
                use bstr::BString;
                use soma_client::client_view::ClientView;
                use soma_command::command_borrow::CommandBorrow;
                use soma_command::queue::executor::Executor;
                use soma_command::queue::queues::cmdq_next;
                use soma_config::options::option_owner::OptionOwner;
                use soma_deadline::deadline_kind::DeadlineKind;
                use soma_deadline::deadline_owner::DeadlineOwner;
                use soma_interaction::continuations;
                use soma_kernel::client_flags::ClientFlags;
                use soma_kernel::geometry::Size;
                use soma_kernel::model_key::{ClientKey, PaneKey, WindowKey};
                use soma_queue::prepared_command::PreparedCommand;
                use soma_server::{
                    event_dispatch, layout_fix, pane_create, pane_selection, session_links, terminal_viewport,
                    window_lifecycle,
                };
                use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
                use soma_ui::prompt::prompt::PromptResult;
                use soma_ui::prompt::prompt_flags::PromptFlags;
                use soma_ui::prompt::prompt_input::PromptFire;
                use soma_ui::prompt::prompt_kind::PromptKind;
                use soma_ui::status::prompt_spec::StatusPromptSpec;
                use soma_ui::status::view::StatusView;
                use tokio::time::Instant;

                use crate::core::CoreState;
                use crate::core::test_support::tables_core;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures::{self, clients};

                /// Re-arms click state at the input boundary so the deadline must clear it after delivery.
                fn observe_input(
                    command: CommandBorrow<'_>,
                    _client: Option<ClientKey>,
                    _fire: &mut PromptFire,
                ) -> PromptResult {
                    let client = command
                        .clients()
                        .with_clients(|clients| clients.client_keys()[0]);
                    ClientView::new(command.clients(), client).update(|client| {
                        assert!(
                            client
                                .flags()
                                .contains(ClientFlags::TRIPLE_CLICK)
                        );
                        client.set_click_pending(ClientFlags::DOUBLE_CLICK);
                    });
                    let globals = command
                        .mux()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@delivered", b"delivered", false);
                    PromptResult::PROMPT_CLOSE
                }

                static EXECUTOR: Executor = Executor::new(
                    |id, _, _| panic!("the click deadline test queues no command: {id:?}"),
                    continuations::dispatch,
                    |_, _, _| panic!("the click deadline test starts no file transfer"),
                    observe_input,
                );

                /// Creates an attached input target with real geometry and the non-command option defaults.
                fn attached_target(core: &CoreState) -> (WindowKey, PaneKey, ClientKey) {
                    let mux = core.mux_borrow();
                    test_fixtures::initialize_options(mux);
                    let window = window_lifecycle::create_window(core.server_borrow(), 20, 5, 0, 0);
                    let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                    layout_fix::init(core.server_borrow(), window, pane);
                    pane_selection::set_active_pane(core.server_borrow(), window, pane, false);
                    let session = clients::session(core, b"dispatch");
                    let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    mux.with_registry_mut(|models| {
                        models
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link))
                    });
                    let client = clients::register_test_client_with_flags_and_session(
                        core,
                        b"dispatch",
                        ClientFlags::TERMINAL,
                        Some(session),
                    );
                    let term = test_fixtures::create_term(
                        core,
                        client,
                        b"test",
                        &[
                            BString::from(b"clear=clear"),
                            BString::from(b"Sync=S%p1%d;"),
                            BString::from(b"cup=C%i%p1%d;%p2%d;"),
                        ],
                    )
                    .unwrap();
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
                        client
                            .tty_mut()
                            .install_term(term);
                    });
                    terminal_viewport::update_client(core.server_borrow(), client);
                    ClientView::new(core.client_borrow(), client).set_key_table(None);
                    (window, pane, client)
                }

                run_role(|| async {
                    // Step 1: install a real key prompt on an attached client with a local observer table.
                    let owner = tables_core(&EXECUTOR, &event_dispatch::SINKS);
                    let core = owner.shared_state();
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let (_, _, client) = attached_target(&core);
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@delivered", b"", false);
                    let continuation = PromptContinuation::CommandPrompt(CommandPromptState::new(
                        Box::<PreparedCommand>::default(),
                        PromptFlags::KEY | PromptFlags::NO_FORMAT,
                        PromptKind::PROMPT_TYPE_INVALID,
                        None,
                        Vec::new(),
                        0,
                        Vec::new(),
                    ));
                    let (_, fire) = StatusView::new(core.ui_borrow()).set_prompt(
                        client,
                        StatusPromptSpec {
                            target: None,
                            message: None,
                            input: None,
                            flags: PromptFlags::KEY | PromptFlags::NO_FORMAT,
                            kind: PromptKind::PROMPT_TYPE_INVALID,
                        },
                        continuation,
                        None,
                    );
                    assert!(fire.is_none());
                    ClientView::new(core.client_borrow(), client).update(|client| {
                        client.set_click_pending(ClientFlags::TRIPLE_CLICK);
                    });
                    let deadlines = core
                        .mux_borrow()
                        .deadlines();
                    deadlines.arm(
                        DeadlineOwner::Client(client),
                        DeadlineKind::ClientClick,
                        deadlines.new_deadline_order(),
                        Instant::now(),
                    );

                    // Step 2: expire the click and observe the state after synchronous prompt delivery.
                    driver.dispatch_client_deadlines();

                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .string(b"@delivered"),
                        b"delivered"
                    );
                    ClientView::new(core.client_borrow(), client).read(|client| {
                        assert!(
                            !client
                                .flags()
                                .intersects(ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK)
                        );
                    });
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }
    }
    mod format_jobs {
        mod lifecycle_witness {
            /// C format.c:515 and job.c:269 retire lost-client jobs before client unref (server-client.c:438).
            #[test]
            fn lost_client_close_release_runs_with_real_job_in_a_sandbox() {
                use soma_test_harness::child_test::run_isolated_child;
                run_isolated_child(
                    "SOMA_FORMAT_LOST_CLIENT_CHILD",
                    "driver_turns::tests::format_jobs::lifecycle_witness::lost_client_close_release_child",
                );
            }

            /// C format.c:462,515 detach the client cache before job_free; job.c:269 releases its owner once.
            #[test]
            fn lost_client_close_release_child() {
                use std::env;
                use std::time::Duration;

                use soma_command::pending::jobs as pending_jobs;
                use soma_format::format_tree::{FormatFlags, FormatTree};
                use soma_format::jobs::cache_identity::FormatTag;
                use soma_handlers::jobs;
                use soma_handlers::jobs::drive as drive_job;
                use soma_kernel::client_flags::ClientFlags;
                use soma_kernel::environment::environment::Environment;
                use soma_process::job::JobOwner;
                use soma_process::job_registry;
                use soma_process::job_registry::JobRequest;
                use tokio::task;
                use tokio::time::timeout;

                use crate::core::test_support;
                use crate::driver::{RoleDriver, run_role};
                use crate::test_fixtures::clients::register_test_client;
                if env::var_os("SOMA_FORMAT_LOST_CLIENT_CHILD").is_none() {
                    return;
                }
                let core = test_support::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                *globals
                    .global_environment()
                    .borrow_mut() = Environment::default();
                core.set_socket_path(
                    b"/data/Work/JackDrogon/Code/Soma/_ref/tmp/soma-format-lost-client-test"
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
                                jobs.format_job_keys_all()
                                    .next()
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
                        let job = io
                            .process_io()
                            .jobs()
                            .ids()[0];
                        assert_eq!(
                            io.process_io()
                                .jobs()
                                .ids(),
                            [job]
                        );
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        FormatTree::forget_client(formats, client);
                        formats
                            .jobs()
                            .with_registry(|jobs| {
                                assert_eq!(
                                    jobs.format_job_keys_all()
                                        .count(),
                                    1
                                );
                                assert_eq!(
                                    jobs.format_job_keys_all()
                                        .next(),
                                    Some(key)
                                );
                            });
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
                    job_registry::apply_job_request(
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
                            driver.dispatch_job_turn(|io, event| jobs::event(core.command_borrow(), io, event));
                            if let Some(released) = drive_job(
                                core.command_borrow(),
                                driver
                                    .io_context()
                                    .process_io(),
                                job,
                            ) {
                                break released;
                            }
                            task::yield_now().await;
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
                    pending_jobs::release(core.command_borrow(), released);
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
    mod pane_input_request {
        mod stdin_admission {
            use soma_command::queue::queues::cmdq_next;
            use soma_mux::window::flags::PaneFlags;
            use soma_queue::queue_item_batch::cmdq_get_command;

            /// Given no peer, when an admitted read fails, then completion is deferred and releases both file and request.
            #[test]
            fn a_deferred_read_error_releases_the_callback_and_client_pins() {
                use crate::core::test_support;
                use crate::test_fixtures::{clients, control, parser};
                use crate::{driver, test_fixtures};
                driver::run_role(|| async {
                    // Given
                    let owner = test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    let mut driver = driver::RoleDriver::start(owner).unwrap();
                    test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
                    let session = clients::session(core, b"stdin-error");
                    let link = test_fixtures::link_window(core, session, 0, b"stdin-error");
                    let pane_id = core
                        .mux_borrow()
                        .with_registry_mut(|registry| {
                            let pane = registry
                                .targets()
                                .winlink_target(link)
                                .pane
                                .unwrap();
                            let pane = registry
                                .pane_mut(pane)
                                .unwrap();
                            pane.insert_flags(PaneFlags::EMPTY);
                            pane.id()
                                .get()
                        });
                    let clients = core.client_borrow();
                    let (client, pins) = {
                        let client = control::queued_client(core);
                        let text = format!("display-message -I -t %{pane_id}");
                        let commands = parser::parse(core.command_borrow(), text.as_bytes(), None).unwrap();
                        clients
                            .admission()
                            .append(Some(client), cmdq_get_command(commands, None));
                        let pins = clients.with_clients(|clients| {
                            clients
                                .client_pins(client)
                                .unwrap()
                        });

                        // When
                        let completed = cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context());

                        // Then
                        assert_eq!(completed, 0, "a read error must not change command admission");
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
                use std::os::unix::net;
                use std::{fs, process};

                use bstr::BString;
                use soma_command::parser;
                use soma_command::queue::queues::cmdq_next;
                use soma_kernel::client_flags::ClientFlags;
                use soma_kernel::error::Message;
                use soma_language::cmd_parse_flags::CmdParseFlags;
                use soma_queue::queue_item_batch::cmdq_get_command;
                use soma_server::client_session::set_client_session;
                use soma_server::{layout_fix, pane_create, session_links, window_lifecycle};
                use soma_test_harness::child_test;

                use crate::core::test_support as core_test_support;
                use crate::test_fixtures::{
                    clients as test_support, connect_client, finish_loading, parser as test_support_parser,
                };
                use crate::{driver, test_fixtures as command_test_support};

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
                    driver::run_role(|| async {
                        // Given
                        let owner = core_test_support::test_core();
                        command_test_support::initialize_options(owner.mux_borrow());
                        let root = owner.shared_state();
                        let mut driver = driver::RoleDriver::start(owner).unwrap();
                        let directory = child_test::repo_root()
                            .join("_ref/tmp")
                            .join(format!("source-parse-options-{}", process::id()));
                        fs::create_dir_all(&directory).unwrap();
                        let path = directory.join("input.conf");
                        fs::write(&path, b"SOURCE_PIN=assignment\nset-environment -g SOURCE_PIN command\n")
                            .unwrap();
                        let core = root.as_ref();
                        let command = core.command_borrow();
                        let mux = core.mux_borrow();
                        let globals = mux.globals();
                        let session = test_support::session(core, b"source-flags");
                        let window = window_lifecycle::create_window(core.server_borrow(), 300, 24, 0, 0);
                        let pane =
                            pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                        mux.with_registry_mut(|registry| {
                            registry
                                .window_mut(window)
                                .unwrap()
                                .set_active(Some(pane))
                        });
                        layout_fix::init(core.server_borrow(), window, pane);
                        let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                        mux.with_registry_mut(|registry| {
                            registry
                                .session_mut(session)
                                .unwrap()
                                .set_current_key(Some(link))
                        });
                        let (socket, _peer) = net::UnixStream::pair().unwrap();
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
                            let mut input = parser::command_parse_input::CommandParseInput {
                                flags: if inherited_verbose {
                                    CmdParseFlags::VERBOSE
                                } else {
                                    CmdParseFlags::empty()
                                },
                                ..Default::default()
                            };
                            let list = test_support_parser::parse(command, source.as_bytes(), Some(&mut input))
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
                        fs::remove_dir_all(directory).unwrap();
                    })
                    .unwrap();
                }
            }

            mod completion {
                use std::os::unix::ffi::OsStrExt;

                use soma_command::queue::queues::cmdq_next;
                use soma_kernel::error::Message;
                use soma_queue::queue_item_batch::cmdq_get_command;

                use crate::test_fixtures::finish_loading;

                /// Given a directory source, when its read fails, then the raw path follows its OS reason once.
                #[test]
                fn read_failure_reports_raw_path() {
                    use std::{ffi, fs, process};

                    use soma_test_harness::child_test;

                    use crate::core::test_support;
                    use crate::test_fixtures::parser;
                    use crate::{driver, test_fixtures as command_test_support};
                    driver::run_role(|| async {
                        // Given
                        let owner = test_support::test_core();
                        let root = owner.shared_state();
                        let core = root.as_ref();
                        let command = core.command_borrow();
                        command_test_support::initialize_options(owner.mux_borrow());
                        let mut driver = driver::RoleDriver::start(owner).unwrap();
                        let directory = child_test::repo_root()
                            .join("_ref/tmp")
                            .join(format!("source-read-failure-{}", process::id()));
                        // The command parser splits a quoted word at an invalid UTF-8 byte, so the name stays ASCII.
                        let path = directory.join(ffi::OsStr::from_bytes(b"raw.conf"));
                        fs::create_dir_all(&path).unwrap();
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
                            let list = parser::parse(command, &source, None)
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
                        fs::remove_dir_all(directory).unwrap();
                    })
                    .unwrap();
                }
            }
        }
    }
    mod save {
        mod errors {
            use soma_command::queue::queues::cmdq_next;
            use soma_kernel::error::Message;
            use soma_queue::queue_item_batch::cmdq_get_command;

            use crate::test_fixtures::finish_loading;

            /// Given a missing output directory, when save completion fails, then its error and queue continuation survive.
            #[test]
            fn failed_saves_report_and_continue() {
                use crate::core::test_support;
                use crate::test_fixtures::parser;
                use crate::{driver, test_fixtures as command_test_support};
                driver::run_role(|| async {
                    // Given
                    let owner = test_support::test_core();
                    command_test_support::initialize_options(owner.mux_borrow());
                    let root = owner.shared_state();
                    let mut driver = driver::RoleDriver::start(owner).unwrap();
                    let core = root.as_ref();
                    finish_loading(core.command_borrow(), &mut driver.io_context());
                    let server = core.server_borrow();
                    server
                        .buffer_use_case()
                        .set(b"payload".to_vec(), Some(b"saved"))
                        .unwrap();
                    let list = parser::parse(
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
