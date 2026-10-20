use crate::kernel::model_key::{PaneKey, SessionKey};
use crate::kernel::sort::SortCriteria;
use crate::kernel::target::ResolvedTarget;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::osdep_linux::osdep_get_name;
use crate::ui::UiBorrow;
use crate::ui::mode::ModeBorrow;
use crate::ui::mode::list::{LinkSwap, literal_matches};
use crate::ui::sort::sort_would_window_tree_swap;
use bstr::{BStr, BString};
use std::ffi::CString;

/// Row category and initial selection/expansion depth, mirroring `enum window_tree_type`.
/// `None` disables initial-target selection after the first build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowTreeItemKind {
    None,
    Session,
    Window,
    Pane,
}

/// Copyable choose-tree target identity, mirroring `struct window_tree_itemdata`.
/// Does not pin model objects. Window rows resolve by session-local index so a
/// replacement at that index remains selectable; pane rows also validate window membership.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct WindowTreeItem {
    pub r#type: WindowTreeItemKind,
    pub session: SessionKey,
    /// Session-local window index; `None` resolves the session's current window.
    pub winlink: Option<i32>,
    pub pane: Option<PaneKey>,
}

impl WindowTreeItem {
    /// Resolves a live session, its current/stored-index window, and a valid member or active pane.
    /// Port of `window_tree_pull_item()`; returns `None` for removed sessions, missing
    /// links/windows, or a stored pane no longer in that window. The result owns only keys.
    pub fn resolve(&self, input: ModeBorrow<'_>) -> Option<ResolvedTarget> {
        let registry = input
            .mux()
            .borrow_registry();
        let session = registry.session(self.session)?;
        if !registry
            .session_records()
            .is_alive(self.session)
        {
            return None;
        }
        // Window rows follow the index even if commands replaced its winlink.
        let link_key = match self.winlink {
            Some(index) => session.winlink_at_index(index)?,
            None => session.current_key()?,
        };
        let link = registry.winlink(link_key)?;
        let window = registry.window_storage(link.window_key()?)?;
        let pane_key = match self.pane {
            Some(key)
                if window
                    .pane_keys()
                    .any(|candidate| candidate == key) =>
            {
                Some(key)
            }
            Some(_) => return None,
            None => window.active_key(),
        };
        Some(ResolvedTarget {
            session: session.key(),
            winlink: link.key(),
            window: window.key(),
            pane: pane_key
                .and_then(|key| registry.pane(key))
                .and_then(|pane| pane.key()),
            index: Some(link.index()),
        })
    }

    /// Matches a session/window name or a pane's OS-reported foreground process name.
    /// Port of `window_tree_search()`; names/pattern use C-string prefixes with optional
    /// ASCII folding. Missing targets, unavailable/empty process names and `None` rows do not match.
    pub(super) fn search(&self, ui: UiBorrow<'_>, pattern: &[u8], ignore_case: bool) -> bool {
        let Some(target) = ui.with_mode(|input| self.resolve(input)) else {
            return false;
        };
        let pattern = c_string_bytes(pattern);
        let matches = |name: &[u8]| literal_matches(c_string_bytes(name), pattern, ignore_case);
        match self.r#type {
            WindowTreeItemKind::None => false,
            WindowTreeItemKind::Session => ui
                .mux()
                .with_registry(|registry| {
                    registry
                        .session(self.session)
                        .is_some_and(|session| matches(session.name()))
                }),
            WindowTreeItemKind::Window => ui
                .mux()
                .with_registry(|registry| {
                    target
                        .window
                        .and_then(|key| registry.window(key))
                        .is_some_and(|window| matches(window.name()))
                }),
            WindowTreeItemKind::Pane => {
                let name = ui
                    .mux()
                    .with_registry_and_pane_process(|registry, processes| {
                        let key = target.pane?;
                        registry.pane(key)?;
                        let tty = processes
                            .get(key)
                            .map(|record| {
                                record
                                    .process()
                                    .tty()
                            })
                            .unwrap_or(BStr::new(b""));
                        // No callback runs during this OS query, so the borrowed PTY remains live.
                        let descriptor = processes
                            .get(key)
                            .and_then(|record| {
                                record
                                    .io()
                                    .descriptor()
                            });
                        osdep_get_name(descriptor, tty)
                    });
                let Some(name) = name else { return false };
                !name.is_empty() && matches(&name)
            }
        }
    }

    /// Clears the output target, resolves this row, and constructs its exact session/window/pane selector.
    /// Port of `window_tree_get_target()`; missing targets or `None` rows return `None`
    /// with the output left cleared. Success assigns the resolved target only after selector construction.
    pub fn target(&self, input: ModeBorrow<'_>, target_state: &mut ResolvedTarget) -> Option<CString> {
        *target_state = ResolvedTarget {
            index: None,
            ..ResolvedTarget::ZEROED
        };
        let target = self.resolve(input)?;
        let (name, id) = {
            let registry = input
                .mux()
                .borrow_registry();
            let session = registry.session(self.session)?;
            let id = target
                .pane
                .and_then(|key| registry.pane(key))
                .map(|pane| {
                    pane.id()
                        .get()
                });
            (BString::from(session.name()), id)
        };
        let index = target
            .index
            .expect("resolved rows carry their link index");
        let value = match self.r#type {
            WindowTreeItemKind::Session => build_c_string(|value| {
                value.bytes(b"=");
                value.bytes(&name);
                value.bytes(b":");
            }),
            WindowTreeItemKind::Window => build_c_string(|value| {
                value.bytes(b"=");
                value.bytes(&name);
                write!(value, ":{index}.");
            }),
            WindowTreeItemKind::Pane => {
                let id = id?;
                build_c_string(|value| {
                    value.bytes(b"=");
                    value.bytes(&name);
                    write!(value, ":{index}.%{id}");
                })
            }
            WindowTreeItemKind::None => return None,
        };
        *target_state = target;
        Some(value)
    }

    /// Approves swapping resolved window rows within one session only when the current sort permits it.
    /// Validation half of `window_tree_swap()`; `None` means incompatible/missing rows, different
    /// sessions or sort refusal. The input controller executes the returned exchange.
    pub(super) fn swap_links(
        &self,
        ui: UiBorrow<'_>,
        other: &Self,
        sort_crit: &SortCriteria,
    ) -> Option<LinkSwap> {
        if self.r#type != other.r#type || self.r#type != WindowTreeItemKind::Window {
            return None;
        }
        let current = ui
            .with_mode(|input| self.resolve(input))
            .unwrap_or(ResolvedTarget::ZEROED);
        let other_target = ui
            .with_mode(|input| other.resolve(input))
            .unwrap_or(ResolvedTarget::ZEROED);
        let (Some(session), Some(current_link), Some(other_session), Some(other_link)) =
            (current.session, current.winlink, other_target.session, other_target.winlink)
        else {
            return None;
        };
        if session != other_session {
            return None;
        }
        if sort_would_window_tree_swap(
            ui.mux()
                .mux(),
            sort_crit,
            current_link,
            other_link,
        ) != 0
        {
            return None;
        }
        Some(LinkSwap {
            session,
            current: current_link,
            other: other_link,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{registered_session, registered_window};
    use super::{WindowTreeItem, WindowTreeItemKind};

    mod selection {
        use super::super::super::window_tree_mode_state::WINDOW_TREE_ORDER_SEQUENCE;
        use super::{WindowTreeItem, WindowTreeItemKind};
        use crate::kernel::sort::{SortCriteria, SortOrder};

        /// Given non-window or missing rows, when swapping, then no swap is reported.
        #[test]
        fn unavailable_rows_do_not_swap() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = super::registered_session(&core, b"tree-swap");
            let sort = SortCriteria::new(SortOrder::SORT_INDEX, 0, &WINDOW_TREE_ORDER_SEQUENCE);
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Session,
                session,
                winlink: None,
                pane: None,
            };
            // When / Then
            assert_eq!(row.swap_links(core.ui_borrow(), &row, &sort), None);
            let missing = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                winlink: Some(99),
                ..row
            };
            assert_eq!(row.swap_links(core.ui_borrow(), &missing, &sort), None);
            assert_eq!(missing.swap_links(core.ui_borrow(), &missing, &sort), None);
        }

        /// Given a window row whose index vanished, when killed, then the remaining window is untouched.
        #[test]
        fn missing_window_indices_do_not_kill_another_window() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = super::registered_session(&core, b"tree-kill");
            let window = super::registered_window(&core);
            crate::server::session_links::attach(core.server_borrow(), session, window, 3).unwrap();
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                session,
                winlink: Some(8),
                pane: None,
            };
            // When
            crate::command::interaction::mode::tree::window_tree_kill_each(core.command_borrow(), &row);
            // Then
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window(window)
                            .is_some()
                    })
            );
            assert!(
                core.ui_borrow()
                    .with_mode(|input| row.resolve(input))
                    .is_none()
            );
        }

        /// Given a window row, when its index is reused for another window, then selection follows the index.
        #[test]
        fn window_rows_resolve_the_window_currently_at_the_saved_index() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let session_key = super::registered_session(&core, b"tree");
            let windows = [0, 1].map(|_| super::registered_window(&core));
            let links = [3, 8].map(|index| {
                crate::server::session_links::attach(
                    core.server_borrow(),
                    session_key,
                    windows[usize::from(index == 8)],
                    index,
                )
                .unwrap()
            });
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                session: session_key,
                winlink: Some(3),
                pane: None,
            };
            assert_eq!(
                ui.with_mode(|input| row.resolve(input))
                    .unwrap()
                    .window,
                Some(windows[0]),
                "initial window"
            );

            // When
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .swap_link_windows(links[0], links[1])
                });

            // Then
            let selected = ui
                .with_mode(|input| row.resolve(input))
                .unwrap();
            assert_eq!(selected.window, Some(windows[1]), "saved index must not pin the former window");
            assert_eq!(selected.index, Some(3), "row index must stay fixed");
        }

        /// Given a resolved row, selectors publish its snapshot only on success and clear failures.
        #[test]
        fn target_selectors_preserve_snapshots_and_clear_failed_rows() {
            use crate::command::target::{FindFlags, FindState};
            use crate::kernel::target::ResolvedTarget;

            let core = crate::app::core::test_support::test_core();
            let ui = core.ui_borrow();
            let session = super::registered_session(&core, b"tree-target");
            let window = super::registered_window(&core);
            crate::server::session_links::attach(core.server_borrow(), session, window, 3).unwrap();
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Window,
                session,
                winlink: Some(3),
                pane: None,
            };
            let resolved = ui
                .with_mode(|input| row.resolve(input))
                .unwrap();
            let mut target = ResolvedTarget::ZEROED;
            assert_eq!(
                ui.with_mode(|input| row.target(input, &mut target))
                    .unwrap()
                    .as_bytes(),
                b"=tree-target:3."
            );
            assert_eq!(target, resolved);

            let mut cleared = FindState::default();
            cleared.clear(FindFlags::empty());
            for failed in [
                WindowTreeItem {
                    winlink: Some(99),
                    ..row
                },
                WindowTreeItem {
                    r#type: WindowTreeItemKind::None,
                    ..row
                },
            ] {
                target = resolved;
                assert!(
                    ui.with_mode(|input| failed.target(input, &mut target))
                        .is_none()
                );
                assert_eq!(target, cleared.snapshot());
            }
        }
    }

    mod searching {
        use super::{WindowTreeItem, WindowTreeItemKind};
        use bstr::ByteSlice;

        /// Given a session name containing non-UTF-8 bytes, when searched, then ASCII case folding is optional.
        #[test]
        fn session_search_preserves_bytes_and_case_choice() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session_key = super::registered_session(&core, b"Tree\xff");
            let window_key = super::registered_window(&core);
            let link =
                crate::server::session_links::attach(core.server_borrow(), session_key, window_key, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session_key)
                        .unwrap()
                        .set_current_key(Some(link))
                });
            let row = WindowTreeItem {
                r#type: WindowTreeItemKind::Session,
                session: session_key,
                winlink: None,
                pane: None,
            };
            // When / Then
            for (pattern, icase, expected) in [
                (b"tree\xff".as_slice(), 0, 0),
                (b"tree\xff".as_slice(), 1, 1),
                (b"".as_slice(), 0, 1),
                (b"Tree\xff".as_slice(), 0, 1),
                (b"Tree\xff\0ignored".as_slice(), 0, 1),
                (b"missing".as_slice(), 1, 0),
            ] {
                let found = i32::from(row.search(core.ui_borrow(), pattern.as_bstr(), icase != 0));
                assert_eq!(found, expected, "pattern: {pattern:?}, ignore case {icase}");
            }
        }
    }
}
