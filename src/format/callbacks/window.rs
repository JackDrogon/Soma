use super::*;
use crate::mux::resize::WindowSizePolicy;
use crate::mux::window::{WinLinkFlags, WindowFlags};

fn winlink_flag(tree: &FormatTree, flag: WinLinkFlags) -> Option<BString> {
    number_value(tree.with_winlink(|link| {
        link.flags()
            .intersects(flag)
    })? as u8)
}

pub(super) fn format_cb_window_stack_index(ft: &mut FormatTree) -> Option<BString> {
    let (session, key) = ft.with_winlink(|link| (link.session_key(), link.key()))?;
    let index = ft.with_model(session, ModelRegistry::session, |session| {
        match session
            .last_windows()
            .iter()
            .position(|last| Some(*last) == key)
        {
            Some(index) => index + 1,
            None => 0,
        }
    })?;
    number_value(index)
}
fn linked_session_names(tree: &FormatTree, active_only: bool) -> Option<BString> {
    let window = tree.with_winlink(WinLink::window_key)??;
    let mut buffer = Vec::new();
    tree.core()
        .with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("linked window disappeared");
            for &key in window.winlinks() {
                let link = registry
                    .winlink(key)
                    .expect("window link disappeared");
                let session = registry
                    .session(
                        link.session_key()
                            .expect("registered winlink has a session"),
                    )
                    .expect("link owner disappeared");
                if active_only && session.current_key() != Some(key) {
                    continue;
                }
                if !buffer.is_empty() {
                    buffer.push(b',');
                }
                buffer.extend_from_slice(session.name());
            }
        });
    nonempty_value(&buffer)
}

pub(super) fn format_cb_window_linked_sessions_list(ft: &mut FormatTree) -> Option<BString> {
    linked_session_names(ft, false)
}
pub(super) fn format_cb_window_active_sessions(ft: &mut FormatTree) -> Option<BString> {
    let window = ft.with_winlink(WinLink::window_key)??;
    let count = ft
        .core()
        .with_registry(|registry| {
            let window = registry
                .window(window)
                .expect("linked window disappeared");
            let mut count = 0u32;
            for &key in window.winlinks() {
                let link = registry
                    .winlink(key)
                    .expect("window link disappeared");
                let session = registry
                    .session(
                        link.session_key()
                            .expect("registered winlink has a session"),
                    )
                    .expect("link owner disappeared");
                if session.current_key() == Some(key) {
                    count += 1;
                }
            }
            count
        });
    number_value(count)
}
pub(super) fn format_cb_window_active_sessions_list(ft: &mut FormatTree) -> Option<BString> {
    linked_session_names(ft, true)
}
pub(super) fn format_cb_window_active_clients(ft: &mut FormatTree) -> Option<BString> {
    let window = ft.with_winlink(WinLink::window_key)??;
    let count = ft
        .core()
        .with_registry(|registry| {
            let mut count = 0u32;
            for key in registry.client_keys() {
                if let Some(current) = registry.client_current_window(key)
                    && current.key() == Some(window)
                {
                    count += 1;
                }
            }
            count
        });
    number_value(count)
}
pub(super) fn format_cb_window_active_clients_list(ft: &mut FormatTree) -> Option<BString> {
    let window = ft.with_winlink(WinLink::window_key)??;
    let mut buffer = Vec::new();
    ft.core()
        .with_registry(|registry| {
            for key in registry.client_keys() {
                let Some(current) = registry.client_current_window(key) else {
                    continue;
                };
                if current.key() != Some(window) {
                    continue;
                }
                let client = registry
                    .client(key)
                    .expect("active client disappeared");
                if !buffer.is_empty() {
                    buffer.push(b',');
                }
                buffer.extend_from_slice(client.name());
            }
        });
    nonempty_value(&buffer)
}
pub(super) fn format_cb_window_layout(tree: &mut FormatTree) -> Option<BString> {
    window_layout(tree, true)
}
pub(super) fn format_cb_window_visible_layout(tree: &mut FormatTree) -> Option<BString> {
    window_layout(tree, false)
}

fn window_layout(tree: &FormatTree, unzoomed: bool) -> Option<BString> {
    let old_format = tree
        .with_model(tree.job_client_key(), ModelRegistry::client, |client| {
            client
                .flags()
                .contains(crate::app::server_client::ClientFlags::CONTROL)
                && !client
                    .flags()
                    .contains(crate::app::server_client::ClientFlags::CONTROL_NEW_LAYOUTS)
        })
        .unwrap_or(false);
    let core = tree.core();
    let key = tree.window_key()?;
    layout_dump(core, key, unzoomed, old_format)
}
pub(super) fn format_cb_window_active(tree: &mut FormatTree) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let current = tree.with_model(session, ModelRegistry::session, Session::current_key)?;
    number_value((key == current) as u8)
}
pub(super) fn format_cb_window_activity_flag(tree: &mut FormatTree) -> Option<BString> {
    winlink_flag(tree, WinLinkFlags::ACTIVITY)
}

pub(super) fn format_cb_window_bell_flag(tree: &mut FormatTree) -> Option<BString> {
    winlink_flag(tree, WinLinkFlags::BELL)
}

pub(super) fn format_cb_window_cell_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .pixels()
                .height,
        )
    })?
}

pub(super) fn format_cb_window_cell_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .pixels()
                .width,
        )
    })?
}

pub(super) fn format_cb_window_end_flag(tree: &mut FormatTree) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let last = tree.with_model(session, ModelRegistry::session, |session| {
        session
            .windows()
            .last_key_value()
            .map(|(_, key)| *key)
    })?;
    number_value((key == last) as u8)
}
pub(super) fn format_cb_window_flags(tree: &mut FormatTree) -> Option<BString> {
    printable_window_flags(tree, true)
}

fn printable_window_flags(tree: &FormatTree, escape: bool) -> Option<BString> {
    let marked = if ServerActions::new(tree.core()).has_valid_mark() {
        let marked = tree
            .core()
            .server_state()
            .marked_pane();
        marked.winlink_key()
    } else {
        None
    };
    tree.core()
        .with_registry(|registry| {
            let winlink = registry.winlink(tree.winlink_key()?)?;
            Some(literal_value(&winlink.printable_flags(registry, escape, marked)))
        })
}
pub(super) fn format_cb_window_format(tree: &mut FormatTree) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::Window))
}
pub(super) fn format_cb_window_height(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .size()
                .height,
        )
    })?
}

pub(super) fn format_cb_window_manual_height(ft: &mut FormatTree) -> Option<BString> {
    let (owner, height) = ft.with_window(|window| {
        (
            window.option_owner(),
            window
                .manual_size()
                .height,
        )
    })?;
    if WindowSizePolicy::from(option_number(ft.core(), owner, b"window-size")) != WindowSizePolicy::Manual {
        return Some(literal_value(b""));
    }
    number_value(height)
}
pub(super) fn format_cb_window_id(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| {
        id_value(
            '@',
            window
                .id()
                .get(),
        )
    })?
}

pub(super) fn format_cb_window_index(tree: &mut FormatTree) -> Option<BString> {
    tree.with_winlink(|winlink| number_value(winlink.index()))?
}

pub(super) fn format_cb_window_last_flag(tree: &mut FormatTree) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let last = tree.with_model(session, ModelRegistry::session, Session::last_link_key)?;
    number_value((key == last) as u8)
}
pub(super) fn format_cb_window_linked(tree: &mut FormatTree) -> Option<BString> {
    let window = tree.with_winlink(WinLink::window_key)??;
    let linked = tree
        .core()
        .with_registry(|registry| {
            let mut count = 0;
            let mut session_key = registry.first_session_key();
            while let Some(key) = session_key {
                let session = registry
                    .session(key)
                    .expect("indexed session disappeared");
                for key in session.winlink_keys() {
                    let winlink = registry
                        .winlink(key)
                        .expect("session link disappeared");
                    if winlink.window_key() == Some(window) {
                        count += 1;
                        if count == 2 {
                            return true;
                        }
                    }
                }
                session_key = registry.next_session_key(session.name());
            }
            false
        });
    Some(bool_value(linked))
}
pub(super) fn format_cb_window_linked_sessions(tree: &mut FormatTree) -> Option<BString> {
    let window = tree.with_winlink(WinLink::window_key)??;
    let count = tree
        .core()
        .with_registry(|registry| {
            let sessions = registry.session_records();
            let mut count = 0u32;
            let mut group_key = registry.first_group();
            while let Some(key) = group_key {
                let group = registry
                    .group(key)
                    .expect("indexed group disappeared");
                let session = group
                    .session_keys()
                    .next()
                    .expect("session group is nonempty");
                count += u32::from(sessions.has_window(session, window));
                group_key = registry.next_group(group.name());
            }
            let mut session_key = registry.first_session_key();
            while let Some(key) = session_key {
                let session = registry
                    .session(key)
                    .expect("indexed session disappeared");
                if sessions
                    .group_for(key)
                    .is_none()
                {
                    count += u32::from(sessions.has_window(key, window));
                }
                session_key = registry.next_session_key(session.name());
            }
            count
        });
    number_value(count)
}
pub(super) fn format_cb_window_marked_flag(tree: &mut FormatTree) -> Option<BString> {
    let key = tree.with_winlink(WinLink::key)?;
    let marked = tree
        .core()
        .server_state()
        .marked_pane();
    Some(bool_value(ServerActions::new(tree.core()).has_valid_mark() && marked.winlink_key() == key))
}
pub(super) fn format_cb_window_modal_pane(tree: &mut FormatTree) -> Option<BString> {
    let modal = tree.with_window(Window::modal_key)?;
    let id = tree.with_model(modal, ModelRegistry::pane, |pane| {
        pane.id()
            .get()
    })?;
    id_value('%', id)
}
pub(super) fn format_cb_window_name(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| Some(literal_value(window.name())))?
}

pub(super) fn format_cb_window_panes(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_window(|window| {
        window
            .panes()
            .len()
    })?)
}
pub(super) fn format_cb_window_raw_flags(tree: &mut FormatTree) -> Option<BString> {
    printable_window_flags(tree, false)
}
pub(super) fn format_cb_window_silence_flag(tree: &mut FormatTree) -> Option<BString> {
    winlink_flag(tree, WinLinkFlags::SILENCE)
}

pub(super) fn format_cb_window_start_flag(tree: &mut FormatTree) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let first = tree.with_model(session, ModelRegistry::session, |session| {
        session
            .windows()
            .first_key_value()
            .map(|(_, key)| *key)
    })?;
    number_value((key == first) as u8)
}
pub(super) fn format_cb_window_width(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .size()
                .width,
        )
    })?
}

pub(super) fn format_cb_window_manual_width(ft: &mut FormatTree) -> Option<BString> {
    let (owner, width) = ft.with_window(|window| {
        (
            window.option_owner(),
            window
                .manual_size()
                .width,
        )
    })?;
    if WindowSizePolicy::from(option_number(ft.core(), owner, b"window-size")) != WindowSizePolicy::Manual {
        return Some(literal_value(b""));
    }
    number_value(width)
}
pub(super) fn format_cb_window_zoomed_flag(tree: &mut FormatTree) -> Option<BString> {
    tree.with_window(|window| {
        Some(bool_value(
            window
                .flags()
                .contains(WindowFlags::ZOOMED),
        ))
    })?
}

pub(super) fn format_cb_window_activity(tree: &mut FormatTree) -> Option<i64> {
    tree.with_window(|window| {
        Some(
            window
                .activity_time()
                .as_second(),
        )
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    mod flag_values {
        use super::*;

        /// Given a zoomed window with bell and activity alerts, when expanded, then flags keep C order and escaping.
        #[test]
        fn zoom_and_alerts_preserve_printable_format_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"flags", 0);
            let mut window = crate::mux::window::test_support::window(
                &core,
                crate::geometry::Size {
                    width: 80,
                    height: 24,
                },
            );
            window.set_zoomed(true);
            window.add_alerts(crate::mux::alerts::AlertFlags::BELL);
            let (window, link) = core.with_registry_mut(|registry| {
                let window = registry
                    .window_registry_mut()
                    .create_window(Box::new(window));
                let link = registry
                    .winlinks_mut()
                    .add_winlink(session, 0)
                    .unwrap();
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .add_alerts(WinLinkFlags::BELL | WinLinkFlags::ACTIVITY);
                (window, link)
            });
            core.windows()
                .set_link_window(link, window);
            let mut tree = crate::format::test_support::tree(&core);
            tree.defaults_by_key(None, Some(session), Some(link), None);

            // When / Then
            assert_eq!(
                tree.expand(b"#{window_flags}|#{window_raw_flags}|#{window_bell_flag}|#{window_zoomed_flag}"),
                BString::from("##!Z|#!Z|1|1"),
                "printable and raw flags"
            );
        }
    }

    mod layout_values {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a single-pane layout, when its builtins repeat, then bytes and the window-owned tree survive.
        #[test]
        fn layout_callbacks_preserve_the_tree_and_repeatable_bytes() {
            // Given
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let window = core.with_registry_mut(|registry| {
                let key = registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let window = registry
                    .window_mut(key)
                    .unwrap();
                let root = window
                    .layout_root()
                    .unwrap();
                window
                    .layout_mut()
                    .set_size(root, 80, 24, 0, 0);
                key
            });
            let mut tree = crate::format::test_support::tree(core);
            tree.defaults_by_key(None, None, None, Some(pane));
            // When / Then
            let expected = BString::from(
                b"{\"V\":2,\"L\":{\"t\":\"p\",\"w\":80,\"h\":24,\"x\":0,\"y\":0,\"i\":0,\"I\":\"%0\"}}",
            );
            assert_eq!(format_cb_window_layout(&mut tree), Some(expected.clone()));
            assert_eq!(format_cb_window_visible_layout(&mut tree), Some(expected));
            core.with_registry(|registry| {
                let window = registry
                    .window(window)
                    .unwrap();
                let root = window
                    .layout_root()
                    .unwrap();
                assert_eq!(
                    window
                        .layout()
                        .pane_key(root),
                    Some(pane)
                );
                assert_eq!(
                    window
                        .layout()
                        .geometry(root)
                        .sx,
                    80
                );
            });
        }
    }
}
