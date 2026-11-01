//! `interaction::mode` rules (`entry`, `panes`) witnessed through real command effects.

use std::rc::Rc;

use crate::table;
use crate::test_fixtures::{self, CommandFixture};

/// Mode witnesses run production commands rather than the fixture's inert default handlers.
fn test_core() -> Rc<CommandFixture> {
    let core = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
    test_fixtures::initialize_options(core.mux_borrow());
    core
}

mod entry {
    use soma_client::client_view::ClientView;
    use soma_command::queue::queues::cmdq_next;
    use soma_kernel::deferred_free::DeferredFree;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_server::pane_mode::reset_pane;
    use soma_test_harness::local_runtime::run_local as run_role;
    use soma_ui::mode::modes::Modes;
    use soma_ui::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;

    use super::test_core;
    use crate::test_fixtures::IoFixture;
    use crate::test_fixtures::root::clients::{
        install_status_deadline_orders, register_test_client_with_session, session,
    };

    /// The display-panes selection owner returns its client pin inside the reset call itself;
    /// the final release only queues reclamation, so the client is freed at the same turn boundary.
    #[test]
    fn display_panes_reset_returns_its_client_pin_and_defers_the_free_to_the_turn_boundary() {
        use std::iter;

        use soma_command::parser;

        use crate::test_fixtures;
        run_role(|| async {
            let owner = test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let session = session(&core, b"panes-release");
            let link = test_fixtures::link_window(core.server_borrow(), session, 0, b"panes");
            let pane = core
                .mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .winlink(link)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window(window)
                        .unwrap()
                        .active_key()
                        .unwrap()
                });
            let client = register_test_client_with_session(&core, b"panes-client", session);
            install_status_deadline_orders(&core, client);
            let list = parser::entry::parse(core.command_borrow(), b"display-panes -Z -d 0", None).unwrap();
            clients
                .admission()
                .append(Some(client), cmdq_get_command(list, None));
            let mut driver = IoFixture::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
            assert!(Modes::new(core.ui_borrow()).is_current(pane, &WINDOW_PANES_MODE));
            let pins = || clients.with_clients(|clients| clients.client_pins(client));
            assert_eq!(pins(), Some(2), "registration and prepared selection pins");
            // Leave the prepared selection as the last owner, as client loss would.
            let queued = core.deferred_free_turn_cutoff(usize::MAX);
            ClientView::new(clients, client).release();
            assert_eq!(core.deferred_free_turn_cutoff(usize::MAX), queued);

            reset_pane(core.server_borrow(), pane);

            assert_eq!(pins(), Some(0), "the pin is returned before reset returns");
            assert!(
                clients.with_clients(|clients| clients
                    .client(client)
                    .is_some()),
                "client storage waits for the turn boundary"
            );
            let mut cutoff = core.deferred_free_turn_cutoff(usize::MAX);
            let reclaimed = iter::from_fn(|| core.pop_deferred_free(&mut cutoff))
                .skip(queued)
                .filter(|deferred| *deferred == DeferredFree::Client(client))
                .count();
            assert_eq!(reclaimed, 1, "the client is reclaimed once, within this turn's frozen batch");
            // Restore the registration pin the fixture removed so shutdown sees a consistent client.
            ClientView::new(clients, client).retain();
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod zoom {
        use std::rc::Rc;

        use bstr::ByteSlice;
        use soma_command::parser;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key::{ClientKey, PaneKey, WindowKey};
        use soma_mux::window::flags::WindowFlags;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::pane_mode::reset_pane;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{event_dispatch, session_links};
        use soma_test_harness::local_runtime::run_local as run_role;
        use soma_ui::mode::modes::Modes;

        use crate::test_fixtures::root::clients::{
            install_status_deadline_orders, register_test_client_with_session, session,
        };
        use crate::test_fixtures::{CommandFixture, IoFixture, root};
        use crate::{table, test_fixtures};

        const ZOOM_THEN_ENTER: [&str; 4] =
            ["window-zoomed", "window-layout-changed", "pane-mode-entered", "pane-mode-changed"];
        const UNZOOM_THEN_EXIT: [&str; 4] =
            ["window-unzoomed", "window-layout-changed", "pane-mode-exited", "pane-mode-changed"];

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_transition,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        /// Live state seen by a test after its mode command has run.
        struct Entered<'a> {
            core: &'a CommandFixture,
            pane: PaneKey,
            window: WindowKey,
            client: ClientKey,
        }

        impl Entered<'_> {
            fn clear_redraw(&self) {
                self.core
                    .client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(self.client)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                    });
            }

            fn assert_full_redraw(&self) {
                self.core
                    .client_borrow()
                    .with_clients(|clients| {
                        let client = clients
                            .client(self.client)
                            .unwrap();
                        assert!(
                            client
                                .flags()
                                .contains(ClientFlags::ALL_REDRAW)
                        );
                    });
            }

            fn zoomed(&self) -> bool {
                self.core
                    .mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window(self.window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    })
            }

            fn pins(&self) -> Option<usize> {
                self.core
                    .client_borrow()
                    .with_clients(|clients| clients.client_pins(self.client))
            }

            /// Returns and clears everything traced so far.
            fn take_trace(&self) -> Vec<String> {
                let trace = self
                    .core
                    .options(OptionOwner::GlobalSession)
                    .string(b"@mode-trace");
                let globals = self
                    .core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                options.set_string(b"@mode-trace", b"", false);
                let trace = trace
                    .to_str()
                    .unwrap();
                trace
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect()
            }
        }

        /// Records synchronous observations in the fixture's real option store, not captured probe state.
        fn observe_transition(server: ServerBorrow<'_>, notification: &Notification) {
            let globals = server
                .mux()
                .globals();
            let mut options = globals
                .global_session_options()
                .borrow_mut();
            let name = notification
                .name()
                .to_str()
                .unwrap();
            options.set_string(b"@mode-trace", format!(" {name}"), true);
            if name == "window-unzoomed" {
                let window = notification
                    .data()
                    .window_key(b"window")
                    .unwrap();
                let pane = server
                    .mux()
                    .with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        window
                            .active_key()
                            .unwrap()
                    });
                let unstacked = server
                    .ui()
                    .with_pane_ui(pane, |ui| {
                        ui.current_mode_id()
                            .is_none()
                    })
                    .unwrap();
                let observation: &[u8] = if unstacked { b"yes" } else { b"no" };
                options.set_string(b"@unstacked-at-unzoom", observation, false);
            }
            if matches!(name, "pane-mode-exited" | "pane-mode-changed") {
                let pins = server
                    .clients()
                    .with_clients(|clients| {
                        let keys = clients.client_keys();
                        assert_eq!(keys.len(), 1, "this fixture has exactly one selection client");
                        let client = keys[0];
                        clients
                            .client_pins(client)
                            .unwrap()
                    });
                options.set_string(b"@mode-pins", format!(" {name}:{pins}"), true);
            }
        }

        /// Registers observation before the command can publish its entry notifications.
        fn trace_notifications(core: &CommandFixture) {
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_session_options()
                .borrow_mut();
            options.set_string(b"@mode-trace", b"", false);
            options.set_string(b"@mode-pins", b"", false);
            drop(options);
            for name in [
                "window-zoomed",
                "window-unzoomed",
                "window-layout-changed",
                "pane-mode-entered",
                "pane-mode-exited",
                "pane-mode-changed",
            ] {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(name.as_bytes(), SinkKind::HookEvent);
            }
        }

        /// Runs a mode command from an attached client on the active pane of an unzoomed two-pane window.
        fn with_mode_command(command: &[u8], run: impl FnOnce(&Entered<'_>)) {
            run_role(|| async {
                let owner = Rc::new(CommandFixture::with_tables(&table::EXECUTOR, &SINKS));
                let core = owner.shared_state();
                test_fixtures::initialize_options(core.mux_borrow());
                let session = session(&core, b"mode-zoom");
                let (window, pane, _) = root::split_window(&core, 80, 24);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                let client = register_test_client_with_session(&core, b"zoom-client", session);
                install_status_deadline_orders(&core, client);
                trace_notifications(&core);
                let list = parser::entry::parse(core.command_borrow(), command, None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                let mut driver = IoFixture::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                let entered = Entered {
                    core: &core,
                    pane,
                    window,
                    client,
                };
                assert!(
                    core.ui_borrow()
                        .with_pane_ui(pane, |ui| ui
                            .current_mode_id()
                            .is_some())
                        .unwrap()
                );
                run(&entered);
                cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Zoom notifications precede entry, and the mode's unzoom precedes its exit notifications.
        fn assert_zoom_wraps_the_mode(command: &[u8]) {
            with_mode_command(command, |entered| {
                assert_eq!(entered.take_trace(), ZOOM_THEN_ENTER);
                assert!(entered.zoomed());

                reset_pane(
                    entered
                        .core
                        .server_borrow(),
                    entered.pane,
                );

                assert_eq!(entered.take_trace(), UNZOOM_THEN_EXIT);
                assert!(!entered.zoomed());
                assert_eq!(
                    entered
                        .core
                        .options(OptionOwner::GlobalSession)
                        .string(b"@unstacked-at-unzoom"),
                    b"yes",
                    "the mode is unstacked before unzoom"
                );
            });
        }

        /// C `window_panes_init()` zooms an unzoomed window unless `-Z` is given; `window_panes_free()` undoes it.
        #[test]
        fn display_panes_zoom_wraps_entry_and_exit() {
            assert_zoom_wraps_the_mode(b"display-panes -d 0");
        }

        /// C releases the prepared selection inside free, before either mode-exit notification.
        #[test]
        fn display_panes_free_releases_the_selection_before_exit_notifications() {
            with_mode_command(b"display-panes -Z -d 0", |entered| {
                // Step 1: observe the retained selection at both exit notifications.
                entered.take_trace();
                let globals = entered
                    .core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@mode-pins", b"", false);

                // Step 2: run the production reset without an unzoom dependency.
                reset_pane(
                    entered
                        .core
                        .server_borrow(),
                    entered.pane,
                );

                // Step 3: compare notification-time ownership with the completed reset.
                let observed = entered
                    .core
                    .options(OptionOwner::GlobalSession)
                    .string(b"@mode-pins");
                eprintln!("TRACE display-panes selection pins: {observed:?}");
                assert_eq!(
                    observed, b" pane-mode-exited:1 pane-mode-changed:1",
                    "free must release the selection before restoring and announcing the next mode"
                );
                assert_eq!(entered.pins(), Some(1), "reset returned");
            });
        }

        /// A dismissal key restores the full window even when display-panes did not apply zoom.
        #[test]
        fn display_panes_key_exit_requests_window_borders_and_status() {
            use soma_interaction::pane_input::{PaneKeyInput, send_key};
            use soma_kernel::key::key::Key;
            use soma_ui::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;

            with_mode_command(b"display-panes -Z -d 0", |entered| {
                entered.take_trace();
                entered.clear_redraw();
                assert!(
                    Modes::new(
                        entered
                            .core
                            .ui_borrow()
                    )
                    .is_current(entered.pane, &WINDOW_PANES_MODE)
                );
                // A client key on a pane in a mode goes to that mode's key handler.
                send_key(
                    entered
                        .core
                        .command_borrow(),
                    entered.pane,
                    PaneKeyInput::new(Some(entered.client), Key::from_char('q'), None),
                )
                .unwrap();
                entered.assert_full_redraw();
                assert_eq!(entered.take_trace(), ["pane-mode-exited", "pane-mode-changed"]);
            });
        }

        /// Confirming `x` on choose-tree's own window kills it, which closes the tree inside the key; dispatch then
        /// stops instead of reading the closed tree's rows (C reads the freed mode data and the server dies;
        /// DIFF.md).
        #[test]
        fn choose_tree_killing_its_own_window_stops_key_dispatch() {
            assert_tree_kills_its_own_window(&['x', 'y']);
        }

        /// The same holds when the confirmed `X` kills a tagged set that includes the tree's own window.
        #[test]
        fn choose_tree_killing_tagged_windows_including_its_own_stops_key_dispatch() {
            assert_tree_kills_its_own_window(&['t', 'X', 'y']);
        }

        /// Sends `keys` to `choose-tree -wN` on the fixture window; they must kill that window while a second
        /// window keeps the session alive.
        fn assert_tree_kills_its_own_window(keys: &[char]) {
            use soma_interaction::pane_input::{PaneKeyInput, send_key};
            use soma_kernel::key::key::Key;
            use soma_ui::mode::tree::window_tree_mode_state::WINDOW_TREE_MODE;

            with_mode_command(b"choose-tree -wN", |entered| {
                let core = entered.core;
                let session = core
                    .client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(entered.client)
                            .unwrap()
                            .session_key()
                    })
                    .unwrap();
                let (other, _, _) = root::split_window(core, 80, 24);
                session_links::attach(core.server_borrow(), session, other, 1).unwrap();
                // The fixture pins its windows; once linked, the session link alone owns them, as in a server.
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        for window in [entered.window, other] {
                            registry
                                .unpin_window(window)
                                .unwrap();
                        }
                    });
                for &key in keys {
                    assert!(
                        Modes::new(
                            entered
                                .core
                                .ui_borrow()
                        )
                        .is_current(entered.pane, &WINDOW_TREE_MODE),
                        "choose-tree is current until the kill is confirmed"
                    );
                    // A client key on a pane in a mode goes to that mode's key handler.
                    send_key(
                        entered
                            .core
                            .command_borrow(),
                        entered.pane,
                        PaneKeyInput::new(Some(entered.client), Key::from_char(key), None),
                    )
                    .unwrap();
                }
                let (killed_alive, other_alive) = core
                    .mux_borrow()
                    .with_registry(|registry| {
                        (
                            registry
                                .window(entered.window)
                                .is_some(),
                            registry
                                .window(other)
                                .is_some(),
                        )
                    });
                assert!(!killed_alive, "the confirmed kill removed the tree's own window");
                assert!(other_alive, "the session keeps its other window");
            });
        }

        /// C `mode_tree_zoom()` zooms under `-Z`; `mode_tree_free()` undoes it before the exit notifications.
        #[test]
        fn choose_tree_zoom_wraps_entry_and_exit() {
            assert_zoom_wraps_the_mode(b"choose-tree -Z");
        }

        /// C `window_switch_init()` zooms under `-Z`; `window_switch_free()` undoes it.
        #[test]
        fn switch_mode_zoom_wraps_entry_and_exit() {
            assert_zoom_wraps_the_mode(b"switch-mode -Z");
        }
    }
}
