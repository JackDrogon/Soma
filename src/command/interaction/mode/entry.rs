use super::dispatch::init_callback;
use crate::command::CommandBorrow;
use crate::kernel::model_key::PaneKey;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::language::Args;
use crate::server::pane_mode::enter;
use crate::ui::mode::descriptor::{ModeInitArgs, WindowModeDescriptor};

/// Command initializer driver for the server-owned mode entry protocol.
#[derive(Clone, Copy)]
pub(crate) struct ModeEntry<'a> {
    command: CommandBorrow<'a>,
}

impl<'a> ModeEntry<'a> {
    /// Creates a short-lived dispatch view without pinning any pane or entry.
    pub(crate) fn new(command: CommandBorrow<'a>) -> Self {
        Self {
            command,
        }
    }

    /// Selects or initializes a stack entry, ending owner-store borrows before callbacks and notifications.
    /// Returns whether the mode was entered: false when it is already current, initialization rejects it,
    /// or initialization removed its entry.
    /// Port of `window_pane_set_mode()`: requires registered target/source panes, resets
    /// a current non-stackable mode, then publishes entered before changed notifications.
    pub(crate) fn set_pane(
        &self,
        pane_key: PaneKey,
        source_pane: Option<PaneKey>,
        descriptor: &'static WindowModeDescriptor,
        item: Option<QueueItemId>,
        target: Option<&ResolvedTarget>,
        args: Option<&mut Args>,
    ) -> bool {
        let command = self.command;
        let init = init_callback(descriptor.kind());
        let kill = args
            .as_ref()
            .is_some_and(|arguments| arguments.flag_count(b'k') != 0);
        enter(
            command.server(),
            pane_key,
            source_pane,
            descriptor,
            |context, args| init(command, context, args),
            ModeInitArgs {
                item,
                target,
                arguments: args,
            },
            kill,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::client::ClientView;
    use crate::client::test_support::{
        install_status_deadline_orders, register_test_client_with_session, session,
    };
    use crate::command::queue::cmdq_next;
    use crate::events::{Events, probe};
    use crate::kernel::DeferredFree;
    use crate::queue::cmdq_get_command;
    use crate::server::pane_mode::reset_pane;
    use crate::ui::mode::Modes;
    use crate::ui::mode::panes::WINDOW_PANES_MODE;

    /// Copy/view transitions publish redraw flags before their two synchronous notifications.
    #[test]
    fn copy_and_view_redraw_displayed_borders_and_all_containing_status_before_notifications() {
        use crate::client::test_support::{register_test_client_with_session, session};
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::client_flags::ClientFlags;
        use crate::ui::mode::copy::{WINDOW_COPY_MODE, WINDOW_VIEW_MODE};
        use std::cell::RefCell;
        use std::rc::Rc;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(2);
        let core = fixture.core();
        let pane = fixture.pane();
        let window = core
            .mux_borrow()
            .with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
        let viewers = core
            .client_borrow()
            .with_clients(|clients| clients.client_keys());
        let containing = session(core, b"hidden-containing");
        crate::command::test_support::link_window(core, containing, 0, b"selected-other");
        crate::server::session_links::attach(core.server_borrow(), containing, window, 1).unwrap();
        let hidden = register_test_client_with_session(core, b"hidden-viewer", containing);
        let trace = Rc::new(RefCell::new(Vec::new()));
        for name in ["pane-mode-entered", "pane-mode-exited", "pane-mode-changed"] {
            let trace = Rc::clone(&trace);
            let viewers = viewers.clone();
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                name.as_bytes(),
                probe::sink(move |event| {
                    let clients = event
                        .server()
                        .clients();
                    clients.with_clients(|clients| {
                        for viewer in &viewers {
                            let client = clients
                                .client(*viewer)
                                .unwrap();
                            assert!(
                                client
                                    .flags()
                                    .contains(ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS)
                            );
                        }
                        let flags = clients
                            .client(hidden)
                            .unwrap()
                            .flags();
                        assert!(flags.contains(ClientFlags::REDRAW_STATUS));
                        assert!(!flags.contains(ClientFlags::REDRAW_BORDERS));
                    });
                    trace
                        .borrow_mut()
                        .push(name);
                }),
            );
        }
        for descriptor in [&WINDOW_COPY_MODE, &WINDOW_VIEW_MODE] {
            for entering in [true, false] {
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        for key in clients.client_keys() {
                            clients
                                .client_mut(key)
                                .unwrap()
                                .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                        }
                    });
                if entering {
                    let mut arguments = Args::default();
                    assert!(ModeEntry::new(core.command_borrow()).set_pane(
                        pane,
                        Some(pane),
                        descriptor,
                        None,
                        None,
                        Some(&mut arguments)
                    ));
                } else {
                    reset_pane(core.server_borrow(), pane);
                }
                let first = if entering {
                    "pane-mode-entered"
                } else {
                    "pane-mode-exited"
                };
                assert_eq!(trace.take(), [first, "pane-mode-changed"]);
            }
        }
    }

    /// The display-panes selection owner returns its client pin inside the reset call itself;
    /// the final release only queues reclamation, so the client is freed at the same turn boundary.
    #[test]
    fn display_panes_reset_returns_its_client_pin_and_defers_the_free_to_the_turn_boundary() {
        run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            crate::command::test_support::initialize_options(&core);
            let session = session(&core, b"panes-release");
            let link = crate::command::test_support::link_window(&core, session, 0, b"panes");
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
            let list =
                crate::command::parser::parse(core.command_borrow(), b"display-panes -Z -d 0", None).unwrap();
            clients
                .admission()
                .append(Some(client), cmdq_get_command(list, None));
            let mut driver = RoleDriver::start(owner).unwrap();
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
            let reclaimed = std::iter::from_fn(|| core.pop_deferred_free(&mut cutoff))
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
        use super::reset_pane;
        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::test_support::{
            install_status_deadline_orders, register_test_client_with_session, session,
        };
        use crate::command::queue::cmdq_next;
        use crate::events::{Events, probe};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
        use crate::mux::window::WindowFlags;
        use crate::queue::cmdq_get_command;
        use crate::ui::mode::Modes;
        use std::cell::RefCell;
        use std::rc::Rc;

        const ZOOM_THEN_ENTER: [&str; 4] =
            ["window-zoomed", "window-layout-changed", "pane-mode-entered", "pane-mode-changed"];
        const UNZOOM_THEN_EXIT: [&str; 4] =
            ["window-unzoomed", "window-layout-changed", "pane-mode-exited", "pane-mode-changed"];

        /// Live state seen by a test after its mode command has run.
        struct Entered<'a> {
            core: &'a CoreState,
            pane: PaneKey,
            window: WindowKey,
            client: ClientKey,
            trace: Rc<RefCell<Vec<&'static str>>>,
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
            fn take_trace(&self) -> Vec<&'static str> {
                self.trace
                    .take()
            }
        }

        /// Records the zoom, layout and mode transition notifications in their delivery order.
        fn trace_notifications(core: &CoreState) -> Rc<RefCell<Vec<&'static str>>> {
            let trace = Rc::new(RefCell::new(Vec::new()));
            for name in [
                "window-zoomed",
                "window-unzoomed",
                "window-layout-changed",
                "pane-mode-entered",
                "pane-mode-exited",
                "pane-mode-changed",
            ] {
                let trace = Rc::clone(&trace);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    name.as_bytes(),
                    probe::sink(move |_| {
                        trace
                            .borrow_mut()
                            .push(name)
                    }),
                );
            }
            trace
        }

        /// Runs a mode command from an attached client on the active pane of an unzoomed two-pane window.
        fn with_mode_command(command: &[u8], run: impl FnOnce(&Entered<'_>)) {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let session = session(&core, b"mode-zoom");
                let (window, pane, _) = crate::mux::test_support::split_window(&core, 80, 24);
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                let client = register_test_client_with_session(&core, b"zoom-client", session);
                install_status_deadline_orders(&core, client);
                let trace = trace_notifications(&core);
                let list = crate::command::parser::parse(core.command_borrow(), command, None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                let mut driver = RoleDriver::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                let entered = Entered {
                    core: &core,
                    pane,
                    window,
                    client,
                    trace,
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
                let unstacked_at_unzoom = Rc::new(RefCell::new(None));
                Events::new(
                    entered
                        .core
                        .events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-unzoomed",
                    probe::sink({
                        let unstacked_at_unzoom = Rc::clone(&unstacked_at_unzoom);
                        let pane = entered.pane;
                        move |context| {
                            let server = context.server();
                            *unstacked_at_unzoom.borrow_mut() = server
                                .ui()
                                .with_pane_ui(pane, |ui| {
                                    ui.current_mode_id()
                                        .is_none()
                                });
                        }
                    }),
                );

                reset_pane(
                    entered
                        .core
                        .server_borrow(),
                    entered.pane,
                );

                assert_eq!(entered.take_trace(), UNZOOM_THEN_EXIT);
                assert!(!entered.zoomed());
                assert_eq!(*unstacked_at_unzoom.borrow(), Some(true), "the mode is unstacked before unzoom");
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
                let pins = Rc::new(RefCell::new(Vec::new()));
                for name in ["pane-mode-exited", "pane-mode-changed"] {
                    let pins = Rc::clone(&pins);
                    let client = entered.client;
                    Events::new(
                        entered
                            .core
                            .events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        name.as_bytes(),
                        probe::sink(move |context| {
                            let clients = context
                                .server()
                                .clients();
                            let count = clients.with_clients(|clients| clients.client_pins(client));
                            pins.borrow_mut()
                                .push((name, count));
                        }),
                    );
                }

                // Step 2: run the production reset without an unzoom dependency.
                reset_pane(
                    entered
                        .core
                        .server_borrow(),
                    entered.pane,
                );

                // Step 3: compare notification-time ownership with the completed reset.
                pins.borrow_mut()
                    .push(("reset returned", entered.pins()));
                let observed = pins.take();
                eprintln!("TRACE display-panes selection pins: {observed:?}");
                assert_eq!(
                    observed,
                    [("pane-mode-exited", Some(1)), ("pane-mode-changed", Some(1)), ("reset returned", Some(1)),],
                    "free must release the selection before restoring and announcing the next mode"
                );
            });
        }

        /// A dismissal key restores the full window even when display-panes did not apply zoom.
        #[test]
        fn display_panes_key_exit_requests_window_borders_and_status() {
            use crate::kernel::key::Key;
            use crate::ui::mode::descriptor::ModeKeyArgs;

            with_mode_command(b"display-panes -Z -d 0", |entered| {
                entered.take_trace();
                entered.clear_redraw();
                Modes::new(
                    entered
                        .core
                        .ui_borrow(),
                )
                .with_current(entered.pane, |context| {
                    crate::command::interaction::mode::panes::window_panes_mode_key(
                        entered
                            .core
                            .command_borrow(),
                        context,
                        ModeKeyArgs {
                            client: Some(entered.client),
                            key: Key::from_char('q'),
                            mouse: None,
                        },
                    );
                })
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
            use crate::kernel::key::Key;
            use crate::ui::mode::descriptor::ModeKeyArgs;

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
                let (other, _, _) = crate::mux::test_support::split_window(core, 80, 24);
                crate::server::session_links::attach(core.server_borrow(), session, other, 1).unwrap();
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
                    Modes::new(
                        entered
                            .core
                            .ui_borrow(),
                    )
                    .with_current(entered.pane, |context| {
                        crate::command::interaction::mode::tree::window_tree_mode_key(
                            entered
                                .core
                                .command_borrow(),
                            context,
                            ModeKeyArgs {
                                client: Some(entered.client),
                                key: Key::from_char(key),
                                mouse: None,
                            },
                        );
                    })
                    .expect("choose-tree is current until the kill is confirmed");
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

        /// Pane destruction frees without a reset: the unzoom still runs, before the selection owner returns its pin.
        #[test]
        fn pane_destruction_unzooms_before_releasing_the_display_panes_owner() {
            with_mode_command(b"display-panes -d 0", |entered| {
                entered.take_trace();
                let pins_at_unzoom = Rc::new(RefCell::new(None));
                Events::new(
                    entered
                        .core
                        .events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-unzoomed",
                    probe::sink({
                        let pins_at_unzoom = Rc::clone(&pins_at_unzoom);
                        let client = entered.client;
                        move |context| {
                            let clients = context
                                .server()
                                .clients();
                            *pins_at_unzoom.borrow_mut() =
                                clients.with_clients(|clients| clients.client_pins(client));
                        }
                    }),
                );
                assert_eq!(entered.pins(), Some(2), "registration and prepared selection pins");
                entered.clear_redraw();

                crate::server::window_lifecycle::free_pane_modes(
                    entered
                        .core
                        .server_borrow(),
                    entered.pane,
                );

                entered.assert_full_redraw();
                assert_eq!(entered.take_trace(), ["window-unzoomed", "window-layout-changed"]);
                assert!(!entered.zoomed());
                assert_eq!(*pins_at_unzoom.borrow(), Some(2), "unzoom runs before the owner is released");
                assert_eq!(entered.pins(), Some(1), "the selection owner is released");
            });
        }
    }
}
