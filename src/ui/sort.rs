use crate::buffer::buffer_order;
use crate::buffer::{BufferState, PasteBuffer};
use crate::client::client_state::ClientState;
use crate::client::sort::client_ranks;
use crate::config::key_bindings::key_binding_order;
use crate::config::key_bindings::{KeyBinding, KeyBindings, KeyTableRef};
use crate::config::options::OptionOwner;
use crate::kernel::CompanionSlots;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::sort::{Rank, SortCriteria, SortOrder, keys_from_ranks, sort_qsort};
use crate::mux::ModelRegistry;
use crate::mux::MuxBorrow;
use crate::mux::mux_state::MuxState;
use crate::mux::options::OptionViews;
use crate::mux::sort::{pane_sort_key, rank_keys, winlink_rank, winlink_ranks};
use crate::ui::pane::{PaneUi, with_pane_screen};
use bstr::BString;
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Captures owned ranks during one registry borrow, then sorts and returns their keys outside it.
/// Shares the snapshot/sort stage of tmux's `sort_get_*()` queries. The supplied rank callback
/// must return keys with owned comparison values and meet its own liveness requirements;
/// reversal applies to the finished rank, and no registry objects are reordered.
fn list_keys_by<K: Copy>(
    mux: &MuxState,
    criteria: &SortCriteria,
    rank: impl FnOnce(&ModelRegistry, &SortCriteria) -> Vec<(K, Rank)>,
) -> Vec<K> {
    let ranked = {
        let registry = mux.borrow_registry();
        rank(&registry, criteria)
    };
    keys_from_ranks(ranked, criteria)
}

/// Snapshots each indexed window's `pane-base-index` for subsequent pane ranking.
/// Separates the option reads used by `sort_pane_cmp()` from the registry traversal;
/// indexed windows must exist, and the returned map owns only keys and numeric values.
fn pane_base_indices(mux: &MuxState, options: OptionViews<'_>) -> BTreeMap<WindowKey, u32> {
    let keys = {
        let registry = mux.borrow_registry();
        let mut keys = Vec::new();
        let mut key = registry.first_window_key();
        while let Some(window_key) = key {
            keys.push(window_key);
            let window = registry
                .window_storage(window_key)
                .expect("indexed window");
            key = registry.next_window_key(window.id());
        }
        keys
    };
    keys.into_iter()
        .map(|key| {
            let index = options
                .at(OptionOwner::Window(key))
                .number(b"pane-base-index") as u32;
            (key, index)
        })
        .collect()
}

/// Port of `sort_order_from_string()`: parses a case-insensitive, NUL-terminated sort name.
/// Accepts `key`/`title` aliases and returns `SORT_END` for empty or unknown bytes;
/// callers decide whether that sentinel means an unspecified order or an error.
pub fn sort_order_from_string(order: &[u8]) -> SortOrder {
    let order = order
        .split(|byte| *byte == 0)
        .next()
        .unwrap();
    for (name, value) in [
        (b"activity".as_slice(), SortOrder::SORT_ACTIVITY),
        (b"creation", SortOrder::SORT_CREATION),
        (b"index", SortOrder::SORT_INDEX),
        (b"key", SortOrder::SORT_INDEX),
        (b"modifier", SortOrder::SORT_MODIFIER),
        (b"name", SortOrder::SORT_NAME),
        (b"title", SortOrder::SORT_NAME),
        (b"order", SortOrder::SORT_ORDER),
        (b"size", SortOrder::SORT_SIZE),
        (b"z", SortOrder::SORT_Z),
    ] {
        if order.eq_ignore_ascii_case(name) {
            return value;
        }
    }
    SortOrder::SORT_END
}
/// Port of `sort_would_window_tree_swap()`: detects ranks that prevent an index swap moving tree rows.
/// Returns zero for index sorting or equal window ranks, otherwise one; this only reads metadata.
/// Non-index comparisons require both live links and their windows, as in `window_tree_swap()`.
pub fn sort_would_window_tree_swap(
    mux: &MuxState,
    criteria: &SortCriteria,
    left_key: WinLinkKey,
    right_key: WinLinkKey,
) -> i32 {
    if criteria.order() == SortOrder::SORT_INDEX {
        return 0;
    }
    let (left, right) = {
        let registry = mux.borrow_registry();
        let left = winlink_rank(&registry, left_key, criteria);
        let right = winlink_rank(&registry, right_key, criteria);
        (left, right)
    };
    let order = left.cmp(&right);
    (if criteria.reversed() != 0 {
        order.reverse()
    } else {
        order
    } != Ordering::Equal) as i32
}
/// Returns buffer snapshots in tmux's list order, owned by the caller.
pub fn sort_get_buffers(state: &BufferState, criteria: &SortCriteria) -> Vec<PasteBuffer> {
    let mut buffers = state.buffers();
    sort_qsort(&mut buffers, criteria, buffer_order);
    buffers
}
/// Returns the attached clients in tmux's list order, owned by the caller.
/// Ranks are captured under one registry borrow and sorted after it ends.
pub fn sort_get_clients(clients: &ClientState, criteria: &SortCriteria) -> Vec<ClientKey> {
    let ranks = client_ranks(
        &clients
            .registry()
            .borrow(),
        criteria,
    );
    keys_from_ranks(ranks, criteria)
}
/// Returns a window's panes in tmux's list order, owned by the caller.
pub fn sort_get_panes_window(
    input: MuxBorrow<'_>,
    pane_ui: &CompanionSlots<PaneKey, PaneUi>,
    window_key: WindowKey,
    criteria: &SortCriteria,
) -> Vec<PaneKey> {
    // Step 1: sample options before the ordered registry/screen borrow.
    let options = OptionViews::new(input.mux(), input.globals());
    let base_indices = pane_base_indices(input.mux(), options);
    // Step 2: titles come from UI's visible-screen selection; mux owns the comparison rules.
    let ranks = input.with_registry_and_screens(|registry, screens| {
        let panes = registry
            .window_pane_keys(window_key)
            .expect("window panes");
        rank_keys(panes, registry, criteria, |registry, key, criteria| {
            let title =
                with_pane_screen(pane_ui.get(key), screens.get(key), |screen| BString::from(screen.title()));
            pane_sort_key(registry, key, criteria, &base_indices, title)
        })
    });
    keys_from_ranks(ranks, criteria)
}
/// Returns all linked windows in tmux's list order, owned by the caller.
pub fn sort_get_winlinks(mux: &MuxState, criteria: &SortCriteria) -> Vec<WinLinkKey> {
    list_keys_by(mux, criteria, winlink_ranks)
}
/// Returns one session's linked windows in tmux's list order, owned by the caller.
pub fn sort_get_winlinks_session(
    mux: &MuxState,
    session_key: SessionKey,
    criteria: &SortCriteria,
) -> Vec<WinLinkKey> {
    list_keys_by(mux, criteria, |registry, criteria| {
        let links = registry.session_winlink_keys(session_key);
        rank_keys(links.expect("session"), registry, criteria, winlink_rank)
    })
}
/// Returns the bindings in tmux's list order, owned by the caller.
pub fn sort_get_key_bindings(key_bindings: &KeyBindings, criteria: &SortCriteria) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for table in KeyTableRef::all(key_bindings) {
        bindings.extend(
            table
                .table()
                .bindings(),
        );
        table.release();
    }
    sort_qsort(&mut bindings, criteria, key_binding_order);
    bindings
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::client_flags::ClientFlags;
    use bstr::BString;

    mod model_snapshots {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::client::test_support::{register_test_client_with_flags, session};
        use crate::kernel::geometry::Size;
        use crate::mux::sort::sort_get_sessions;
        use crate::mux::window::test_support::window_empty;

        /// List-panes and choose-tree share ranks, including mode titles and reversed results.
        #[test]
        fn pane_sort_ranks_preserve_index_size_creation_z_and_visible_titles() {
            let core = test_core();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let (window, left, right) = crate::mux::test_support::split_window(&core, 80, 24);
            mux.with_registry_and_screens_mut(|_, screens| {
                screens
                    .get_mut(left)
                    .unwrap()
                    .base_mut()
                    .set_title(b"z", false);
                screens
                    .get_mut(right)
                    .unwrap()
                    .base_mut()
                    .set_title(b"a", false);
            });
            let mut mode = crate::emulator::screen::Screen::default();
            mode.init(ui.screen_resources(), 2, 2, 0);
            mode.set_title(b"~", false);
            crate::mux::test_support::install_mode_screen(&core, right, mode);
            for order in [
                SortOrder::SORT_INDEX,
                SortOrder::SORT_CREATION,
                SortOrder::SORT_SIZE,
                SortOrder::SORT_Z,
                SortOrder::SORT_NAME,
            ] {
                let mut criteria = SortCriteria::new(order, 0, &[]);
                assert_eq!(
                    ui.with_pane_uis(|uis| sort_get_panes_window(mux, uis, window, &criteria)),
                    [left, right]
                );
                criteria.set_reversed(1);
                assert_eq!(
                    ui.with_pane_uis(|uis| sort_get_panes_window(mux, uis, window, &criteria)),
                    [right, left]
                );
            }
        }

        /// Given byte session names, when sorted in either direction, then names retain their byte ordering.
        #[test]
        fn session_names_sort_without_utf8_conversion() {
            // Given
            let core = test_core();
            let last = session(&core, b"\xff");
            let first = session(&core, b"a");
            let mut criteria = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
            // When / Then
            assert_eq!(
                sort_get_sessions(
                    core.mux_borrow()
                        .mux(),
                    &criteria
                ),
                [first, last],
                "raw byte names"
            );
            criteria.set_reversed(1);
            assert_eq!(
                sort_get_sessions(
                    core.mux_borrow()
                        .mux(),
                    &criteria
                ),
                [last, first],
                "reversed byte names"
            );
        }

        /// Given attached and unattached clients, when sorted by terminal size, then only attached clients rank.
        #[test]
        fn client_sizes_filter_attachment_and_break_ties_by_name() {
            // Given
            let core = test_core();
            let last = register_test_client_with_flags(&core, b"\xff", ClientFlags::ATTACHED);
            let first = register_test_client_with_flags(&core, b"a", ClientFlags::ATTACHED);
            register_test_client_with_flags(&core, b"ignored", ClientFlags::empty());
            core.client_borrow()
                .with_clients_mut(|clients| {
                    for key in [last, first] {
                        let tty = clients
                            .client_mut(key)
                            .unwrap()
                            .tty_mut();
                        tty.set_size(
                            Size {
                                width: 80,
                                height: 24,
                            },
                            tty.cell_pixels(),
                        );
                    }
                });
            let criteria = SortCriteria::new(SortOrder::SORT_SIZE, 0, &[]);
            // When / Then
            assert_eq!(
                sort_get_clients(
                    core.client_borrow()
                        .clients(),
                    &criteria
                ),
                [first, last],
                "equal terminal sizes use byte names"
            );
        }

        /// Given indexed windows with equal areas, when sorted, then size ties use names and indices stay numeric.
        #[test]
        fn linked_windows_keep_area_name_and_index_ordering() {
            // Given
            let core = test_core();
            let mux = core.mux_borrow();
            let session = session(&core, b"windows");
            let mut links = Vec::new();
            for (index, name, width, height) in [(7, b"z".as_slice(), 10, 4), (2, b"\xff", 5, 8)] {
                let mut window = window_empty();
                window.set_size(Size {
                    width,
                    height,
                });
                let _ = window.rename(BString::from(name));
                let window = mux.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(Box::new(window))
                });
                let link = mux.with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(session, index)
                        .unwrap()
                });
                crate::server::window_lifecycle::set_link_window(core.server_borrow(), link, window);
                links.push(link);
            }
            let mut criteria = SortCriteria::new(SortOrder::SORT_SIZE, 0, &[]);
            // When / Then
            assert_eq!(
                sort_get_winlinks_session(mux.mux(), session, &criteria),
                links,
                "equal areas use byte names"
            );
            criteria.set_order(SortOrder::SORT_INDEX);
            assert_eq!(
                sort_get_winlinks_session(mux.mux(), session, &criteria),
                [links[1], links[0]],
                "numeric indices"
            );
        }
    }

    mod orders {
        use super::*;

        /// Given each command's sort flags, when parsed, then aliases, invalid names and reversal stay distinct.
        #[test]
        fn list_and_choose_commands_preserve_sort_options() {
            use crate::language::catalogue::buffer::CMD_LIST_BUFFERS_ENTRY;
            use crate::language::catalogue::client::CMD_LIST_CLIENTS_ENTRY;
            use crate::language::catalogue::key::CMD_LIST_KEYS_ENTRY;
            use crate::language::catalogue::mode::{
                CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CHOOSE_TREE_ENTRY,
            };
            use crate::language::catalogue::pane::CMD_LIST_PANES_ENTRY;
            use crate::language::catalogue::session::CMD_LIST_SESSIONS_ENTRY;
            use crate::language::catalogue::window::CMD_LIST_WINDOWS_ENTRY;
            use crate::language::{ArgString, ArgValue};

            let entries = [
                &CMD_LIST_BUFFERS_ENTRY,
                &CMD_LIST_CLIENTS_ENTRY,
                &CMD_LIST_KEYS_ENTRY,
                &CMD_LIST_PANES_ENTRY,
                &CMD_LIST_SESSIONS_ENTRY,
                &CMD_LIST_WINDOWS_ENTRY,
                &CMD_CHOOSE_BUFFER_ENTRY,
                &CMD_CHOOSE_CLIENT_ENTRY,
                &CMD_CHOOSE_TREE_ENTRY,
            ];
            for entry in entries {
                for (name, expected) in [
                    (b"activity".as_slice(), SortOrder::SORT_ACTIVITY),
                    (b"creation", SortOrder::SORT_CREATION),
                    (b"KEY", SortOrder::SORT_INDEX),
                    (b"modifier", SortOrder::SORT_MODIFIER),
                    (b"Title", SortOrder::SORT_NAME),
                    (b"order", SortOrder::SORT_ORDER),
                    (b"size", SortOrder::SORT_SIZE),
                    (b"z", SortOrder::SORT_Z),
                    (b"invalid", SortOrder::SORT_END),
                    (b"", SortOrder::SORT_END),
                    (b"\xff", SortOrder::SORT_END),
                ] {
                    for reversed in [false, true] {
                        // Given
                        let mut values = vec![ArgValue::from(entry.name)];
                        if reversed {
                            values.push(ArgValue::from(c"-r"));
                        }
                        values.push(ArgValue::from(c"-O"));
                        values.push(ArgValue::String(ArgString::from(name)));

                        // When
                        let args = entry
                            .args
                            .parse(
                                &mut values,
                                entry
                                    .name
                                    .to_bytes(),
                                entry
                                    .usage
                                    .to_bytes(),
                            )
                            .unwrap();
                        let order = sort_order_from_string(
                            args.get(b'O')
                                .unwrap(),
                        );

                        // Then
                        assert!(
                            order == expected,
                            "{}: {name:?}",
                            entry
                                .name
                                .to_string_lossy()
                        );
                        assert_eq!(args.flag_count(b'O'), 1);
                        assert_eq!(args.flag_count(b'r'), u32::from(reversed));
                    }
                }
                let args = entry
                    .args
                    .parse(
                        &mut [ArgValue::from(entry.name)],
                        entry
                            .name
                            .to_bytes(),
                        entry
                            .usage
                            .to_bytes(),
                    )
                    .unwrap();
                assert_eq!(args.flag_count(b'O'), 0);
                assert!(sort_order_from_string(b"") == SortOrder::SORT_END);
            }
        }

        /// Given the canonical names, when round-tripped, then only the end sentinel has no spelling.
        #[test]
        fn canonical_sort_names_round_trip() {
            for order in [
                SortOrder::SORT_ACTIVITY,
                SortOrder::SORT_CREATION,
                SortOrder::SORT_INDEX,
                SortOrder::SORT_MODIFIER,
                SortOrder::SORT_NAME,
                SortOrder::SORT_ORDER,
                SortOrder::SORT_SIZE,
                SortOrder::SORT_Z,
            ] {
                assert!(
                    sort_order_from_string(
                        order
                            .name()
                            .unwrap()
                            .to_bytes()
                    ) == order
                );
            }
            assert_eq!(SortOrder::SORT_END.name(), None);
        }

        /// Given aliases, mixed case and byte boundaries, when parsed, then the C prefix rules hold.
        #[test]
        fn names_preserve_aliases_case_and_nul_termination() {
            // Given
            let cases = [
                (b"KEY".as_slice(), SortOrder::SORT_INDEX),
                (b"Title\0ignored", SortOrder::SORT_NAME),
                (b"\xff", SortOrder::SORT_END),
                (b"", SortOrder::SORT_END),
            ];
            for (name, expected) in cases {
                // When / Then
                assert_eq!(sort_order_from_string(name), expected, "name {name:?}");
            }
        }
    }
}
