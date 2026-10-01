use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_client::dispatch_client_tty_output;
use crate::app::server_client::{server_client_set_key_table, server_client_update_theme_colours};
use crate::app::server_sessions::ServerSessions;
use crate::config::options::{OptionName, OptionOwner};
use crate::mux::alerts::alerts_reset_all;
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WindowKey};
use crate::mux::resize::recalculate_sizes;
use crate::mux::window::{PaneFlags, window_pane_default_cursor, window_pane_scrollbar_hide};
use crate::platform::bytes::c_string_bytes;
use crate::terminal::input::input_set_buffer_size;
use crate::terminal::style::pane_scrollbar_style;
use crate::terminal::tty::{TtyFlags, TtyOutputCommand};
use crate::terminal::tty_keys::tty_keys_build;
use crate::terminal::utf8::utf8_update_width_cache;
use crate::ui::screen_redraw::redraw_invalidate_all_scenes;
use crate::ui::status::{status_timer_start_all, status_update_cache};
use crate::ui::window_border::window_set_fill_cells;

/// Calls `visit` for every client, in server order.
fn each_client(core: &CoreState, mut visit: impl FnMut(ClientKey)) {
    let clients = core.with_registry(|registry| registry.client_keys());
    for key in clients {
        if core.with_registry(|registry| {
            registry
                .active_client(key)
                .is_some()
        }) {
            visit(key);
        }
    }
}

/// Calls `visit` for every window.
fn each_window(core: &CoreState, mut visit: impl FnMut(WindowKey)) {
    let windows = core.with_registry(|registry| {
        let mut windows = Vec::new();
        let mut next = registry.first_window_key();
        while let Some(key) = next {
            let window = registry
                .window_storage(key)
                .expect("indexed window disappeared");
            windows.push(key);
            next = registry.next_window_key(window.id);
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

/// Calls `visit` for every pane.
fn each_pane(core: &CoreState, mut visit: impl FnMut(PaneKey)) {
    let panes = core.with_registry(|registry| {
        let mut panes = Vec::new();
        let mut next = registry.first_pane_key();
        while let Some(key) = next {
            let pane = registry
                .pane(key)
                .expect("indexed pane disappeared");
            panes.push(key);
            next = registry.next_pane_key(pane.id);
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

/// Calls `visit` for every session.
fn each_session(core: &CoreState, mut visit: impl FnMut(SessionKey)) {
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

    /// Applies the name up to its first NUL, then redraws every attached client.
    pub(crate) fn push(&self, name: &[u8]) {
        let core = self.core;
        let option = c_string_bytes(name);
        crate::log_debug!("options_push_changes: {}", LogBytes(option));
        if option == b"theme" || option.starts_with(b"dark-theme-") || option.starts_with(b"light-theme-") {
            each_client(core, |key| {
                server_client_update_theme_colours(core, Some(key));
                let opened = core.with_registry(|registry| {
                    registry
                        .client(key)
                        .expect("theme client disappeared")
                        .tty
                        .flags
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
            each_window(core, |key| {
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
                            pane.flags
                                .insert(PaneFlags::CHANGED);
                        }
                    });
                }
            });
        }
        if matches!(option, b"cursor-colour" | b"cursor-style") {
            each_pane(core, |key| window_pane_default_cursor(core, key));
        }
        if option == b"fill-character" {
            each_window(core, |key| window_set_fill_cells(core, key));
        }
        if option == b"key-table" {
            each_client(core, |key| server_client_set_key_table(core, key, None));
        }
        if option == b"user-keys" {
            each_client(core, |key| {
                core.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("key table client disappeared");
                    if client
                        .tty
                        .flags
                        .contains(TtyFlags::OPENED)
                    {
                        tty_keys_build(core, &mut client.tty);
                    }
                });
            });
        }
        if option == b"status" || option == b"status-interval" {
            status_timer_start_all(core);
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
            redraw_invalidate_all_scenes(core);
        }
        if option == b"monitor-silence" {
            alerts_reset_all(core);
        }
        if option == b"window-style" || option == b"window-active-style" {
            each_pane(core, |key| {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .expect("styled pane disappeared")
                        .flags
                        .insert(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
                })
            });
        }
        if OptionName::is_user(option) {
            each_pane(core, |key| {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .expect("styled pane disappeared")
                        .flags
                        .insert(PaneFlags::STYLECHANGED);
                })
            });
        }
        if option == b"pane-colours" {
            each_pane(core, |key| {
                // Option-table reads cannot invoke callbacks; the palette is restored before any effects.
                let mut palette = core.with_registry_mut(|registry| {
                    std::mem::take(
                        &mut registry
                            .pane_mut(key)
                            .expect("palette pane disappeared")
                            .palette,
                    )
                });
                palette.update_from_options(core, OptionOwner::Pane(key));
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .expect("palette pane disappeared")
                        .palette = palette;
                });
            });
        }
        if matches!(option, b"pane-border-status" | b"pane-scrollbars" | b"pane-scrollbars-position") {
            each_window(core, |key| {
                // C narrows these long long options to the window's int fields.
                let options = core.options(OptionOwner::Window(key));
                let scrollbar = options.number(b"pane-scrollbars") as i32;
                let position = options.number(b"pane-scrollbars-position") as i32;
                core.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(key)
                        .expect("scrollbar window disappeared");
                    window.sb = scrollbar;
                    window.sb_pos = position;
                });
                layout_fix_panes(core, key, None);
            });
        }
        if option == b"pane-scrollbars" {
            each_pane(core, |key| window_pane_scrollbar_hide(core, key));
        }
        if option == b"pane-scrollbars-style" {
            each_pane(core, |key| {
                let style = pane_scrollbar_style(core, OptionOwner::Pane(key));
                core.with_registry_mut(|registry| {
                    if let Some(pane) = registry.pane_mut(key) {
                        pane.scrollbar_style = style;
                    }
                });
            });
            each_window(core, |key| layout_fix_panes(core, key, None));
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
            each_session(core, |key| {
                core.sessions()
                    .update_history(key)
            });
        }
        each_session(core, |key| status_update_cache(core, key));
        recalculate_sizes(core);
        each_client(core, |key| {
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
    use crate::mux::window::{Pane, window_empty};
    use crate::mux::{PaneId, WindowId};

    mod iteration {
        use super::*;

        /// Given active clients, when a callback detaches a later client and accepts another,
        /// then only still-active keys from the original accept-order snapshot are visited.
        #[test]
        fn clients_recheck_activity_and_exclude_callback_accepts() {
            // Given
            let core = crate::app::core::test_core();
            let clients = core.with_registry_mut(|registry| {
                (0..3)
                    .map(|_| {
                        registry
                            .try_insert_client(Box::new(crate::app::server_client::Client::empty()))
                            .unwrap_or_else(|_| panic!("client fixture"))
                    })
                    .collect::<Vec<_>>()
            });
            let mut visited = Vec::new();

            // When
            each_client(&core, |key| {
                visited.push(key);
                if key == clients[0] {
                    core.with_registry_mut(|registry| {
                        assert!(registry.detach_client(clients[1]), "second client remains active");
                        let _ = registry
                            .try_insert_client(Box::new(crate::app::server_client::Client::empty()))
                            .unwrap_or_else(|_| panic!("callback client fixture"));
                    });
                }
            });

            // Then
            assert_eq!(visited, [clients[0], clients[2]], "live accept-order snapshot {visited:?}");
        }

        /// An indexed empty window in the test root, with no timers or linked sessions.
        fn window_fixture(core: &CoreState, id: u32) -> WindowKey {
            core.with_registry_mut(|registry| {
                let mut window = Box::new(window_empty());
                window.model = Some(core.handle());
                window.id = WindowId::new(id);
                let key = registry
                    .try_insert_window(window)
                    .unwrap_or_else(|_| panic!("window fixture"));
                registry
                    .window_mut(key)
                    .unwrap()
                    .key = Some(key);
                assert_eq!(registry.index_window(key), None);
                key
            })
        }

        /// An indexed pane whose storage is owned exclusively by this test root.
        fn pane_fixture(core: &CoreState, id: u32) -> PaneKey {
            core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                pane.id = PaneId::new(id);
                let key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane fixture"));
                registry
                    .pane_mut(key)
                    .unwrap()
                    .key = Some(key);
                assert_eq!(registry.index_pane(key), None);
                key
            })
        }

        /// Given an indexed pane, when a user option changes, then its cached style becomes dirty.
        #[test]
        fn user_options_invalidate_pane_style() {
            // Given
            let core = crate::app::core::test_core();
            let key = pane_fixture(&core, 1);

            // When
            OptionChanges::new(&core).push(b"@style-\xff");

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(key)
                    .unwrap();
                assert!(
                    pane.flags
                        .contains(PaneFlags::STYLECHANGED),
                    "user option did not invalidate style"
                );
            });
        }

        /// Given out-of-order windows, when a callback adds a window, then only the ordered snapshot is visited.
        #[test]
        fn windows_keep_id_order_and_exclude_callback_insertions() {
            // Given
            let core = crate::app::core::test_core();
            let second = window_fixture(&core, 2);
            let first = window_fixture(&core, 1);
            let mut visited = Vec::new();
            // When
            each_window(&core, |key| {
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
            let core = crate::app::core::test_core();
            let second = pane_fixture(&core, 2);
            let first = pane_fixture(&core, 1);
            let mut visited = Vec::new();
            // When
            each_pane(&core, |key| {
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
