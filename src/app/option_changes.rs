use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::ClientView;
use crate::app::server_client::dispatch_client_tty_output;
use crate::app::server_sessions::ServerSessions;
use crate::config::options::{OptionName, OptionOwner};
use crate::mux::alerts::Alerts;
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::mux::resize::WindowResizes;
use crate::mux::window::{PaneFlags, ScrollbarMode, ScrollbarPosition};
use crate::platform::bytes::c_string_bytes;
use crate::terminal::input::input_set_buffer_size;
use crate::terminal::style::pane_scrollbar_style;
use crate::terminal::tty::{TtyFlags, TtyOutputCommand};
use crate::terminal::tty_keys::tty_keys_build;
use crate::terminal::utf8::utf8_update_width_cache;
use crate::ui::screen_redraw::ScreenRedraw;
use crate::ui::window_border::WindowBorder;

/// Propagates option changes through the caches owned by one server root.
pub(crate) struct OptionChanges<'core> {
    core: &'core CoreState,
}

impl<'core> OptionChanges<'core> {
    pub(crate) fn new(core: &'core CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Calls `visit` for every client, in server order.
    fn each_client(&self, mut visit: impl FnMut(ClientKey)) {
        for key in ServerActions::new(self.core).active_clients() {
            visit(key);
        }
    }

    /// Calls `visit` for every still-live window from the original ID-ordered snapshot.
    fn each_window(&self, mut visit: impl FnMut(WindowKey)) {
        let core = self.core;
        let windows = core.with_registry(|registry| {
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
        });
        for key in windows {
            if core.with_registry(|registry| {
                registry
                    .window(key)
                    .is_some()
            }) {
                visit(key);
            }
        }
    }

    /// Calls `visit` for every still-live pane from the original ID-ordered snapshot.
    fn each_pane(&self, mut visit: impl FnMut(PaneKey)) {
        let core = self.core;
        let panes = core.with_registry(|registry| {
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
        });
        for key in panes {
            if core.with_registry(|registry| {
                registry
                    .pane(key)
                    .is_some()
            }) {
                visit(key);
            }
        }
    }

    /// Calls `visit` for every session still alive after previous visitors finish.
    fn each_session(&self, mut visit: impl FnMut(SessionKey)) {
        let core = self.core;
        let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
        for key in sessions {
            if core.with_registry(|registry| {
                registry
                    .session_records()
                    .is_alive(key)
            }) {
                visit(key);
            }
        }
    }

    /// Applies the name up to its first NUL, then redraws every attached client.
    pub(crate) fn push(&self, name: &[u8]) {
        let core = self.core;
        let option = c_string_bytes(name);
        crate::log_debug!("options_push_changes: {}", LogBytes(option));
        if option == b"theme" || option.starts_with(b"dark-theme-") || option.starts_with(b"light-theme-") {
            self.each_client(|key| {
                ClientView::new(core, key).update_theme_colours();
                let opened = core.with_registry(|registry| {
                    registry
                        .client(key)
                        .expect("theme client disappeared")
                        .tty()
                        .flags()
                        .contains(TtyFlags::OPENED)
                });
                if opened {
                    dispatch_client_tty_output(core, key, TtyOutputCommand::Invalidate);
                }
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(key)
                        .expect("theme client disappeared")
                        .request_redraw();
                });
            });
        }
        if option == b"automatic-rename" {
            self.each_window(|key| {
                let active = core.with_registry(|registry| {
                    registry
                        .window(key)
                        .and_then(|window| window.active_key())
                });
                if let Some(pane) = active
                    && core
                        .options(OptionOwner::Window(key))
                        .number(option)
                        != 0
                {
                    core.with_registry_mut(|registry| {
                        if let Some(pane) = registry.pane_mut(pane) {
                            pane.insert_flags(PaneFlags::CHANGED);
                        }
                    });
                }
            });
        }
        if matches!(option, b"cursor-colour" | b"cursor-style") {
            self.each_pane(|key| {
                core.panes()
                    .default_cursor(key)
            });
        }
        if option == b"fill-character" {
            self.each_window(|key| WindowBorder::new(core).set_fill_cells(key));
        }
        if option == b"key-table" {
            self.each_client(|key| ClientView::new(core, key).set_key_table(None));
        }
        if option == b"user-keys" {
            self.each_client(|key| {
                core.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("key table client disappeared");
                    if client
                        .tty()
                        .flags()
                        .contains(TtyFlags::OPENED)
                    {
                        tty_keys_build(core, client.tty_mut());
                    }
                });
            });
        }
        if option == b"status" || option == b"status-interval" {
            core.status_line()
                .start_all_timers();
        }
        if matches!(
            option,
            b"status"
                | b"status-position"
                | b"pane-border-indicators"
                | b"pane-border-lines"
                | b"pane-border-status"
                | b"pane-scrollbars"
                | b"pane-scrollbars-timeout"
                | b"pane-scrollbars-position"
                | b"pane-scrollbars-style"
        ) {
            ScreenRedraw::new(core).invalidate_all_scenes();
        }
        if option == b"monitor-silence" {
            Alerts::new(core).reset_all();
        }
        if option == b"window-style" || option == b"window-active-style" {
            self.each_pane(|key| {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .expect("styled pane disappeared")
                        .insert_flags(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
                })
            });
        }
        if OptionName::is_user(option) {
            self.each_pane(|key| {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .expect("styled pane disappeared")
                        .insert_flags(PaneFlags::STYLECHANGED);
                })
            });
        }
        if option == b"pane-colours" {
            self.each_pane(|key| {
                // Option-table reads cannot invoke callbacks; the palette is restored before any effects.
                let mut palette = core.with_registry_mut(|registry| {
                    std::mem::take(
                        registry
                            .pane_mut(key)
                            .expect("palette pane disappeared")
                            .colour_palette_mut(),
                    )
                });
                palette.update_from_options(core, OptionOwner::Pane(key));
                core.with_registry_mut(|registry| {
                    *registry
                        .pane_mut(key)
                        .expect("palette pane disappeared")
                        .colour_palette_mut() = palette;
                });
            });
        }
        if matches!(option, b"pane-border-status" | b"pane-scrollbars" | b"pane-scrollbars-position") {
            self.each_window(|key| {
                let options = core.options(OptionOwner::Window(key));
                let scrollbar = ScrollbarMode::from_option(options.number(b"pane-scrollbars"));
                let position = ScrollbarPosition::from_option(options.number(b"pane-scrollbars-position"));
                core.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(key)
                        .expect("scrollbar window disappeared");
                    window.set_scrollbar(scrollbar, position);
                });
                layout_fix_panes(core, key, None);
            });
        }
        if option == b"pane-scrollbars" {
            self.each_pane(|key| {
                core.panes()
                    .hide_scrollbar(key)
            });
        }
        if option == b"pane-scrollbars-style" {
            self.each_pane(|key| {
                let style = pane_scrollbar_style(core, OptionOwner::Pane(key));
                core.with_registry_mut(|registry| {
                    if let Some(pane) = registry.pane_mut(key) {
                        pane.set_scrollbar_style(style);
                    }
                });
            });
            self.each_window(|key| layout_fix_panes(core, key, None));
        }
        if option == b"codepoint-widths" {
            utf8_update_width_cache(core);
        }
        if option == b"input-buffer-size" {
            // C passes the signed option straight through size_t; a negative value wraps.
            let buffer_size = core
                .options(crate::config::options::OptionOwner::Global)
                .number(option) as usize;
            input_set_buffer_size(core, buffer_size);
        }
        if option == b"history-limit" {
            self.each_session(|key| {
                core.sessions()
                    .update_history(key)
            });
        }
        self.each_session(|key| {
            core.status_line()
                .update_cache(key)
        });
        WindowResizes::new(core).recalculate_all(false);
        self.each_client(|key| {
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .expect("redraw client disappeared");
                if client
                    .session_key()
                    .is_some()
                {
                    client.request_redraw();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::options::{OptionScope, OptionStore};
    use crate::geometry::Size;
    use crate::mux::window::Window;
    use crate::mux::{PaneId, WindowId};

    mod iteration {
        use super::*;

        /// Given no objects, when option fan-out runs, then no visitor is called.
        #[test]
        fn empty_roots_have_no_fan_out() {
            // Given
            let core = crate::app::core::test_support::test_core();
            // When / Then
            let changes = OptionChanges::new(&core);
            changes.each_client(|_| panic!("unexpected client"));
            changes.each_window(|_| panic!("unexpected window"));
            changes.each_pane(|_| panic!("unexpected pane"));
            changes.each_session(|_| panic!("unexpected session"));
        }

        /// Given two sessions, when a visitor removes the next and creates another, then neither is visited.
        #[test]
        fn sessions_recheck_liveness_and_exclude_callback_creations() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let first = crate::app::server_client::test_support::session(&core, b"first");
            let second = crate::app::server_client::test_support::session(&core, b"second");
            let mut visited = Vec::new();
            // When
            OptionChanges::new(&core).each_session(|key| {
                visited.push(key);
                if key == first {
                    let removed = core.with_registry_mut(|registry| registry.remove_session(second));
                    assert!(removed.is_some(), "second session was not removed");
                    crate::app::server_client::test_support::session(&core, b"third");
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
            let clients = core.with_registry_mut(|registry| {
                (0..3)
                    .map(|_| registry.insert_client(Box::new(crate::app::server_client::Client::empty())))
                    .collect::<Vec<_>>()
            });
            let mut visited = Vec::new();

            // When
            OptionChanges::new(&core).each_client(|key| {
                visited.push(key);
                if key == clients[0] {
                    core.with_registry_mut(|registry| {
                        assert!(registry.detach_client(clients[1]), "second client remains active");
                        registry.insert_client(Box::new(crate::app::server_client::Client::empty()));
                    });
                }
            });

            // Then
            assert_eq!(visited, [clients[0], clients[2]], "live accept-order snapshot {visited:?}");
        }

        /// An indexed empty window in the test root, with no timers or linked sessions.
        fn window_fixture(core: &CoreState, id: u32) -> WindowKey {
            let orders = (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order());
            let window = Window::create(
                Size::default(),
                Size::default(),
                orders,
                Box::new(OptionStore::new(Some(OptionScope::WINDOW))),
                Default::default(),
            );
            core.with_registry_mut(|registry| {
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
            core.with_registry_mut(|registry| {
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
            crate::config::options::test_support::install_non_command_defaults(&core);
            let key = window_fixture(&core, 1);
            for mode in 0..=3 {
                for position in 0..=1 {
                    core.global_window_options()
                        .borrow_mut()
                        .set_number(b"pane-scrollbars", mode);
                    core.global_window_options()
                        .borrow_mut()
                        .set_number(b"pane-scrollbars-position", position);

                    // When
                    OptionChanges::new(&core).push(b"pane-scrollbars-position");

                    // Then
                    core.with_registry(|registry| {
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

        /// Given an indexed pane, when a user option changes, then its cached style becomes dirty.
        #[test]
        fn user_options_invalidate_pane_style() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = pane_fixture(&core, 1);
            for name in [b"window-size".as_slice(), b"aggressive-resize"] {
                core.global_window_options()
                    .borrow_mut()
                    .set_default(&core, crate::config::options::OptionDef::find(name).unwrap());
            }
            core.global_session_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"status").unwrap());
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.remove_flags(PaneFlags::STYLECHANGED);
                assert!(
                    !pane
                        .flags()
                        .contains(PaneFlags::STYLECHANGED),
                    "fixture's style was already dirty"
                );
            });

            // When
            OptionChanges::new(&core).push(b"@style-\xff");

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    pane.flags()
                        .contains(PaneFlags::STYLECHANGED),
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
            OptionChanges::new(&core).each_window(|key| {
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
            OptionChanges::new(&core).each_pane(|key| {
                visited.push(key);
                if key == first {
                    let removed = core.with_registry_mut(|registry| {
                        registry.detach_pane_index(second);
                        assert_eq!(registry.unpin_pane(second), Ok(0), "fixture's storage pin");
                        registry.remove_pane(second)
                    });
                    assert!(removed.is_some(), "second pane remains pinned");
                    drop(removed);
                }
            });
            // Then
            assert_eq!(visited, [first], "live snapshot {visited:?}");
        }
    }
}
