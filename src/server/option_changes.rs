use super::ServerBorrow;
use crate::client::{Client, ClientView};
use crate::config::options::{OptionEffects, OptionOwner, OptionRef};
use crate::config::palette::{PANE_COLOURS, update_palette};
use crate::config::widths::update_widths;
use crate::emulator::input::input_set_buffer_size;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::log_debug;
use crate::mux::alerts::Alerts;
use crate::mux::session::Sessions;
use crate::mux::window::Panes;
use crate::mux::window::{PaneFlags, ScrollbarMode, ScrollbarPosition};
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::server::ServerActions;
use crate::server::ServerSessions;
use crate::server::layout_fix::fix_panes;
use crate::server::pane_create::pane_scrollbar_style;
use crate::server::window_resizes::WindowResizes;
use crate::ui::redraw::ScreenRedraw;
use crate::ui::redraw::WindowBorder;
use crate::ui::status::view::StatusView;
use std::mem;

/// Propagates option changes through one server's live cache stores and lower-context inputs.
pub struct OptionChanges<'core> {
    server: ServerBorrow<'core>,
}

impl<'core> OptionChanges<'core> {
    /// Lends state without borrowing cells or changing options during construction.
    pub fn new(server: ServerBorrow<'core>) -> Self {
        Self {
            server,
        }
    }

    /// Visits an accept-order snapshot, rechecking client activity after each visitor's effects.
    /// New accepts are excluded, and no registry borrow is held while `visit` runs.
    fn each_client(&self, mut visit: impl FnMut(ClientKey)) {
        for key in ServerActions::new(self.server).active_clients() {
            visit(key);
        }
    }

    /// Calls `visit` for every still-live window from the original ID-ordered snapshot.
    /// Visitors run outside the registry borrow; removed windows are skipped and new ones excluded.
    fn each_window(&self, mut visit: impl FnMut(WindowKey)) {
        let mux = self
            .server
            .mux()
            .mux();
        let windows = {
            mux.assert_registry_unborrowed();
            let registry = mux
                .registry()
                .borrow();
            let mut windows = Vec::new();
            let mut next = registry.first_window_key();
            while let Some(key) = next {
                let window = registry
                    .window_storage(key)
                    .expect("indexed window disappeared");
                windows.push(key);
                next = registry.next_window_key(window.id());
            }
            windows
        };
        for key in windows {
            let is_live = {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                registry
                    .window(key)
                    .is_some()
            };
            if is_live {
                visit(key);
            }
        }
    }

    /// Calls `visit` for every still-live pane from the original ID-ordered snapshot.
    /// Rechecks storage after each callback without retaining a pane borrow across `visit`.
    fn each_pane(&self, mut visit: impl FnMut(PaneKey)) {
        let mux = self
            .server
            .mux()
            .mux();
        let panes = {
            mux.assert_registry_unborrowed();
            let registry = mux
                .registry()
                .borrow();
            let mut panes = Vec::new();
            let mut next = registry.first_pane_key();
            while let Some(key) = next {
                let pane = registry
                    .pane(key)
                    .expect("indexed pane disappeared");
                panes.push(key);
                next = registry.next_pane_key(pane.id());
            }
            panes
        };
        for key in panes {
            let is_live = {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                registry
                    .pane(key)
                    .is_some()
            };
            if is_live {
                visit(key);
            }
        }
    }

    /// Calls `visit` for every session still alive after previous visitors finish.
    /// Snapshots byte-name order before callbacks; new sessions are excluded and visits hold no registry borrow.
    fn each_session(&self, mut visit: impl FnMut(SessionKey)) {
        let mux = self
            .server
            .mux()
            .mux();
        let sessions = {
            mux.assert_registry_unborrowed();
            let registry = mux
                .registry()
                .borrow();
            ServerSessions::new(&registry).keys()
        };
        for key in sessions {
            let is_live = {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                registry
                    .session_records()
                    .is_alive(key)
            };
            if is_live {
                visit(key);
            }
        }
    }

    /// Propagates an already-committed option change, using the name up to its first NUL.
    /// Port of `options_push_changes()`; rules are independent and run in upstream order.
    /// Always refreshes status caches, then sizes, then attached-client redraw requests, even for unknown names.
    /// No registry borrow may cross this call: format, layout and client effects may re-enter the root.
    ///
    /// # Panics
    /// Panics on conflicting state borrows or if a snapshotted object disappears during a synchronous cache update.
    pub fn push(&self, name: &[u8]) {
        let server = self.server;
        let clients = server.clients();
        let mux = server.mux();
        let formats = server.formats();
        // Step 1: resolve the committed name once, retaining the upstream log before any effects.
        let option = c_string_bytes(name);
        log_debug!("options_push_changes: {}", LogBytes::new(option));
        let effects = OptionRef::resolve(option).effects();
        // Maintain emulator inputs before any existing reaction can parse or write a screen.
        if effects.contains(OptionEffects::EMULATOR_SETTINGS) {
            self.refresh_emulator_settings();
        }
        // Step 2: refresh presentation and input defaults in upstream order before pane-specific caches.
        if effects.contains(OptionEffects::THEME_COLOURS) {
            self.refresh_theme_colours();
        }
        if effects.contains(OptionEffects::AUTOMATIC_RENAME) {
            self.mark_automatic_rename(option);
        }
        if effects.contains(OptionEffects::CURSOR_DEFAULTS) {
            self.each_pane(|key| crate::server::pane_presentation::apply_default_cursor(server, key));
        }
        if effects.contains(OptionEffects::FILL_CELLS) {
            self.each_window(|key| WindowBorder::new(server.ui()).set_fill_cells(key));
        }
        if effects.contains(OptionEffects::KEY_TABLE) {
            self.each_client(|key| ClientView::new(clients, key).set_key_table(None));
        }
        if effects.contains(OptionEffects::USER_KEYS) {
            self.rebuild_user_keys();
        }
        if effects.contains(OptionEffects::STATUS_TIMERS) {
            StatusView::new(server.ui()).start_all_timers();
        }
        if effects.contains(OptionEffects::REDRAW_SCENES) {
            ScreenRedraw::new(server.ui()).invalidate_all_scenes();
        }
        if effects.contains(OptionEffects::SILENCE_ALERTS) {
            Alerts::new(mux).reset_all();
        }
        // Step 3: rebuild pane appearance before scrollbar layout, which can trigger layout notifications.
        self.refresh_pane_styles(effects);
        self.refresh_scrollbars(effects);

        // Step 4: update parser/history limits before the unconditional status, size and redraw pass.
        if effects.contains(OptionEffects::CODEPOINT_WIDTHS) {
            update_widths(
                mux.widths(),
                &mux.globals()
                    .global_options()
                    .borrow(),
            );
        }
        if effects.contains(OptionEffects::INPUT_BUFFER_SIZE) {
            // C passes the signed option straight through size_t; a negative value wraps.
            let buffer_size = formats
                .options(OptionOwner::Global)
                .number(option) as usize;
            server.with_input(None, |input| input_set_buffer_size(input.emulator(), buffer_size));
        }
        if effects.contains(OptionEffects::HISTORY_LIMIT) {
            self.each_session(|key| Sessions::new(mux).update_history(key));
        }
        self.finish_refresh();
    }

    /// Publishes global and pane policies after option installation or a committed settings edit.
    /// All scopes deliberately fan out to every pane; no configuration or model borrow crosses publication.
    ///
    /// # Panics
    /// Panics if a live pane lacks its screen record or required inherited options.
    pub fn refresh_emulator_settings(&self) {
        let server = self.server;
        let formats = server.formats();
        let mux = server.mux();
        // Step 1: publish paneless defaults and global rules before any pane can use them.
        let settings = crate::mux::emulator_settings::resolve_emulator_settings(
            formats.options(OptionOwner::Global),
            formats.options(OptionOwner::GlobalWindow),
        );
        server.with_input(None, |input| {
            input
                .emulator()
                .set_settings(settings)
        });
        // Step 2: resolve current parent chains without holding emulator borrows over option reads.
        self.each_pane(|key| Panes::new(mux).refresh_emulator_settings(key));
    }

    /// Applies pane style and palette rules from `options_push_changes()` in their original order.
    /// Palette option reads run outside the model borrow; each palette is restored before any later effects.
    ///
    /// # Panics
    /// Panics if a pane disappears between its liveness check and the synchronous cache update.
    fn refresh_pane_styles(&self, effects: OptionEffects) {
        let server = self.server;
        let mux = server.mux();
        let formats = server.formats();
        if effects.contains(OptionEffects::PANE_STYLE) {
            self.each_pane(|key| {
                mux.screens()
                    .mark_style_changed(key, true);
            });
        }
        if effects.contains(OptionEffects::USER_STYLE) {
            self.each_pane(|key| {
                mux.screens()
                    .mark_style_changed(key, false);
            });
        }
        if effects.contains(OptionEffects::PANE_PALETTE) {
            self.each_pane(|key| {
                // Option-table reads cannot invoke callbacks; the palette is restored before any effects.
                let mut palette = mux
                    .screens()
                    .with_pane_mut(key, |screens| mem::take(screens.colour_palette_mut()))
                    .expect("palette pane screens disappeared");
                formats
                    .options(OptionOwner::Pane(key))
                    .with_entry(PANE_COLOURS, |entry| update_palette(&mut palette, entry));
                mux.screens()
                    .with_pane_mut(key, |screens| *screens.colour_palette_mut() = palette)
                    .expect("palette pane screens disappeared");
            });
        }
    }

    /// Applies scrollbar layout, visibility and style rules from `options_push_changes()` in that order.
    /// Formatting and layout effects run outside registry borrows and may re-enter the root.
    ///
    /// # Panics
    /// Panics if a window disappears during its synchronous scrollbar-setting update.
    fn refresh_scrollbars(&self, effects: OptionEffects) {
        let server = self.server;
        let mux = server.mux();
        let formats = server.formats();
        if effects.contains(OptionEffects::SCROLLBAR_LAYOUT) {
            self.each_window(|key| {
                let options = formats.options(OptionOwner::Window(key));
                let scrollbar = ScrollbarMode::from_option(options.number(b"pane-scrollbars"));
                let position = ScrollbarPosition::from_option(options.number(b"pane-scrollbars-position"));
                {
                    let mut registry = mux
                        .mux()
                        .registry()
                        .borrow_mut();
                    let window = registry
                        .window_mut(key)
                        .expect("scrollbar window disappeared");
                    window.set_scrollbar(scrollbar, position);
                }
                fix_panes(server, key, None);
            });
        }
        if effects.contains(OptionEffects::SCROLLBAR_VISIBILITY) {
            self.each_pane(|key| {
                let mut fx = crate::mux::MuxEffects::new();
                Panes::new(mux).hide_scrollbar(key, &mut fx);
                crate::server::mux_effects::flush(server, &mut fx);
            });
        }
        if effects.contains(OptionEffects::SCROLLBAR_STYLE) {
            self.each_pane(|key| {
                let style = pane_scrollbar_style(server, key);
                {
                    let mut registry = mux
                        .mux()
                        .registry()
                        .borrow_mut();
                    if let Some(pane) = registry.pane_mut(key) {
                        pane.set_scrollbar_style(style);
                    }
                }
            });
            self.each_window(|key| fix_panes(server, key, None));
        }
    }

    /// Applies the theme rule of `options_push_changes()` after a theme option has changed.
    /// Each client resolves colours before an opened TTY is invalidated and redraw is requested;
    /// format expansion and TTY dispatch run without a registry guard held.
    fn refresh_theme_colours(&self) {
        let server = self.server;
        let clients = server.clients();
        self.each_client(|key| {
            crate::server::client_appearance::update_theme_colours(server.formats(), key);
            Client::invalidate_terminal_if_opened(clients, key);
            {
                let mut clients = clients
                    .clients()
                    .registry()
                    .borrow_mut();
                clients
                    .client_mut(key)
                    .expect("theme client disappeared")
                    .request_redraw();
            }
        });
    }

    /// Marks active panes for renaming only in windows where `automatic-rename` is enabled.
    /// Port of that rule in `options_push_changes()`; `option` is its normalized name.
    /// Keeps the ID-ordered window snapshot and rechecks pane storage before setting `CHANGED`.
    fn mark_automatic_rename(&self, option: &[u8]) {
        let formats = self
            .server
            .formats();
        let mux = self
            .server
            .mux()
            .mux();
        self.each_window(|key| {
            let active = {
                mux.assert_registry_unborrowed();
                let registry = mux
                    .registry()
                    .borrow();
                registry
                    .window(key)
                    .and_then(|window| window.active_key())
            };
            if let Some(pane) = active
                && formats
                    .options(OptionOwner::Window(key))
                    .number(option)
                    != 0
            {
                let mut registry = mux
                    .registry()
                    .borrow_mut();
                if let Some(pane) = registry.pane_mut(pane) {
                    pane.insert_flags(PaneFlags::CHANGED);
                }
            }
        });
    }

    /// Rebuilds key tries for opened client TTYs after `user-keys` has changed.
    /// Port of the `user-keys` rule in `options_push_changes()`; unopened TTYs are left alone.
    fn rebuild_user_keys(&self) {
        let clients = self
            .server
            .clients();
        self.each_client(|key| {
            Client::rebuild_terminal_keys_if_opened(clients, key);
        });
    }

    /// Completes `options_push_changes()` after all applicable option rules have run.
    /// Refreshes every session's status cache before recalculating sizes, then requests redraw
    /// only for attached clients; this phase is unconditional, including for unrecognized names.
    fn finish_refresh(&self) {
        let server = self.server;
        let clients = server
            .clients()
            .clients();
        self.each_session(|key| StatusView::new(server.ui()).update_cache(key));
        WindowResizes::new(server).recalculate_all(false);
        self.each_client(|key| {
            let mut clients = clients
                .registry()
                .borrow_mut();
            let client = clients
                .client_mut(key)
                .expect("redraw client disappeared");
            if client
                .session_key()
                .is_some()
            {
                client.request_redraw();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::config::options::{OptionScope, OptionStore};
    use crate::kernel::geometry::Size;
    use crate::kernel::mux_id::WindowId;
    use crate::kernel::pane_id::PaneId;
    use crate::mux::window::Window;

    mod propagation_order {
        use super::*;
        use crate::client::test_support::{
            install_status_deadline_orders, register_test_client, register_test_client_with_session, session,
        };
        use crate::events::{Events, probe};
        use crate::kernel::client_flags::ClientFlags;
        use crate::runtime::{DeadlineKind, DeadlineOwner};
        use std::cell::Cell;
        use std::rc::Rc;

        /// Forces a synchronous manual resize so real event sinks can observe the middle of option propagation.
        fn resizing_root() -> (crate::app::CoreOwner, WindowKey, PaneKey, SessionKey, ClientKey) {
            let core = crate::app::core::test_support::test_core();
            crate::config::test_support::install_non_command_defaults(&core);
            let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let session = session(&core, b"refresh-order");
            // This client observes the final fan-out, not redraw_window() during the unrelated window resize.
            let client = register_test_client_with_session(&core, b"observer", session);
            install_status_deadline_orders(&core, client);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    window
                        .options_mut()
                        .set_number(b"window-size", 2);
                    window.set_manual_size(Size {
                        width: 101,
                        height: 30,
                    });
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(b"status", 2);
                    session
                        .options_mut()
                        .set_number(b"status-position", 0);
                    session
                        .options_mut()
                        .set_number(b"status-interval", 7);
                    session.set_status_geometry(0, -1);
                });
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_size(
                            Size {
                                width: 100,
                                height: 40,
                            },
                            Size::default(),
                        );
                });
            (core, window, pane, session, client)
        }

        /// C options.c:1368,1417,1430 applies theme, status timers and silence reset before sizes and final redraw.
        #[test]
        fn conditional_effects_are_visible_during_resize_before_final_redraw() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for name in [b"theme".as_slice(), b"status", b"monitor-silence"] {
                let (core, window, _, session, client) = resizing_root();
                let unattached = register_test_client(&core, b"unattached");
                let generation = core
                    .mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .redraw_scene_generation()
                    });
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"monitor-silence", 9);
                let observed = Rc::new(Cell::new(0));
                let count = Rc::clone(&observed);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-resized",
                    probe::sink(move |context| {
                        let server = context.server();
                        let mux = server.mux();
                        let clients = server.clients();
                        let deadlines = mux
                            .deadlines()
                            .records();
                        count.set(count.get() + 1);
                        assert_eq!(
                            deadlines
                                .borrow()
                                .is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientStatus),
                            name == b"status"
                        );
                        assert_eq!(
                            deadlines
                                .borrow()
                                .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert),
                            name == b"monitor-silence"
                        );
                        mux.with_registry(|registry| {
                            let session = registry
                                .session(session)
                                .unwrap();
                            assert_eq!((session.status_lines(), session.status_at()), (2, 0));
                            assert_eq!(
                                registry
                                    .window(window)
                                    .unwrap()
                                    .redraw_scene_generation(),
                                // Layout projection and the window size commit each invalidate once.
                                generation + 2 + u64::from(name == b"status")
                            );
                        });
                        clients.with_clients(|clients| {
                            let attached_flags = clients
                                .client(client)
                                .unwrap()
                                .flags();
                            let unattached_flags = clients
                                .client(unattached)
                                .unwrap()
                                .flags();
                            assert_eq!(attached_flags.contains(ClientFlags::ALL_REDRAW), name == b"theme");
                            assert_eq!(
                                attached_flags.contains(ClientFlags::REDRAW_STATUS),
                                name != b"monitor-silence"
                            );
                            assert_eq!(unattached_flags.contains(ClientFlags::ALL_REDRAW), name == b"theme");
                        });
                    }),
                );
                OptionChanges::new(core.server_borrow()).push(name);
                assert_eq!(observed.get(), 1, "{name:?} must reach the observation point");
                assert!(
                    core.client_borrow()
                        .with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .flags())
                        .contains(ClientFlags::ALL_REDRAW)
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// C options.c:1445,1456,1460 commits scrollbar model, visibility and style/layout before size recalculation.
        #[test]
        fn scrollbar_changes_reach_model_and_panes_before_the_final_resize() {
            for name in [b"pane-scrollbars".as_slice(), b"pane-scrollbars-style"] {
                let (core, window, pane, _, client) = resizing_root();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        window
                            .options_mut()
                            .set_number(b"pane-scrollbars", 2);
                        window
                            .options_mut()
                            .set_number(b"pane-scrollbars-position", 1);
                        window
                            .options_mut()
                            .set_string(b"pane-scrollbars-style", b"width=3,pad=1", false);
                        if name == b"pane-scrollbars-style" {
                            window.set_scrollbar(ScrollbarMode::On, ScrollbarPosition::Left);
                        }
                        registry
                            .pane_mut(pane)
                            .unwrap()
                            .set_scrollbar_visible(true);
                    });
                let observed = Rc::new(Cell::new(0));
                let count = Rc::clone(&observed);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"window-resized",
                    probe::sink(move |context| {
                        let server = context.server();
                        let mux = server.mux();
                        let clients = server.clients();
                        count.set(count.get() + 1);
                        mux.with_registry(|registry| {
                            let window = registry
                                .window(window)
                                .unwrap();
                            let pane = registry
                                .pane(pane)
                                .unwrap();
                            assert_eq!(window.scrollbar(), (ScrollbarMode::On, ScrollbarPosition::Left));
                            if name == b"pane-scrollbars" {
                                assert!(
                                    !pane
                                        .scrollbar_facts()
                                        .visible
                                );
                            } else {
                                assert_eq!(
                                    (
                                        pane.scrollbar_style()
                                            .scrollbar_width(),
                                        pane.scrollbar_style()
                                            .scrollbar_pad()
                                    ),
                                    (3, 1)
                                );
                                let cell = pane
                                    .layout_cell()
                                    .unwrap();
                                assert_eq!(
                                    pane.size()
                                        .width
                                        + 4,
                                    window
                                        .layout()
                                        .geometry(cell)
                                        .sx
                                );
                            }
                        });
                        assert!(
                            !clients
                                .with_clients(|clients| clients
                                    .client(client)
                                    .unwrap()
                                    .flags())
                                .intersects(ClientFlags::ALL_REDRAW)
                        );
                    }),
                );
                OptionChanges::new(core.server_borrow()).push(name);
                assert_eq!(observed.get(), 1);
                assert!(
                    core.client_borrow()
                        .with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .flags())
                        .contains(ClientFlags::ALL_REDRAW)
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// C options.c:1476,1479,1480 refreshes unknown-name caches before resize, then redraws the live attached clients.
        #[test]
        fn unknown_name_finishes_with_a_fresh_live_client_set_after_resize_callbacks() {
            let (core, _, _, session, original) = resizing_root();
            let newly_attached = register_test_client(&core, b"attach-during-resize");
            let remains_unattached = register_test_client(&core, b"unattached");
            let accepted = Rc::new(Cell::new(None));
            let accepted_in_callback = Rc::clone(&accepted);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"window-resized",
                probe::sink(move |context| {
                    let server = context.server();
                    let mux = server.mux();
                    let clients = server.clients();
                    assert!(
                        accepted_in_callback
                            .get()
                            .is_none()
                    );
                    mux.with_registry(|registry| {
                        let session = registry
                            .session(session)
                            .unwrap();
                        assert_eq!((session.status_lines(), session.status_at()), (2, 0));
                    });
                    assert!(
                        !clients
                            .with_clients(|clients| clients
                                .client(original)
                                .unwrap()
                                .flags())
                            .intersects(ClientFlags::ALL_REDRAW)
                    );
                    clients.with_registry_and_clients_mut(|models, clients| {
                        clients
                            .client_mut(original)
                            .unwrap()
                            .set_session(None);
                        clients
                            .client_mut(newly_attached)
                            .unwrap()
                            .set_session(models.session(session));
                    });
                    let new_client = crate::client::test_support::register_client(
                        server.ui(),
                        b"accepted-during-resize",
                        ClientFlags::empty(),
                        Some(session),
                    );
                    accepted_in_callback.set(Some(new_client));
                }),
            );
            OptionChanges::new(core.server_borrow()).push(b"not-an-option\0theme");
            let accepted = accepted
                .get()
                .expect("the real resize callback ran");
            core.client_borrow()
                .with_clients(|clients| {
                    for key in [newly_attached, accepted] {
                        assert!(
                            clients
                                .client(key)
                                .unwrap()
                                .flags()
                                .contains(ClientFlags::ALL_REDRAW)
                        );
                    }
                    for key in [original, remains_unattached] {
                        assert!(
                            !clients
                                .client(key)
                                .unwrap()
                                .flags()
                                .intersects(ClientFlags::ALL_REDRAW)
                        );
                    }
                });
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }

    mod emulator_settings {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::emulator::pane_settings::PaneSettings;
        use crate::emulator::test_support::input::PaneFixture;

        const GLOBAL: &[(&[u8], &[i64])] = &[
            (b"backspace", &[0x7f, 0x2000_0000_0048]),
            (b"extended-keys", &[0, 1, 2]),
            (b"extended-keys-format", &[0, 1]),
            (b"get-clipboard", &[0, 1, 2, 3]),
            (b"set-clipboard", &[0, 1, 2]),
            (b"buffer-limit", &[1, 2, 50, i32::MAX as i64]),
            (b"variation-selector-always-wide", &[0, 1]),
        ];
        const PANE: &[(&[u8], &[i64])] = &[
            (b"allow-set-title", &[0, 1]),
            (b"cursor-style", &[0, 1, 2, 3, 4, 5, 6]),
            (b"allow-passthrough", &[0, 1, 2]),
            (b"allow-rename", &[0, 1]),
            (b"scroll-on-clear", &[0, 1]),
            (b"alternate-screen", &[0, 1]),
        ];

        /// Compares each typed field independently with the live option value, not with the production resolver.
        fn assert_global(core: &CoreState) {
            let actual = core
                .server_borrow()
                .with_input(None, |input| {
                    input
                        .emulator()
                        .settings()
                });
            let options = core.options(OptionOwner::Global);
            let numbers = [
                u64::from(actual.backspace) as i64,
                actual.extended_keys as i64,
                actual.extended_keys_format as i64,
                actual.get_clipboard as i64,
                actual.set_clipboard as i64,
                i64::from(actual.buffer_limit),
                i64::from(actual.variation_selector_always_wide),
            ];
            for ((name, _), actual) in GLOBAL
                .iter()
                .zip(numbers)
            {
                assert_eq!(actual, options.number(name), "global {}", String::from_utf8_lossy(name));
            }
            assert_resolved(actual.window_defaults, core.options(OptionOwner::GlobalWindow));
            assert_eq!(
                core.server_borrow()
                    .with_input(None, |input| input.pane_settings(None)),
                actual.window_defaults
            );
        }

        /// Checks all pane rules with an independent field-to-option mapping.
        fn assert_resolved(actual: PaneSettings, options: crate::mux::options::OptionView<'_>) {
            let numbers = [
                i64::from(actual.allow_set_title),
                actual.cursor_style as i64,
                actual.allow_passthrough as i64,
                i64::from(actual.allow_rename),
                i64::from(actual.scroll_on_clear),
                i64::from(actual.alternate_screen),
            ];
            for ((name, _), actual) in PANE
                .iter()
                .zip(numbers)
            {
                assert_eq!(actual, options.number(name), "pane {}", String::from_utf8_lossy(name));
            }
        }

        /// Observes only emulator-owned data; a missing maintenance hook cannot be repaired by this assertion.
        fn assert_pane(core: &CoreState, pane: PaneKey) {
            let mux = core.mux_borrow();
            let settings = mux
                .screens()
                .with_pane(pane, |screens| screens.settings())
                .unwrap();
            assert_resolved(settings, core.options(OptionOwner::Pane(pane)));
        }

        /// Executes the real command/queue path, including option set/unset propagation and pane lifecycle hooks.
        fn command(core: &CoreState, driver: &mut RoleDriver, text: &str) {
            let list = crate::command::parser::parse(core.command_borrow(), text.as_bytes(), None).unwrap();
            core.client_borrow()
                .admission()
                .append(None, crate::queue::cmdq_get_command(list, None));
            assert_eq!(
                crate::command::queue::cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                1,
                "{text}"
            );
        }

        /// Commits a numeric fixture edit in the selected store; publication is explicit at each call site.
        fn set_number(core: &CoreState, owner: OptionOwner, name: &[u8], value: i64) {
            let mux = core.mux_borrow();
            let globals = mux.globals();
            match owner {
                OptionOwner::Global => {
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_number(name, value);
                }
                OptionOwner::GlobalWindow => {
                    globals
                        .global_window_options()
                        .borrow_mut()
                        .set_number(name, value);
                }
                OptionOwner::Window(window) => mux.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    window
                        .options_mut()
                        .set_number(name, value);
                }),
                OptionOwner::Pane(pane) => mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.options_mut()
                        .set_number(name, value);
                }),
                _ => unreachable!("emulator settings have no session scope"),
            }
        }

        /// Removes local overrides through config's unset operation; publication remains explicit.
        fn unset(core: &CoreState, owner: OptionOwner, name: &[u8]) {
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let options = match owner {
                        OptionOwner::Window(window) => registry
                            .window_mut(window)
                            .unwrap()
                            .options_mut(),
                        OptionOwner::Pane(pane) => registry
                            .pane_mut(pane)
                            .unwrap()
                            .options_mut(),
                        _ => unreachable!("fixture unsets only local overrides"),
                    };
                    options
                        .unset(name, None, None)
                        .unwrap();
                });
        }

        /// Every global-only setting covers its full choice range; pane policies cover all three legal scopes
        /// and both fallback steps. Unrelated panes and paneless defaults are checked after every publication.
        #[test]
        fn every_setting_matches_live_options_at_each_legal_scope() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let window = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            let server = core.server_borrow();
            let peer = crate::server::pane_create::add_pane(server, window, Some(pane), 0, Default::default());
            for &(name, values) in GLOBAL {
                for &value in values {
                    set_number(core, OptionOwner::Global, name, value);
                    OptionChanges::new(server).push(name);
                    assert_global(core);
                    assert_pane(core, pane);
                    assert_pane(core, peer);
                }
            }
            for &(name, values) in PANE {
                for &value in values {
                    set_number(core, OptionOwner::GlobalWindow, name, value);
                    OptionChanges::new(server).push(name);
                    assert_global(core);
                    assert_pane(core, pane);
                    set_number(
                        core,
                        OptionOwner::Window(window),
                        name,
                        values[(value as usize + 1) % values.len()],
                    );
                    OptionChanges::new(server).push(name);
                    assert_pane(core, pane);
                    assert_pane(core, peer);
                    set_number(core, OptionOwner::Pane(pane), name, value);
                    OptionChanges::new(server).push(name);
                    assert_pane(core, pane);
                    unset(core, OptionOwner::Pane(pane), name);
                    OptionChanges::new(server).push(name);
                    assert_pane(core, pane);
                    unset(core, OptionOwner::Window(window), name);
                    OptionChanges::new(server).push(name);
                    assert_global(core);
                    assert_pane(core, pane);
                    assert_pane(core, peer);
                }
            }
        }

        /// A new pane's screen record and screen mode reflect settings changed before registration.
        #[test]
        fn new_panes_start_with_current_settings() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let server = core.server_borrow();
            let window = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            for &(name, values) in GLOBAL {
                set_number(
                    core,
                    OptionOwner::Global,
                    name,
                    *values
                        .last()
                        .unwrap(),
                );
                OptionChanges::new(server).push(name);
            }
            for &(name, values) in PANE {
                set_number(
                    core,
                    OptionOwner::Window(window),
                    name,
                    *values
                        .last()
                        .unwrap(),
                );
                OptionChanges::new(server).push(name);
            }
            let pane = crate::server::pane_create::add_pane(
                server,
                window,
                Some(fixture.pane()),
                0,
                Default::default(),
            );
            assert_global(core);
            assert_pane(core, pane);
            assert_pane(core, fixture.pane());
            let mux = core.mux_borrow();
            assert!(
                mux.screens()
                    .with_pane(pane, |screens| screens
                        .base()
                        .mode()
                        .contains(crate::emulator::screen::ScreenMode::EXTENDED_KEYS))
                    .unwrap()
            );
        }

        /// Real swap, join/move and break commands must update every inherited rule before returning.
        #[test]
        fn reparent_commands_and_absent_window_unset_preserve_consistency() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let (first, moving, anchor) = crate::mux::layout::test_support::split_window(&core, 81, 24);
                let (second, other, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
                let session = crate::client::test_support::session(&core, b"em-settings");
                let server = core.server_borrow();
                let first_link = crate::server::session_links::attach(server, session, first, 0).unwrap();
                crate::server::session_links::attach(server, session, second, 1).unwrap();
                let mux = core.mux_borrow();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(first_link))
                });
                mux.with_pane_process_mut(moving, |record| {
                    record
                        .process_mut()
                        .set_shell(b"/bin/sh".into())
                })
                .unwrap();
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::config::test_support::finish_loading(&core, &mut driver.io_context());
                for &(name, values) in PANE {
                    set_number(&core, OptionOwner::Window(first), name, values[0]);
                    set_number(
                        &core,
                        OptionOwner::Window(second),
                        name,
                        *values
                            .last()
                            .unwrap(),
                    );
                    OptionChanges::new(server).push(name);
                }
                let target = |pane| {
                    mux.with_registry(|registry| {
                        format!(
                            "{}",
                            registry
                                .pane(pane)
                                .unwrap()
                                .id()
                        )
                    })
                };
                command(&core, &mut driver, &format!("swap-pane -d -s {} -t {}", target(moving), target(other)));
                assert_pane(&core, moving);
                assert_pane(&core, other);
                assert_eq!(
                    mux.with_registry(|registry| registry
                        .pane(moving)
                        .unwrap()
                        .window_key()),
                    Some(second)
                );
                command(
                    &core,
                    &mut driver,
                    &format!("join-pane -d -h -s {} -t {}", target(moving), target(anchor)),
                );
                assert_pane(&core, moving);
                assert_eq!(
                    mux.with_registry(|registry| registry
                        .pane(moving)
                        .unwrap()
                        .window_key()),
                    Some(first)
                );
                command(&core, &mut driver, &format!("break-pane -d -s {} -t em-settings:2", target(moving)));
                assert_pane(&core, moving);
                let third = mux.with_registry(|registry| {
                    registry
                        .pane(moving)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
                assert_ne!(third, first);
                assert_ne!(third, second);
                command(
                    &core,
                    &mut driver,
                    &format!("move-pane -d -h -s {} -t {}", target(moving), target(anchor)),
                );
                assert_pane(&core, moving);
                // The window has no local entry: -U still commits the pane unset before its no-op return.
                command(&core, &mut driver, "set-option -w -u -t em-settings:0 allow-rename");
                command(&core, &mut driver, &format!("set-option -p -t {} allow-rename on", target(moving)));
                command(&core, &mut driver, "set-option -w -U -t em-settings:0 allow-rename");
                assert_pane(&core, moving);
                assert_pane(&core, anchor);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod iteration {
        use super::*;
        use crate::client::Client;
        use crate::client::test_support::{register_test_client, register_test_client_with_session, session};
        use crate::kernel::client_flags::ClientFlags;

        /// Given no objects, when option fan-out runs, then no visitor is called.
        #[test]
        fn empty_roots_have_no_fan_out() {
            // Given
            let core = crate::app::core::test_support::test_core();
            // When / Then
            let changes = OptionChanges::new(core.server_borrow());
            changes.each_client(|_| panic!("unexpected client"));
            changes.each_window(|_| panic!("unexpected window"));
            changes.each_pane(|_| panic!("unexpected pane"));
            changes.each_session(|_| panic!("unexpected session"));
        }

        /// Snapshot selection retains the root helper's debug-only rejection of nested shared reads.
        #[test]
        fn model_iteration_rejects_nested_shared_access() {
            use std::panic::{AssertUnwindSafe, catch_unwind};

            let core = crate::app::core::test_support::test_core();
            core.mux_borrow()
                .with_registry(|_| {
                    let changes = OptionChanges::new(core.server_borrow());
                    let results = [
                        catch_unwind(AssertUnwindSafe(|| changes.each_window(|_| {}))).is_err(),
                        catch_unwind(AssertUnwindSafe(|| changes.each_pane(|_| {}))).is_err(),
                        catch_unwind(AssertUnwindSafe(|| changes.each_session(|_| {}))).is_err(),
                    ];
                    assert_eq!(results, [cfg!(debug_assertions); 3]);
                });
        }

        /// Given two sessions, when a visitor removes the next and creates another, then neither is visited.
        #[test]
        fn sessions_recheck_liveness_and_exclude_callback_creations() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let first = session(&core, b"first");
            let second = session(&core, b"second");
            let mut visited = Vec::new();
            // When
            OptionChanges::new(core.server_borrow()).each_session(|key| {
                visited.push(key);
                if key == first {
                    let removed = core
                        .mux_borrow()
                        .with_registry_mut(|registry| registry.remove_session(second));
                    assert!(removed.is_some(), "second session was not removed");
                    session(&core, b"third");
                }
            });
            // Then
            assert_eq!(visited, [first], "session snapshot {visited:?}");
        }

        /// Given active clients, when a callback detaches a later client and accepts another,
        /// then only still-active keys from the original accept-order snapshot are visited.
        #[test]
        fn clients_recheck_activity_and_exclude_callback_accepts() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client_keys = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    (0..3)
                        .map(|_| clients.insert_client(Box::new(Client::empty())))
                        .collect::<Vec<_>>()
                });
            let mut visited = Vec::new();

            // When
            OptionChanges::new(core.server_borrow()).each_client(|key| {
                visited.push(key);
                if key == client_keys[0] {
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            assert!(clients.detach_client(client_keys[1]), "second client remains active");
                            clients.insert_client(Box::new(Client::empty()));
                        });
                }
            });

            // Then
            assert_eq!(visited, [client_keys[0], client_keys[2]], "live accept-order snapshot {visited:?}");
        }

        /// An indexed empty window in the test root, with no timers or linked sessions.
        fn window_fixture(core: &CoreState, id: u32) -> WindowKey {
            let mux = core.mux_borrow();
            let orders = (
                mux.deadlines()
                    .new_deadline_order(),
                mux.deadlines()
                    .new_deadline_order(),
                mux.deadlines()
                    .new_deadline_order(),
            );
            let window = Window::create(
                Size::default(),
                Size::default(),
                orders,
                Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
                Default::default(),
            );
            mux.with_registry_mut(|registry| {
                let key = registry.insert_window(Box::new(window));
                registry
                    .window_mut(key)
                    .unwrap()
                    .bind(WindowId::new(id), key);
                assert_eq!(registry.index_window(key), None);
                key
            })
        }

        /// An indexed pane whose storage is owned exclusively by this test root.
        fn pane_fixture(core: &CoreState, id: u32) -> PaneKey {
            let key = crate::mux::window::test_support::pane(core, Size::default());
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry.detach_pane_index(key);
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .bind(PaneId::new(id), key);
                    assert_eq!(registry.index_pane(key), None);
                });
            key
        }

        /// Given every scrollbar choice, when propagated, then the window keeps its mode and side.
        #[test]
        fn scrollbar_options_reach_the_window() {
            // Given
            let core = crate::app::core::test_support::test_core();
            crate::config::test_support::install_non_command_defaults(&core);
            let key = window_fixture(&core, 1);
            let mux = core.mux_borrow();
            let globals = mux.globals();
            for mode in 0..=3 {
                for position in 0..=1 {
                    globals
                        .global_window_options()
                        .borrow_mut()
                        .set_number(b"pane-scrollbars", mode);
                    globals
                        .global_window_options()
                        .borrow_mut()
                        .set_number(b"pane-scrollbars-position", position);

                    // When
                    OptionChanges::new(core.server_borrow()).push(b"pane-scrollbars-position");

                    // Then
                    mux.with_registry(|registry| {
                        let window = registry
                            .window(key)
                            .unwrap();
                        let expected_mode = [
                            ScrollbarMode::Off,
                            ScrollbarMode::Modal,
                            ScrollbarMode::On,
                            ScrollbarMode::AutoHide,
                        ][mode as usize];
                        let expected_position =
                            [ScrollbarPosition::Right, ScrollbarPosition::Left][position as usize];
                        assert_eq!(window.scrollbar(), (expected_mode, expected_position));
                        assert_eq!(window.scrollbar_auto_hides(), mode == 1 || mode == 3);
                    });
                }
            }
        }

        /// Unknown names still refresh attached clients, without the theme rule's unattached-client redraw.
        #[test]
        fn unknown_names_keep_the_unconditional_refresh() {
            for name in
                [b"not-an-option\0theme".as_slice(), b"\0@style", b"dark-theme-missing", b"light-theme-missing"]
            {
                let core = crate::app::core::test_support::test_core();
                crate::config::test_support::install_non_command_defaults(&core);
                let session = session(&core, b"refresh");
                let attached = register_test_client_with_session(&core, b"attached", session);
                let unattached = register_test_client(&core, b"unattached");

                OptionChanges::new(core.server_borrow()).push(name);

                core.client_borrow()
                    .with_clients(|clients| {
                        let attached = clients
                            .client(attached)
                            .unwrap();
                        let unattached = clients
                            .client(unattached)
                            .unwrap();
                        assert!(
                            attached
                                .flags()
                                .contains(ClientFlags::ALL_REDRAW),
                            "{name:?}"
                        );
                        assert!(
                            !unattached
                                .flags()
                                .intersects(ClientFlags::ALL_REDRAW),
                            "{name:?}"
                        );
                    });
            }
        }

        /// Given an indexed pane, when a user option changes, then its cached style becomes dirty.
        #[test]
        fn user_options_invalidate_pane_style() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = pane_fixture(&core, 1);
            let mux = core.mux_borrow();
            let globals = mux.globals();
            for name in [b"window-size".as_slice(), b"aggressive-resize"] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(name).unwrap(), None);
            }
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"status").unwrap(), None);
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                mux.screens()
                    .remove_flags(pane.model_key(), crate::emulator::pane_screens::ScreenFlags::STYLECHANGED);
                assert!(
                    !mux.screens()
                        .flags(pane.model_key())
                        .contains(crate::emulator::pane_screens::ScreenFlags::STYLECHANGED),
                    "fixture's style was already dirty"
                );
            });

            // When
            OptionChanges::new(core.server_borrow()).push(b"@style-\xff");

            // Then
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    mux.screens()
                        .flags(pane.model_key())
                        .contains(crate::emulator::pane_screens::ScreenFlags::STYLECHANGED),
                    "user option did not invalidate style"
                );
            });
        }

        /// Given out-of-order windows, when a callback adds a window, then only the ordered snapshot is visited.
        #[test]
        fn windows_keep_id_order_and_exclude_callback_insertions() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let second = window_fixture(&core, 2);
            let first = window_fixture(&core, 1);
            let mut visited = Vec::new();
            // When
            OptionChanges::new(core.server_borrow()).each_window(|key| {
                visited.push(key);
                if key == first {
                    window_fixture(&core, 3);
                }
            });
            // Then
            assert_eq!(visited, [first, second], "snapshot {visited:?}");
        }

        /// Given two panes, when the first callback removes the second, then the stale key is not visited.
        #[test]
        fn panes_recheck_storage_after_callbacks() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let second = pane_fixture(&core, 2);
            let first = pane_fixture(&core, 1);
            let mut visited = Vec::new();
            // When
            OptionChanges::new(core.server_borrow()).each_pane(|key| {
                visited.push(key);
                if key == first {
                    let removed = core
                        .mux_borrow()
                        .with_registry_mut(|registry| {
                            registry.detach_pane_index(second);
                            assert_eq!(registry.unpin_pane(second), Ok(0), "fixture's storage pin");
                            registry.remove_pane(second)
                        });
                    assert!(removed.is_some(), "second pane remains pinned");
                    drop(
                        core.ui_borrow()
                            .panes()
                            .take(second),
                    );
                    drop(removed);
                }
            });
            // Then
            assert_eq!(visited, [first], "live snapshot {visited:?}");
        }
    }
}
