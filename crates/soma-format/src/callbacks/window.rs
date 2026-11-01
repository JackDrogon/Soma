use bstr::BString;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::option_choices::WindowSizePolicy;
use soma_mux::layout::custom::layout_dump;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::session::session::Session;
use soma_mux::window::flags::{WinLinkFlags, WindowFlags};
use soma_mux::window::win_link::WinLink;
use soma_mux::window::window::Window;

use crate::format_tree::{FormatTargetKind, FormatTree};
use crate::value::{bool_value, id_value, literal_value, nonempty_value, number_value};

/// Reads a target winlink's flag as decimal `0` or `1`; returns `None` without that link.
fn winlink_flag(tree: &FormatTree<'_>, flag: WinLinkFlags) -> Option<BString> {
    number_value(tree.with_winlink(|link| {
        link.flags()
            .intersects(flag)
    })? as u8)
}

/// Port of `format_cb_window_stack_index()`; produces `#{window_stack_index}` as a one-based last-used position.
/// Produces `0` outside the stack; returns `None` without a target winlink or its session.
pub(super) fn format_cb_window_stack_index(ft: &mut FormatTree<'_>) -> Option<BString> {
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
/// Comma-joins names in window winlink order, optionally keeping only links current in their sessions.
/// Returns `None` without a target winlink/window or when the joined list is empty; preserves duplicate names.
fn linked_session_names(tree: &FormatTree<'_>, active_only: bool) -> Option<BString> {
    let window = tree.with_winlink(WinLink::window_key)??;
    let mut buffer = Vec::new();
    tree.borrow()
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

/// Port of `format_cb_window_linked_sessions_list()`; produces `#{window_linked_sessions_list}` as session names.
/// Comma-joins in winlink order, without group deduplication; returns `None` without a target or nonempty list.
pub(super) fn format_cb_window_linked_sessions_list(ft: &mut FormatTree<'_>) -> Option<BString> {
    linked_session_names(ft, false)
}
/// Port of `format_cb_window_active_sessions()`; produces `#{window_active_sessions}` as current-link count.
/// Counts links active in their sessions, including grouped sessions; returns `None` without a target winlink.
pub(super) fn format_cb_window_active_sessions(ft: &mut FormatTree<'_>) -> Option<BString> {
    let window = ft.with_winlink(WinLink::window_key)??;
    let count = ft
        .borrow()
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
/// Port of `format_cb_window_active_sessions_list()`; produces `#{window_active_sessions_list}` as session names.
/// Comma-joins active links in winlink order; returns `None` without a target winlink/window or nonempty list.
pub(super) fn format_cb_window_active_sessions_list(ft: &mut FormatTree<'_>) -> Option<BString> {
    linked_session_names(ft, true)
}
/// Port of `format_cb_window_active_clients()`; produces `#{window_active_clients}` as clients viewing the window.
/// Returns `None` without a target winlink/window; no viewing clients produces `0`.
pub(super) fn format_cb_window_active_clients(ft: &mut FormatTree<'_>) -> Option<BString> {
    let window = ft.with_winlink(WinLink::window_key)??;
    let count = ft
        .borrow()
        .with_registry_and_clients(|models, clients| {
            let mut count = 0u32;
            for key in clients.client_keys() {
                if let Some(current) = clients.client_current_window(models, key)
                    && current.key() == Some(window)
                {
                    count += 1;
                }
            }
            count
        });
    number_value(count)
}
/// Port of `format_cb_window_active_clients_list()`; produces `#{window_active_clients_list}` as client names.
/// Comma-joins viewing clients in iteration order; returns `None` without a target or nonempty list.
pub(super) fn format_cb_window_active_clients_list(ft: &mut FormatTree<'_>) -> Option<BString> {
    let window = ft.with_winlink(WinLink::window_key)??;
    let mut buffer = Vec::new();
    ft.borrow()
        .with_registry_and_clients(|models, clients| {
            for key in clients.client_keys() {
                let Some(current) = clients.client_current_window(models, key) else {
                    continue;
                };
                if current.key() != Some(window) {
                    continue;
                }
                let client = clients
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
/// Port of `format_cb_window_layout()`; produces `#{window_layout}` from the saved unzoomed or current layout.
/// Honours the job client's old control-layout format; returns `None` without a window or serializable layout.
pub(super) fn format_cb_window_layout(tree: &mut FormatTree<'_>) -> Option<BString> {
    window_layout(tree, true)
}
/// Port of `format_cb_window_visible_layout()`; produces `#{window_visible_layout}` from the current zoomed layout.
/// Honours the job client's old control-layout format; returns `None` without a window or serializable layout.
pub(super) fn format_cb_window_visible_layout(tree: &mut FormatTree<'_>) -> Option<BString> {
    window_layout(tree, false)
}

/// Serializes saved/current layout using the job client's control-format preference, defaulting to the new form.
/// Returns `None` without a window/root or if serialization fails; temporary compatibility nodes are cleaned up.
fn window_layout(tree: &FormatTree<'_>, unzoomed: bool) -> Option<BString> {
    let old_format = tree
        .with_job_client(|client| {
            client
                .flags()
                .contains(ClientFlags::CONTROL)
                && !client
                    .flags()
                    .contains(ClientFlags::CONTROL_NEW_LAYOUTS)
        })
        .unwrap_or(false);
    let borrow = tree.borrow();
    let key = tree.window_key()?;
    let base = borrow
        .options(OptionOwner::Window(key))
        .number(b"pane-base-index") as u32;
    layout_dump(
        borrow
            .mux()
            .mux(),
        base,
        key,
        unzoomed,
        old_format,
    )
}
/// Port of `format_cb_window_active()`; produces `#{window_active}` as `1` for the session's current link, else `0`.
/// Returns `None` without a target winlink or its session.
pub(super) fn format_cb_window_active(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let current = tree.with_model(session, ModelRegistry::session, Session::current_key)?;
    number_value((key == current) as u8)
}
/// Port of `format_cb_window_activity_flag()`; produces `#{window_activity_flag}` as the winlink's activity bit.
/// Produces `0` or `1`; returns `None` without a target winlink.
pub(super) fn format_cb_window_activity_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    winlink_flag(tree, WinLinkFlags::ACTIVITY)
}

/// Port of `format_cb_window_bell_flag()`; produces `#{window_bell_flag}` as the winlink's bell-alert bit.
/// Produces `0` or `1`; returns `None` without a target winlink.
pub(super) fn format_cb_window_bell_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    winlink_flag(tree, WinLinkFlags::BELL)
}

/// Port of `format_cb_window_cell_height()`; produces `#{window_cell_height}` as cell height in pixels.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_cell_height(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .pixels()
                .height,
        )
    })?
}

/// Port of `format_cb_window_cell_width()`; produces `#{window_cell_width}` as cell width in pixels.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_cell_width(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .pixels()
                .width,
        )
    })?
}

/// Port of `format_cb_window_end_flag()`; produces `#{window_end_flag}` as `1` for the highest-index link, else `0`.
/// Returns `None` without a target winlink or its session.
pub(super) fn format_cb_window_end_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let last = tree.with_model(session, ModelRegistry::session, |session| {
        session
            .windows()
            .last_key_value()
            .map(|(_, key)| *key)
    })?;
    number_value((key == last) as u8)
}
/// Port of `format_cb_window_flags()`; produces `#{window_flags}` as printable flags with `#` doubled to `##`.
/// Includes valid mark and session/window state; returns `None` without a target winlink.
pub(super) fn format_cb_window_flags(tree: &mut FormatTree<'_>) -> Option<BString> {
    printable_window_flags(tree, true)
}

/// Renders winlink flags in tmux order, including the valid pane mark and optionally doubling hash characters.
/// Returns `None` without a target winlink; mark validation is completed before borrowing the registry.
fn printable_window_flags(tree: &FormatTree<'_>, escape: bool) -> Option<BString> {
    let borrow = tree.borrow();
    let marked = if borrow
        .mux()
        .mux()
        .has_valid_mark()
    {
        let marked = borrow
            .mux()
            .mux()
            .marked();
        marked.winlink_key()
    } else {
        None
    };
    tree.borrow()
        .with_registry(|registry| {
            let winlink = registry.winlink(tree.winlink_key()?)?;
            Some(literal_value(&winlink.printable_flags(registry, escape, marked)))
        })
}
/// Port of `format_cb_window_format()`; produces `#{window_format}` as `1` for a window-format context, else `0`.
/// Needs no target window; an unknown target kind still produces `0`.
pub(super) fn format_cb_window_format(tree: &mut FormatTree<'_>) -> Option<BString> {
    Some(bool_value(tree.target_kind() == FormatTargetKind::Window))
}
/// Port of `format_cb_window_height()`; produces `#{window_height}` as window height in rows.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_height(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .size()
                .height,
        )
    })?
}

/// Port of `format_cb_window_manual_height()`; produces `#{window_manual_height}` as stored manual height in rows.
/// Returns `None` without a window, or an empty value unless its inherited `window-size` policy is manual.
pub(super) fn format_cb_window_manual_height(ft: &mut FormatTree<'_>) -> Option<BString> {
    let (owner, height) = ft.with_window(|window| {
        (
            window.option_owner(),
            window
                .manual_size()
                .height,
        )
    })?;
    if WindowSizePolicy::from(
        ft.borrow()
            .options(owner)
            .number(b"window-size"),
    ) != WindowSizePolicy::Manual
    {
        return Some(literal_value(b""));
    }
    number_value(height)
}
/// Port of `format_cb_window_id()`; produces `#{window_id}` as the `@`-prefixed public window ID.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_id(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| {
        id_value(
            '@',
            window
                .id()
                .get(),
        )
    })?
}

/// Port of `format_cb_window_index()`; produces `#{window_index}` as the window's index in this session link.
/// Returns `None` without a target winlink.
pub(super) fn format_cb_window_index(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_winlink(|winlink| number_value(winlink.index()))?
}

/// Port of `format_cb_window_last_flag()`; produces `#{window_last_flag}` as `1` for the last-used link, else `0`.
/// Returns `None` without a target winlink or its session; an empty last-window stack produces `0`.
pub(super) fn format_cb_window_last_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let last = tree.with_model(session, ModelRegistry::session, Session::last_link_key)?;
    number_value((key == last) as u8)
}
/// Port of `format_cb_window_linked()`; produces `#{window_linked}` as `1` when at least two links share the window.
/// Counts links even within one session; otherwise produces `0`, or `None` without a target winlink/window.
pub(super) fn format_cb_window_linked(tree: &mut FormatTree<'_>) -> Option<BString> {
    let window = tree.with_winlink(WinLink::window_key)??;
    let linked = tree
        .borrow()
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
                    if winlink.window_key() != Some(window) {
                        continue;
                    }
                    count += 1;
                    if count == 2 {
                        return true;
                    }
                }
                session_key = registry.next_session_key(session.name());
            }
            false
        });
    Some(bool_value(linked))
}
/// Port of `format_cb_window_linked_sessions()`; produces `#{window_linked_sessions}` as a session/group count.
/// Counts each linked group once and each ungrouped session once; returns `None` without a target winlink/window.
pub(super) fn format_cb_window_linked_sessions(tree: &mut FormatTree<'_>) -> Option<BString> {
    let window = tree.with_winlink(WinLink::window_key)??;
    let count = tree
        .borrow()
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
/// Port of `format_cb_window_marked_flag()`; produces `#{window_marked_flag}` as `1` for the valid mark's winlink.
/// Otherwise produces `0`; returns `None` without a target winlink.
pub(super) fn format_cb_window_marked_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    let key = tree.with_winlink(WinLink::key)?;
    let borrow = tree.borrow();
    let marked = borrow
        .mux()
        .mux()
        .marked();
    Some(bool_value(
        borrow
            .mux()
            .mux()
            .has_valid_mark()
            && marked.winlink_key() == key,
    ))
}
/// Port of `format_cb_window_modal_pane()`; produces `#{window_modal_pane}` as the modal pane's `%`-prefixed ID.
/// Returns `None` without a target window or resolvable modal pane.
pub(super) fn format_cb_window_modal_pane(tree: &mut FormatTree<'_>) -> Option<BString> {
    let modal = tree.with_window(Window::modal_key)?;
    let id = tree.with_model(modal, ModelRegistry::pane, |pane| {
        pane.id()
            .get()
    })?;
    id_value('%', id)
}
/// Port of `format_cb_window_name()`; produces `#{window_name}` as the window's raw name bytes.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_name(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| Some(literal_value(window.name())))?
}

/// Port of `format_cb_window_panes()`; produces `#{window_panes}` as the window's pane count, including floating panes.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_panes(ft: &mut FormatTree<'_>) -> Option<BString> {
    number_value(ft.with_window(|window| {
        window
            .panes()
            .len()
    })?)
}
/// Port of `format_cb_window_raw_flags()`; produces `#{window_raw_flags}` as printable flags without hash escaping.
/// Includes valid mark and session/window state; returns `None` without a target winlink.
pub(super) fn format_cb_window_raw_flags(tree: &mut FormatTree<'_>) -> Option<BString> {
    printable_window_flags(tree, false)
}
/// Port of `format_cb_window_silence_flag()`; produces `#{window_silence_flag}` as the winlink's silence-alert bit.
/// Produces `0` or `1`; returns `None` without a target winlink.
pub(super) fn format_cb_window_silence_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    winlink_flag(tree, WinLinkFlags::SILENCE)
}

/// Port of `format_cb_window_start_flag()`; produces `#{window_start_flag}` as `1` for the lowest-index link, else `0`.
/// Returns `None` without a target winlink or its session.
pub(super) fn format_cb_window_start_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    let (session, key) = tree.with_winlink(|link| (link.session_key(), link.key()))?;
    let first = tree.with_model(session, ModelRegistry::session, |session| {
        session
            .windows()
            .first_key_value()
            .map(|(_, key)| *key)
    })?;
    number_value((key == first) as u8)
}
/// Port of `format_cb_window_width()`; produces `#{window_width}` as window width in columns.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_width(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| {
        number_value(
            window
                .size()
                .width,
        )
    })?
}

/// Port of `format_cb_window_manual_width()`; produces `#{window_manual_width}` as stored manual width in columns.
/// Returns `None` without a window, or an empty value unless its inherited `window-size` policy is manual.
pub(super) fn format_cb_window_manual_width(ft: &mut FormatTree<'_>) -> Option<BString> {
    let (owner, width) = ft.with_window(|window| {
        (
            window.option_owner(),
            window
                .manual_size()
                .width,
        )
    })?;
    if WindowSizePolicy::from(
        ft.borrow()
            .options(owner)
            .number(b"window-size"),
    ) != WindowSizePolicy::Manual
    {
        return Some(literal_value(b""));
    }
    number_value(width)
}
/// Port of `format_cb_window_zoomed_flag()`; produces `#{window_zoomed_flag}` as `1` for a zoomed window, else `0`.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_zoomed_flag(tree: &mut FormatTree<'_>) -> Option<BString> {
    tree.with_window(|window| {
        Some(bool_value(
            window
                .flags()
                .contains(WindowFlags::ZOOMED),
        ))
    })?
}

/// Port of `format_cb_window_activity()`; produces `#{window_activity}` as last activity in Unix seconds.
/// Returns `None` without a target window.
pub(super) fn format_cb_window_activity(tree: &mut FormatTree<'_>) -> Option<i64> {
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
    use crate::test_fixtures::FormatFixture;

    mod linked_values {
        use soma_kernel::geometry::Size;

        use super::super::{BString, format_cb_window_linked};
        use super::FormatFixture;
        use crate::test_fixtures::register_session_at as register_session;

        #[test]
        fn linked_counts_same_session_and_cross_session_links_but_skips_other_windows() {
            for same_session in [true, false] {
                let fixture = FormatFixture::new();
                let mux = fixture.mux();
                let first = register_session(mux, 0, b"first", 0);
                let second = register_session(mux, 1, b"second", 0);
                let window = fixture.window(Size::default());
                let unrelated = fixture.window(Size::default());
                let (window, unrelated, skipped, link) = mux.with_registry_mut(|registry| {
                    assert_eq!(registry.index_session(first), None);
                    assert_eq!(registry.index_session(second), None);
                    let skipped = registry
                        .winlinks_mut()
                        .add_winlink(first, 0)
                        .unwrap();
                    let link = registry
                        .winlinks_mut()
                        .add_winlink(first, 1)
                        .unwrap();
                    (window, unrelated, skipped, link)
                });
                soma_mux::window::windows::Windows::new(mux).bind_link(skipped, unrelated);
                let mut tree = fixture.tree();
                assert_eq!(format_cb_window_linked(&mut tree), None);
                tree.defaults_by_key(None, Some(first), Some(link), None);
                assert_eq!(format_cb_window_linked(&mut tree), None);

                soma_mux::window::windows::Windows::new(mux).bind_link(link, window);
                assert_eq!(format_cb_window_linked(&mut tree), Some(BString::from("0")));

                let owner = if same_session { first } else { second };
                let extra = mux.with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(owner, 2)
                        .unwrap()
                });
                soma_mux::window::windows::Windows::new(mux).bind_link(extra, window);
                assert_eq!(format_cb_window_linked(&mut tree), Some(BString::from("1")));
            }
        }
    }

    mod flag_values {
        use soma_kernel::geometry::Size;
        use soma_mux::window::windows::Windows;

        use super::super::{BString, WinLinkFlags};
        use super::FormatFixture;
        use crate::test_fixtures::{add_link_alerts, register_session_at as register_session};

        /// Given a zoomed window with bell and activity alerts, when expanded, then flags keep C order and escaping.
        #[test]
        fn zoom_and_alerts_preserve_printable_format_bytes() {
            use soma_mux::alerts;
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = FormatFixture::new();
            let mux = fixture.mux();
            let session = register_session(mux, 0, b"flags", 0);
            let window = fixture.window(Size {
                width: 80,
                height: 24,
            });
            Windows::new(mux).set_zoomed(window, true);
            alerts::Alerts::new(mux).queue(window, alerts::AlertFlags::BELL);
            let link = mux.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(session, 0)
                    .unwrap()
            });
            Windows::new(mux).bind_link(link, window);
            add_link_alerts(mux, link, WinLinkFlags::BELL | WinLinkFlags::ACTIVITY);
            let mut tree = fixture.tree();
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
        /// Given a single-pane layout, when its builtins repeat, then bytes and the window-owned tree survive.
        #[test]
        fn layout_callbacks_preserve_the_tree_and_repeatable_bytes() {
            use soma_kernel::pane_id::PaneId;

            use crate::callbacks::window::{BString, format_cb_window_layout, format_cb_window_visible_layout};
            use crate::test_fixtures::{self, FormatFixture};

            // Given
            let fixture = FormatFixture::new();
            test_fixtures::install_non_command_defaults(
                fixture
                    .mux()
                    .globals(),
            );
            let pane = fixture.linked_pane();
            let window = fixture
                .mux()
                .with_registry_mut(|registry| {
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
                    window.set_active(None);
                    key
                });
            let mut tree = fixture.tree();
            tree.defaults_by_key(None, None, None, Some(pane));
            // When / Then
            let expected = BString::from(
                b"{\"V\":2,\"L\":{\"t\":\"p\",\"w\":80,\"h\":24,\"x\":0,\"y\":0,\"i\":0,\"I\":\"%0\"}}",
            );
            assert_eq!(format_cb_window_layout(&mut tree), Some(expected.clone()));
            assert_eq!(format_cb_window_visible_layout(&mut tree), Some(expected.clone()));
            // Re-read the serialized root after both callbacks: its %0 identity must still resolve to this pane.
            assert_eq!(format_cb_window_layout(&mut tree), Some(expected));
            fixture
                .mux()
                .with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    let root = window
                        .layout_root()
                        .unwrap();
                    assert_eq!(registry.pane_key_by_id(PaneId::new(0)), Some(pane));
                    assert_eq!(
                        registry
                            .pane(pane)
                            .unwrap()
                            .layout_cell(),
                        Some(root)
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
