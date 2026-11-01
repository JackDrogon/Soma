use std::mem;

use soma_client::client::Client;
use soma_client::client_view::ClientView;
use soma_config::options::option_effects::OptionEffects;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_ref::OptionRef;
use soma_config::palette::{PANE_COLOURS, update_palette};
use soma_config::widths::update_widths;
use soma_emulator::input::parser::input_parser::input_set_buffer_size;
use soma_format::scrollbar_style::pane_scrollbar_style;
use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_mux::alerts::Alerts;
use soma_mux::session::sessions::Sessions;
use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::panes::Panes;
use soma_mux::{emulator_settings, mux_effects as soma_mux_mux_effects};
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log_debug;
use soma_text::c_string::c_string_bytes;
use soma_ui::redraw::screen_redraw::ScreenRedraw;
use soma_ui::redraw::window_border::WindowBorder;
use soma_ui::status::view::StatusView;

use super::server_borrow::ServerBorrow;
use crate::layout_fix::fix_panes;
use crate::server_actions::ServerActions;
use crate::server_sessions::ServerSessions;
use crate::window_resizes::WindowResizes;
use crate::{client_appearance, mux_effects, pane_presentation};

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
            self.each_pane(|key| pane_presentation::apply_default_cursor(server, key));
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
        let settings = emulator_settings::resolve_emulator_settings(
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
                let mut fx = soma_mux_mux_effects::MuxEffects::new();
                Panes::new(mux).hide_scrollbar(key, &mut fx);
                mux_effects::flush(server, &mut fx);
            });
        }
        if effects.contains(OptionEffects::SCROLLBAR_STYLE) {
            self.each_pane(|key| {
                let style = pane_scrollbar_style(server.formats(), key);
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
            client_appearance::update_theme_colours(server.formats(), key);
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
    mod session_cache {
        use soma_config::options::option_def::OptionDef;
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_mux::session::sessions::SessionInit;

        use crate::option_changes::OptionChanges;
        use crate::test_fixtures as S;

        /// Given status options, when creating and refreshing a session, then disabled, top and bottom caches agree.
        #[test]
        fn creation_and_option_changes_preserve_lines_and_position() {
            use crate::session_lifecycle;
            for (lines, position, expected) in [(0, 0, -1), (0, 1, -1), (1, 0, 0), (5, 1, 1)] {
                // Given
                let fixture = S::ServerFixture::new();
                let mux = fixture
                    .borrow()
                    .mux();
                let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
                for name in [b"status".as_slice(), b"status-position", b"lock-after-time"] {
                    options.set_default(OptionDef::find(name).unwrap(), None);
                }
                options.set_number(b"status", lines);
                options.set_number(b"status-position", position);
                options.set_number(b"lock-after-time", 0);

                // When
                let key = session_lifecycle::create_session(
                    fixture.borrow(),
                    SessionInit {
                        prefix: None,
                        name: Some(b"cache"),
                        cwd: None,
                        environment: Box::default(),
                        options,
                        termios: None,
                    },
                );

                // Then
                mux.with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!((session.status_lines(), session.status_at()), (lines as u32, expected));
                    assert_eq!(session.creation_time(), session.activity_time(), "creation sample is shared");
                    assert_eq!(registry.session_key_by_name(b"cache"), Some(key), "session is indexed");
                });

                // When
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(key)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(b"status", 2);
                    session
                        .options_mut()
                        .set_number(b"status-position", 1 - position);
                    for _ in 0..7 {
                        session.note_attached_client();
                    }
                });
                OptionChanges::new(fixture.borrow()).push(b"status-position");

                // Then
                mux.with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .unwrap();
                    assert_eq!((session.status_lines(), session.status_at()), (2, (1 - position) as i32));
                    assert_eq!(session.attached(), 0, "resize pass resets attachment count");
                });
            }
        }
    }

    use soma_kernel::geometry::Size;

    use super::*;
    use crate::test_fixtures as S;

    mod propagation_order {
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::geometry::Size;
        use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
        use soma_mux::mux_effects::MuxEffects;
        use soma_mux::window::appearance::{ScrollbarMode, ScrollbarPosition};
        use soma_mux::window::panes::Panes;

        use crate::event_dispatch::SinkExecutor;
        use crate::option_changes::OptionChanges;
        use crate::server_borrow::ServerBorrow;
        use crate::{event_dispatch, test_fixtures as S};

        fn scene(server: ServerBorrow<'_>) -> (WindowKey, PaneKey, SessionKey, ClientKey) {
            server
                .clients()
                .with_registry_and_clients(|registry, clients| {
                    let window = registry
                        .first_window_key()
                        .unwrap();
                    (
                        window,
                        registry
                            .window(window)
                            .unwrap()
                            .panes()[0],
                        registry
                            .first_session_key()
                            .unwrap(),
                        clients.client_keys()[0],
                    )
                })
        }

        /// Forces a synchronous manual resize so real event sinks can observe the middle of option propagation.
        fn resizing_root(
            sinks: &'static SinkExecutor,
        ) -> (S::ServerFixture, WindowKey, PaneKey, SessionKey, ClientKey) {
            let fixture = S::ServerFixture::with_sinks(sinks);
            S::install_non_command_defaults(
                fixture
                    .borrow()
                    .mux()
                    .globals(),
            );
            let (window, pane, _) = S::split_window(fixture.borrow(), 81, 24);
            let session = S::session(fixture.borrow(), b"refresh-order");
            // This client observes the final fan-out, not redraw_window() during the unrelated window resize.
            let client = fixture
                .ui()
                .client_with(b"observer", ClientFlags::empty(), Some(session));
            fixture
                .borrow()
                .mux()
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
            fixture
                .borrow()
                .clients()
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
            (fixture, window, pane, session, client)
        }

        /// C options.c:1368,1417,1430 applies theme, status timers and silence reset before sizes and final redraw.
        #[test]
        fn conditional_effects_are_visible_during_resize_before_final_redraw() {
            use soma_runtime::runtime_startup;
            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let (window, _, session, client) = scene(server);
                let name = S::observer_value(server, b"@option-name");
                let generation: u64 = String::from_utf8(S::observer_value(server, b"@generation"))
                    .unwrap()
                    .parse()
                    .unwrap();
                let unattached = server
                    .clients()
                    .with_clients(|clients| clients.client_keys()[1]);
                let mux = server.mux();
                assert_eq!(
                    mux.deadlines()
                        .is_armed(DeadlineOwner::Client(client), DeadlineKind::ClientStatus),
                    name == b"status"
                );
                assert_eq!(
                    mux.deadlines()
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
                        generation + 2 + u64::from(name == b"status")
                    );
                });
                server
                    .clients()
                    .with_clients(|clients| {
                        let attached = clients
                            .client(client)
                            .unwrap()
                            .flags();
                        let unattached = clients
                            .client(unattached)
                            .unwrap()
                            .flags();
                        assert_eq!(attached.contains(ClientFlags::ALL_REDRAW), name == b"theme");
                        assert_eq!(attached.contains(ClientFlags::REDRAW_STATUS), name != b"monitor-silence");
                        assert_eq!(unattached.contains(ClientFlags::ALL_REDRAW), name == b"theme");
                    });
                S::record_tag(server, b"resize");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for name in [b"theme".as_slice(), b"status", b"monitor-silence"] {
                let (core, window, _, _, client) = resizing_root(&SINKS);
                let _unattached = core
                    .ui()
                    .client(b"unattached");
                let generation = core
                    .borrow()
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .redraw_scene_generation()
                    });
                let globals = core
                    .borrow()
                    .mux()
                    .globals();
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"monitor-silence", 9);
                S::set_observer_value(core.borrow(), b"@option-name", name);
                S::set_observer_value(
                    core.borrow(),
                    b"@generation",
                    generation
                        .to_string()
                        .as_bytes(),
                );
                let sink = Events::new(
                    core.borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(b"window-resized", SinkKind::HookEvent);
                OptionChanges::new(core.borrow()).push(name);
                assert_eq!(S::tags(core.borrow()).len(), 1, "{name:?} must reach the observation point");
                assert!(
                    core.borrow()
                        .clients()
                        .with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .flags())
                        .contains(ClientFlags::ALL_REDRAW)
                );
                Events::new(
                    core.borrow()
                        .events()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// C options.c:1445,1456,1460 commits scrollbar model, visibility and style/layout before size recalculation.
        #[test]
        fn scrollbar_changes_reach_model_and_panes_before_the_final_resize() {
            use crate::mux_effects;

            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let (window, pane, _, client) = scene(server);
                let name = S::observer_value(server, b"@option-name");
                server
                    .mux()
                    .with_registry(|registry| {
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
                            assert_eq!(
                                pane.size()
                                    .width
                                    + 4,
                                window
                                    .layout()
                                    .geometry(
                                        pane.layout_cell()
                                            .unwrap()
                                    )
                                    .sx
                            );
                        }
                    });
                assert!(
                    !server
                        .clients()
                        .with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .flags())
                        .intersects(ClientFlags::ALL_REDRAW)
                );
                S::record_tag(server, b"resize");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            for name in [b"pane-scrollbars".as_slice(), b"pane-scrollbars-style"] {
                let (core, window, pane, _, client) = resizing_root(&SINKS);
                core.borrow()
                    .mux()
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
                    });
                let previous = core
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        let previous = window.scrollbar();
                        window.set_scrollbar(ScrollbarMode::AutoHide, ScrollbarPosition::Left);
                        previous
                    });
                let mut setup_effects = MuxEffects::new();
                Panes::new(
                    core.borrow()
                        .mux(),
                )
                .show_scrollbar(pane, false, &mut setup_effects);
                mux_effects::flush(core.borrow(), &mut setup_effects);
                // Setup damage is already handled; observe only the following option change.
                core.borrow()
                    .clients()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                    });
                core.borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .set_scrollbar(previous.0, previous.1);
                    });
                S::set_observer_value(core.borrow(), b"@option-name", name);
                let sink = Events::new(
                    core.borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(b"window-resized", SinkKind::HookEvent);
                OptionChanges::new(core.borrow()).push(name);
                assert_eq!(S::tags(core.borrow()).len(), 1);
                assert!(
                    core.borrow()
                        .clients()
                        .with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .flags())
                        .contains(ClientFlags::ALL_REDRAW)
                );
                Events::new(
                    core.borrow()
                        .events()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// C options.c:1476,1479,1480 refreshes unknown-name caches before resize, then redraws the live attached clients.
        #[test]
        fn unknown_name_finishes_with_a_fresh_live_client_set_after_resize_callbacks() {
            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let (_, _, session, original) = scene(server);
                assert!(S::tags(server).is_empty());
                let newly_attached = server
                    .clients()
                    .with_clients(|clients| clients.client_keys()[1]);
                server
                    .mux()
                    .with_registry(|registry| {
                        let session = registry
                            .session(session)
                            .unwrap();
                        assert_eq!((session.status_lines(), session.status_at()), (2, 0));
                    });
                assert!(
                    !server
                        .clients()
                        .with_clients(|clients| clients
                            .client(original)
                            .unwrap()
                            .flags())
                        .intersects(ClientFlags::ALL_REDRAW)
                );
                server
                    .clients()
                    .with_registry_and_clients_mut(|models, clients| {
                        clients
                            .client_mut(original)
                            .unwrap()
                            .set_session(None);
                        clients
                            .client_mut(newly_attached)
                            .unwrap()
                            .set_session(models.session(session));
                    });
                S::register_client(server, b"accepted-during-resize", ClientFlags::empty(), Some(session));
                S::record_tag(server, b"accepted");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let (core, _, _, _, original) = resizing_root(&SINKS);
            let newly_attached = core
                .ui()
                .client(b"attach-during-resize");
            let remains_unattached = core
                .ui()
                .client(b"unattached");
            let sink = Events::new(
                core.borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"window-resized", SinkKind::HookEvent);
            OptionChanges::new(core.borrow()).push(b"not-an-option\0theme");
            assert_eq!(S::tags(core.borrow()), [b"accepted".to_vec()], "the real resize callback ran");
            let accepted = core
                .borrow()
                .clients()
                .with_clients(|clients| clients.client_keys()[3]);
            core.borrow()
                .clients()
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
                core.borrow()
                    .events()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
    }

    mod emulator_settings {
        mod fixture {
            use soma_config::options::option_owner::OptionOwner;
            use soma_emulator::pane_settings::PaneSettings;
            use soma_kernel::model_key::PaneKey;
            use soma_mux::options::option_view::OptionView;

            use crate::server_borrow::ServerBorrow;

            pub(super) fn install_parser(server: ServerBorrow<'_>, pane: PaneKey) {
                use soma_emulator::input::parser::input_parser::InputOwner;

                use crate::test_fixtures;

                let parser = test_fixtures::reply_parser(server, InputOwner::Pane(pane));
                let previous = server
                    .mux()
                    .with_registry_and_screens_mut(|_, screens| {
                        screens
                            .get_mut(pane)
                            .unwrap()
                            .install_input_parser(parser)
                    });
                assert!(previous.is_none());
            }

            pub(super) const GLOBAL: &[(&[u8], &[i64])] = &[
                (b"backspace", &[0x7f, 0x2000_0000_0048]),
                (b"extended-keys", &[0, 1, 2]),
                (b"extended-keys-format", &[0, 1]),
                (b"get-clipboard", &[0, 1, 2, 3]),
                (b"set-clipboard", &[0, 1, 2]),
                (b"buffer-limit", &[1, 2, 50, i32::MAX as i64]),
                (b"variation-selector-always-wide", &[0, 1]),
            ];
            pub(super) const PANE: &[(&[u8], &[i64])] = &[
                (b"allow-set-title", &[0, 1]),
                (b"cursor-style", &[0, 1, 2, 3, 4, 5, 6]),
                (b"allow-passthrough", &[0, 1, 2]),
                (b"allow-rename", &[0, 1]),
                (b"scroll-on-clear", &[0, 1]),
                (b"alternate-screen", &[0, 1]),
            ];

            /// Compares each typed field independently with the live option value, not with the production resolver.
            pub(super) fn assert_global(server: ServerBorrow<'_>) {
                use soma_config::options::option_owner::OptionOwner;
                let actual = server.with_input(None, |input| {
                    input
                        .emulator()
                        .settings()
                });
                let options = server
                    .formats()
                    .options(OptionOwner::Global);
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
                assert_resolved(
                    actual.window_defaults,
                    server
                        .formats()
                        .options(OptionOwner::GlobalWindow),
                );
            }

            /// Checks all pane rules with an independent field-to-option mapping.
            fn assert_resolved(actual: PaneSettings, options: OptionView<'_>) {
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

            /// Exercises the installed pane policy through title, cursor and alternate-screen input.
            pub(super) fn assert_pane(server: ServerBorrow<'_>, pane: PaneKey) {
                use soma_config::options::option_owner::OptionOwner;

                use crate::pane_input;
                let mux = server.mux();
                let options = server
                    .formats()
                    .options(OptionOwner::Pane(pane));
                let allow_title = options.number(b"allow-set-title") != 0;
                let alternate = options.number(b"alternate-screen") != 0;
                pane_input::parse_buffer(server, pane, b"\x1b]2;before\x07");
                let before = mux
                    .screens()
                    .with_pane(pane, |screens| {
                        screens
                            .base()
                            .title()
                            .to_vec()
                    })
                    .unwrap();
                pane_input::parse_buffer(server, pane, b"\x1b]2;after\x07\x1b[?1049h");
                mux.screens()
                    .with_pane(pane, |screens| {
                        assert_eq!(
                            screens
                                .base()
                                .title(),
                            if allow_title { b"after" } else { before.as_slice() }
                        );
                        assert_eq!(screens.is_alternate(), alternate);
                    })
                    .unwrap();
                pane_input::parse_buffer(server, pane, b"\x1b[?1049l");
            }

            /// Commits a numeric fixture edit in the selected store; publication is explicit at each call site.
            pub(super) fn set_number(server: ServerBorrow<'_>, owner: OptionOwner, name: &[u8], value: i64) {
                let mux = server.mux();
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
            pub(super) fn unset(server: ServerBorrow<'_>, owner: OptionOwner, name: &[u8]) {
                server
                    .mux()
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
        }

        /// Every global-only setting covers its full choice range; pane policies cover all three legal scopes
        /// and both fallback steps. Unrelated panes and paneless defaults are checked after every publication.
        #[test]
        fn every_setting_matches_live_options_at_each_legal_scope() {
            use soma_config::options::option_owner::OptionOwner;
            use soma_runtime::runtime_startup;

            use self::fixture::{GLOBAL, PANE, assert_global, assert_pane, install_parser, set_number, unset};
            use crate::option_changes::OptionChanges;
            use crate::pane_create;
            use crate::test_fixtures::PaneFixture;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();
            let window = server
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            let peer = pane_create::add_pane(server, window, Some(pane), 0, Default::default());
            install_parser(server, peer);
            for &(name, values) in GLOBAL {
                for &value in values {
                    set_number(server, OptionOwner::Global, name, value);
                    OptionChanges::new(server).push(name);
                    assert_global(server);
                    assert_pane(server, pane);
                    assert_pane(server, peer);
                }
            }
            for &(name, values) in PANE {
                for &value in values {
                    set_number(server, OptionOwner::GlobalWindow, name, value);
                    OptionChanges::new(server).push(name);
                    assert_global(server);
                    assert_pane(server, pane);
                    set_number(
                        server,
                        OptionOwner::Window(window),
                        name,
                        values[(value as usize + 1) % values.len()],
                    );
                    OptionChanges::new(server).push(name);
                    assert_pane(server, pane);
                    assert_pane(server, peer);
                    set_number(server, OptionOwner::Pane(pane), name, value);
                    OptionChanges::new(server).push(name);
                    assert_pane(server, pane);
                    unset(server, OptionOwner::Pane(pane), name);
                    OptionChanges::new(server).push(name);
                    assert_pane(server, pane);
                    unset(server, OptionOwner::Window(window), name);
                    OptionChanges::new(server).push(name);
                    assert_global(server);
                    assert_pane(server, pane);
                    assert_pane(server, peer);
                }
            }
        }

        /// A new pane's screen record and screen mode reflect settings changed before registration.
        #[test]
        fn new_panes_start_with_current_settings() {
            use soma_config::options::option_owner::OptionOwner;
            use soma_emulator::screen::screen::ScreenMode;
            use soma_runtime::runtime_startup;

            use self::fixture::{GLOBAL, PANE, assert_global, assert_pane, install_parser, set_number};
            use crate::option_changes::OptionChanges;
            use crate::pane_create;
            use crate::test_fixtures::PaneFixture;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let window = server
                .mux()
                .with_registry(|registry| {
                    registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            for &(name, values) in GLOBAL {
                set_number(
                    server,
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
                    server,
                    OptionOwner::Window(window),
                    name,
                    *values
                        .last()
                        .unwrap(),
                );
                OptionChanges::new(server).push(name);
            }
            let pane = pane_create::add_pane(server, window, Some(fixture.pane()), 0, Default::default());
            install_parser(server, pane);
            assert_global(server);
            assert_pane(server, pane);
            assert_pane(server, fixture.pane());
            let mux = server.mux();
            assert!(
                mux.screens()
                    .with_pane(pane, |screens| screens
                        .base()
                        .mode()
                        .contains(ScreenMode::EXTENDED_KEYS))
                    .unwrap()
            );
        }
    }

    mod iteration {
        use soma_kernel::client_flags::ClientFlags;

        use super::*;

        /// Given no objects, when option fan-out runs, then no visitor is called.
        #[test]
        fn empty_roots_have_no_fan_out() {
            // Given
            let fixture = S::ServerFixture::new();
            // When / Then
            let changes = OptionChanges::new(fixture.borrow());
            changes.each_client(|_| panic!("unexpected client"));
            changes.each_window(|_| panic!("unexpected window"));
            changes.each_pane(|_| panic!("unexpected pane"));
            changes.each_session(|_| panic!("unexpected session"));
        }

        /// Snapshot selection retains the root helper's debug-only rejection of nested shared reads.
        #[test]
        fn model_iteration_rejects_nested_shared_access() {
            use std::panic::{AssertUnwindSafe, catch_unwind};

            let fixture = S::ServerFixture::new();
            fixture
                .borrow()
                .mux()
                .with_registry(|_| {
                    let changes = OptionChanges::new(fixture.borrow());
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
            let fixture = S::ServerFixture::new();
            let first = S::session(fixture.borrow(), b"first");
            let second = S::session(fixture.borrow(), b"second");
            let mut visited = Vec::new();
            // When
            OptionChanges::new(fixture.borrow()).each_session(|key| {
                visited.push(key);
                if key == first {
                    fixture
                        .borrow()
                        .mux()
                        .with_registry_mut(|registry| registry.detach_session_indices(second));
                    S::release_session(
                        fixture
                            .borrow()
                            .mux(),
                        second,
                    );
                    assert!(
                        fixture
                            .borrow()
                            .mux()
                            .with_registry(|registry| registry
                                .session(second)
                                .is_none()),
                        "second session was not removed"
                    );
                    S::session(fixture.borrow(), b"third");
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
            let fixture = S::ServerFixture::new();
            let client_keys: Vec<_> = (0..3)
                .map(|_| {
                    fixture
                        .ui()
                        .client(b"iteration")
                })
                .collect();
            let mut visited = Vec::new();

            // When
            OptionChanges::new(fixture.borrow()).each_client(|key| {
                visited.push(key);
                if key == client_keys[0] {
                    fixture
                        .borrow()
                        .clients()
                        .with_clients_mut(|clients| {
                            assert!(clients.detach_client(client_keys[1]), "second client remains active");
                        });
                    fixture
                        .ui()
                        .client(b"accepted");
                }
            });

            // Then
            assert_eq!(visited, [client_keys[0], client_keys[2]], "live accept-order snapshot {visited:?}");
        }

        /// An indexed empty window in the test root, with no timers or linked sessions.
        fn window_fixture(server: ServerBorrow<'_>) -> WindowKey {
            S::window(server, Size::default())
        }

        /// An indexed pane whose storage is owned exclusively by this test root.
        fn pane_fixture(server: ServerBorrow<'_>) -> PaneKey {
            S::window_with_pane(server).1
        }

        /// Given every scrollbar choice, when propagated, then the window keeps its mode and side.
        #[test]
        fn scrollbar_options_reach_the_window() {
            // Given
            let fixture = S::ServerFixture::new();
            S::install_non_command_defaults(
                fixture
                    .borrow()
                    .mux()
                    .globals(),
            );
            let key = window_fixture(fixture.borrow());
            let mux = fixture
                .borrow()
                .mux();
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
                    OptionChanges::new(fixture.borrow()).push(b"pane-scrollbars-position");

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
                let fixture = S::ServerFixture::new();
                S::install_non_command_defaults(
                    fixture
                        .borrow()
                        .mux()
                        .globals(),
                );
                let session = S::session(fixture.borrow(), b"refresh");
                let attached = fixture
                    .ui()
                    .client_with(b"attached", ClientFlags::empty(), Some(session));
                let unattached = fixture
                    .ui()
                    .client(b"unattached");

                OptionChanges::new(fixture.borrow()).push(name);

                fixture
                    .borrow()
                    .clients()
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
            use soma_config::options;
            use soma_emulator::pane_screens;
            // Given
            let fixture = S::ServerFixture::new();
            let key = pane_fixture(fixture.borrow());
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            for name in [b"window-size".as_slice(), b"aggressive-resize"] {
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_default(options::option_def::OptionDef::find(name).unwrap(), None);
            }
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"status").unwrap(), None);
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                mux.screens()
                    .remove_flags(pane.model_key(), pane_screens::ScreenFlags::STYLECHANGED);
                assert!(
                    !mux.screens()
                        .flags(pane.model_key())
                        .contains(pane_screens::ScreenFlags::STYLECHANGED),
                    "fixture's style was already dirty"
                );
            });

            // When
            OptionChanges::new(fixture.borrow()).push(b"@style-\xff");

            // Then
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    mux.screens()
                        .flags(pane.model_key())
                        .contains(pane_screens::ScreenFlags::STYLECHANGED),
                    "user option did not invalidate style"
                );
            });
        }

        /// Given issued window IDs, callbacks visit the original ID order and exclude insertions.
        #[test]
        fn windows_keep_id_order_and_exclude_callback_insertions() {
            // Given
            let fixture = S::ServerFixture::new();
            let first = window_fixture(fixture.borrow());
            let second = window_fixture(fixture.borrow());
            let mut visited = Vec::new();
            // When
            OptionChanges::new(fixture.borrow()).each_window(|key| {
                visited.push(key);
                if key == first {
                    window_fixture(fixture.borrow());
                }
            });
            // Then
            assert_eq!(visited, [first, second], "snapshot {visited:?}");
        }

        /// Given two panes, when the first callback removes the second, then the stale key is not visited.
        #[test]
        fn panes_recheck_storage_after_callbacks() {
            use soma_mux::window::panes::Panes;
            use soma_mux::window::windows::Windows;

            use crate::window_lifecycle;
            // Given
            let fixture = S::ServerFixture::new();
            let first = pane_fixture(fixture.borrow());
            let second = pane_fixture(fixture.borrow());
            let mut visited = Vec::new();
            // When
            OptionChanges::new(fixture.borrow()).each_pane(|key| {
                visited.push(key);
                if key == first {
                    let server = fixture.borrow();
                    let mux = server.mux();
                    let window = mux.with_registry(|registry| {
                        registry
                            .pane(second)
                            .unwrap()
                            .window_key()
                            .unwrap()
                    });
                    Windows::new(mux).remove_pane_order(window, second);
                    window_lifecycle::destroy_pane(server, second);
                    let panes = Panes::new(mux);
                    // These fixture panes never opened endpoints, so their close barrier is already satisfied.
                    let _ = panes.take_destroyed_pane_lifecycle(second);
                    panes.finish_pane_destroy(second);
                    window_lifecycle::reclaim_pane(server, second);
                    assert!(
                        fixture
                            .borrow()
                            .mux()
                            .with_registry(|registry| registry
                                .pane(second)
                                .is_none()),
                        "second pane remains pinned"
                    );
                }
            });
            // Then
            assert_eq!(visited, [first], "live snapshot {visited:?}");
        }
    }
}
