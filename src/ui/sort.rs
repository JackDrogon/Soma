use crate::app::core::CoreState;
use crate::app::paste::{PasteBuffer, paste_buffers};
use crate::app::server_client::ClientFlags;
use crate::config::key_bindings::{KeyBinding, KeyTable, KeyTableRef};
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::platform::bytes::c_string_bytes;
use bstr::BString;
use jiff::Timestamp;
use std::cmp::{Ordering, Reverse};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortOrder(u32);
impl SortOrder {
    pub const SORT_ACTIVITY: Self = Self(0);
    pub const SORT_CREATION: Self = Self(1);
    pub const SORT_INDEX: Self = Self(2);
    pub const SORT_MODIFIER: Self = Self(3);
    pub const SORT_NAME: Self = Self(4);
    pub const SORT_ORDER: Self = Self(5);
    pub const SORT_SIZE: Self = Self(6);
    pub const SORT_Z: Self = Self(7);
    pub const SORT_END: Self = Self(8);

    /// The fixed user-visible spelling; the end sentinel has no name.
    pub fn name(self) -> Option<&'static std::ffi::CStr> {
        [c"activity", c"creation", c"index", c"modifier", c"name", c"order", c"size", c"z"]
            .get(self.0 as usize)
            .copied()
    }
}
#[derive(Copy, Clone)]
pub struct SortCriteria {
    pub order: SortOrder,
    pub reversed: i32,
    pub order_seq: &'static [SortOrder],
}

impl SortCriteria {
    /// Installs a mode's order cycle, defaulting an unspecified order to its first entry.
    pub(crate) fn set_order_sequence(&mut self, sequence: &'static [SortOrder]) {
        self.order_seq = sequence;
        if self.order == SortOrder::SORT_END {
            self.order = sequence[0];
        }
    }

    /// Advances the order cycle without changing its direction.
    pub fn next_order(&mut self) {
        let sequence = self.order_seq;
        if sequence.is_empty() {
            return;
        }
        let end = sequence
            .iter()
            .position(|order| *order == SortOrder::SORT_END)
            .unwrap_or(sequence.len());
        let next = match sequence[..end]
            .iter()
            .position(|order| *order == self.order)
        {
            Some(index) if index + 1 < end => index + 1,
            _ => 0,
        };
        self.order = sequence[next];
    }

    /// Returns one table's bindings in tmux's list order, owned by the caller.
    pub fn key_bindings(&self, table: &KeyTable) -> Vec<KeyBinding> {
        let mut bindings = table.bindings();
        sort_qsort(&mut bindings, self, key_binding_order);
        bindings
    }
}

fn sort_qsort<T: Clone>(
    entries: &mut [T],
    criteria: &SortCriteria,
    mut compare: impl FnMut(&T, &T, &SortCriteria) -> Ordering,
) {
    if entries.len() < 2 || criteria.order == SortOrder::SORT_END {
        return;
    }
    if criteria.order == SortOrder::SORT_ORDER {
        if criteria.reversed != 0 {
            entries.reverse();
        }
    } else {
        glibc_merge_sort(entries, &mut |a, b| compare(a, b, criteria));
    }
}
/// The order glibc's qsort gives (msort_with_tmp, glibc 2.39+): split at n / 2, sort both
/// halves, then merge taking the left entry unless it compares greater. Equal to a stable sort
/// for a total order, but C tmux's key binding comparator is not one, so its list order
/// depends on this exact procedure.
fn glibc_merge_sort<T: Clone>(entries: &mut [T], compare: &mut impl FnMut(&T, &T) -> Ordering) {
    if entries.len() < 2 {
        return;
    }
    let (left, right) = entries.split_at_mut(entries.len() / 2);
    glibc_merge_sort(left, compare);
    glibc_merge_sort(right, compare);

    let mut merged = Vec::with_capacity(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if compare(&left[i], &right[j]) == Ordering::Greater {
            merged.push(right[j].clone());
            j += 1;
        } else {
            merged.push(left[i].clone());
            i += 1;
        }
    }
    merged.extend_from_slice(&left[i..]);
    merged.extend_from_slice(&right[j..]);
    entries.clone_from_slice(&merged);
}
fn buffer_order(left: &PasteBuffer, right: &PasteBuffer, criteria: &SortCriteria) -> Ordering {
    let order = match criteria.order {
        SortOrder::SORT_CREATION => right
            .order()
            .cmp(&left.order()),
        SortOrder::SORT_SIZE => left
            .size()
            .cmp(&right.size()),
        _ => Ordering::Equal,
    };
    let order = order.then_with(|| {
        left.name()
            .cmp(right.name())
    });
    if criteria.reversed != 0 { order.reverse() } else { order }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Primary {
    Empty,
    I32(i32),
    U32(u32),
    Created(Timestamp),
    Activity(Reverse<Timestamp>),
    Extent(u32, u32),
}

type Rank = (Primary, BString);

fn list_keys_by<K: Copy>(
    core: &CoreState,
    criteria: &SortCriteria,
    rank: impl FnOnce(&ModelRegistry, &SortCriteria) -> Vec<(K, Rank)>,
) -> Vec<K> {
    let mut ranked = core.with_registry(|registry| rank(registry, criteria));
    sort_qsort(&mut ranked, criteria, |left, right, criteria| {
        let rank = &left.1;
        let order = rank.cmp(&right.1);
        if criteria.reversed != 0 { order.reverse() } else { order }
    });
    let mut keys = Vec::with_capacity(ranked.len());
    for (key, _) in ranked {
        keys.push(key);
    }
    keys
}

fn rank_keys<K: Copy>(
    keys: Vec<K>,
    registry: &ModelRegistry,
    criteria: &SortCriteria,
    rank: impl Fn(&ModelRegistry, K, &SortCriteria) -> Rank,
) -> Vec<(K, Rank)> {
    let mut ranked = Vec::with_capacity(keys.len());
    for key in keys {
        ranked.push((key, rank(registry, key, criteria)));
    }
    ranked
}

fn session_keys_by_name(registry: &ModelRegistry) -> Vec<SessionKey> {
    let mut keys = Vec::new();
    let mut key = registry.first_session_key();
    while let Some(current) = key {
        let name = {
            let session = registry.session(current);
            let session = session.expect("listed session");
            BString::from(session.name())
        };
        keys.push(current);
        key = registry.next_session_key(&name);
    }
    keys
}

fn session_rank(registry: &ModelRegistry, key: SessionKey, criteria: &SortCriteria) -> Rank {
    let session = registry.session(key);
    let session = session.expect("listed session");
    let id = session.id();
    let created = session.creation_time();
    let active = session.activity_time();
    let name = BString::from(session.name());
    // Activity is newest first; the criteria reverse the finished order.
    let primary = match criteria.order {
        SortOrder::SORT_INDEX => Primary::U32(id.get()),
        SortOrder::SORT_CREATION => Primary::Created(created),
        SortOrder::SORT_ACTIVITY => Primary::Activity(Reverse(active)),
        _ => Primary::Empty,
    };
    (primary, name)
}

fn client_ranks(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<(ClientKey, Rank)> {
    let mut ranked = Vec::new();
    for key in registry.client_keys() {
        let Some(client) = registry.active_client(key) else {
            continue;
        };
        let flags = client.flags();
        if flags.intersects(ClientFlags::UNATTACHED) || !flags.intersects(ClientFlags::ATTACHED) {
            continue;
        }
        let size = client
            .tty()
            .size();
        let created = client.creation_time();
        let active = client.activity_time();
        let name = BString::from(client.name());
        let primary = match criteria.order {
            SortOrder::SORT_SIZE => Primary::Extent(size.width, size.height),
            SortOrder::SORT_CREATION => Primary::Created(created),
            SortOrder::SORT_ACTIVITY => Primary::Activity(Reverse(active)),
            _ => Primary::Empty,
        };
        ranked.push((key, (primary, name)));
    }
    ranked
}

fn winlink_rank(registry: &ModelRegistry, key: WinLinkKey, criteria: &SortCriteria) -> Rank {
    let (index, window_key) = {
        let winlink = registry
            .winlink(key)
            .expect("listed winlink");
        (
            winlink.index(),
            winlink
                .window_key()
                .expect("linked window"),
        )
    };
    let window = registry.window(window_key);
    let window = window.expect("linked window");
    let created = window.creation_time();
    let active = window.activity_time();
    let size = window.size();
    let area = size.width * size.height;
    let name = BString::from(window.name());
    let primary = match criteria.order {
        SortOrder::SORT_INDEX => Primary::I32(index),
        SortOrder::SORT_CREATION => Primary::Created(created),
        SortOrder::SORT_ACTIVITY => Primary::Activity(Reverse(active)),
        SortOrder::SORT_SIZE => Primary::U32(area),
        _ => Primary::Empty,
    };
    (primary, name)
}

fn winlink_ranks(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<(WinLinkKey, Rank)> {
    let mut links = Vec::new();
    for session_key in session_keys_by_name(registry) {
        let session_links = registry.session_winlink_keys(session_key);
        links.extend(session_links.expect("listed session"));
    }
    rank_keys(links, registry, criteria, winlink_rank)
}

fn pane_positions(
    registry: &ModelRegistry,
    key: PaneKey,
    window_key: WindowKey,
    base_indices: &BTreeMap<WindowKey, u32>,
) -> (u32, u32) {
    let window = registry.window_storage(window_key);
    let window = window.expect("pane window");
    let mut index = base_indices[&window_key];
    let panes = window.panes();
    let z_order = window.z_order();
    for candidate in panes {
        if *candidate == key {
            break;
        }
        index += 1;
    }
    let mut zindex = 0;
    for candidate in z_order {
        if !panes.contains(candidate) {
            break;
        }
        let floating = window.pane_is_floating(
            registry
                .pane(*candidate)
                .expect("z-order pane"),
        );
        if *candidate == key {
            if !floating {
                zindex += 1;
            }
            break;
        }
        if floating {
            zindex += 1;
        }
    }
    (index, zindex)
}

fn pane_sort_key(
    registry: &ModelRegistry,
    key: PaneKey,
    criteria: &SortCriteria,
    base_indices: &BTreeMap<WindowKey, u32>,
) -> Rank {
    let (active_point, id, size, title, window_key) = {
        let pane = registry.pane(key);
        let pane = pane.expect("listed pane");
        let title = pane.with_screen(|screen| {
            screen
                .title()
                .to_vec()
        });
        let window_key = pane.window_key();
        let size = pane.size();
        (pane.active_point(), pane.id(), size.width * size.height, title, window_key.expect("pane window"))
    };
    let (index, zindex) = pane_positions(registry, key, window_key, base_indices);
    let primary = match criteria.order {
        SortOrder::SORT_ACTIVITY => Primary::U32(active_point),
        SortOrder::SORT_CREATION => Primary::U32(id.get()),
        SortOrder::SORT_SIZE => Primary::U32(size),
        SortOrder::SORT_INDEX => Primary::U32(index),
        SortOrder::SORT_Z => Primary::U32(zindex),
        _ => Primary::Empty,
    };
    (primary, BString::from(title))
}

fn pane_base_indices(core: &CoreState) -> BTreeMap<WindowKey, u32> {
    let keys = core.with_registry(|registry| {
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
    });
    keys.into_iter()
        .map(|key| {
            let index = core
                .options(crate::config::options::OptionOwner::Window(key))
                .number(b"pane-base-index") as u32;
            (key, index)
        })
        .collect()
}

fn key_binding_order(left: &KeyBinding, right: &KeyBinding, criteria: &SortCriteria) -> Ordering {
    // Not a total order, as in C: key differences wrap and are narrowed to int (dropping the
    // modifier bits), and bindings in the same table compare as "greater". The resulting list
    // order comes from glibc's merge sort, which sort_qsort reproduces.
    let left_table_name = c_string_bytes(left.table_name());
    let right_table_name = c_string_bytes(right.table_name());
    let same_table = left_table_name.eq_ignore_ascii_case(right_table_name);
    let mut result = match criteria.order {
        SortOrder::SORT_INDEX => u64::from(left.key()).wrapping_sub(u64::from(right.key())) as i32,
        SortOrder::SORT_MODIFIER => {
            let left_modifiers = left
                .key()
                .modifiers()
                .bits();
            left_modifiers.wrapping_sub(
                right
                    .key()
                    .modifiers()
                    .bits(),
            ) as i32
        }
        SortOrder::SORT_NAME => same_table as i32,
        _ => 0,
    };
    if result == 0 {
        result = same_table as i32;
    }
    if criteria.reversed != 0 {
        result = -result;
    }
    result.cmp(&0)
}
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
pub fn sort_would_window_tree_swap(
    core: &CoreState,
    criteria: &SortCriteria,
    left_key: WinLinkKey,
    right_key: WinLinkKey,
) -> i32 {
    if criteria.order == SortOrder::SORT_INDEX {
        return 0;
    }
    let (left, right) = core.with_registry(|registry| {
        let left = winlink_rank(registry, left_key, criteria);
        let right = winlink_rank(registry, right_key, criteria);
        (left, right)
    });
    let order = left.cmp(&right);
    (if criteria.reversed != 0 { order.reverse() } else { order } != Ordering::Equal) as i32
}
/// Returns buffer snapshots in tmux's list order, owned by the caller.
pub fn sort_get_buffers(core: &CoreState, criteria: &SortCriteria) -> Vec<PasteBuffer> {
    let mut buffers = paste_buffers(core);
    sort_qsort(&mut buffers, criteria, buffer_order);
    buffers
}
/// Returns the attached clients in tmux's list order, owned by the caller.
pub fn sort_get_clients(core: &CoreState, criteria: &SortCriteria) -> Vec<ClientKey> {
    list_keys_by(core, criteria, client_ranks)
}
/// Returns the sessions in tmux's list order, owned by the caller.
pub fn sort_get_sessions(core: &CoreState, criteria: &SortCriteria) -> Vec<SessionKey> {
    list_keys_by(core, criteria, |registry, criteria| {
        rank_keys(session_keys_by_name(registry), registry, criteria, session_rank)
    })
}
/// Returns a window's panes in tmux's list order, owned by the caller.
pub fn sort_get_panes_window(core: &CoreState, window_key: WindowKey, criteria: &SortCriteria) -> Vec<PaneKey> {
    let base_indices = pane_base_indices(core);
    list_keys_by(core, criteria, |registry, criteria| {
        let panes = registry.window_pane_keys(window_key);
        rank_keys(panes.expect("window panes"), registry, criteria, |registry, key, criteria| {
            pane_sort_key(registry, key, criteria, &base_indices)
        })
    })
}
/// Returns all linked windows in tmux's list order, owned by the caller.
pub fn sort_get_winlinks(core: &CoreState, criteria: &SortCriteria) -> Vec<WinLinkKey> {
    list_keys_by(core, criteria, winlink_ranks)
}
/// Returns one session's linked windows in tmux's list order, owned by the caller.
pub fn sort_get_winlinks_session(
    core: &CoreState,
    session_key: SessionKey,
    criteria: &SortCriteria,
) -> Vec<WinLinkKey> {
    list_keys_by(core, criteria, |registry, criteria| {
        let links = registry.session_winlink_keys(session_key);
        rank_keys(links.expect("session"), registry, criteria, winlink_rank)
    })
}
/// Returns the bindings in tmux's list order, owned by the caller.
pub fn sort_get_key_bindings(core: &CoreState, criteria: &SortCriteria) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for table in KeyTableRef::all(core) {
        bindings.extend(
            table
                .table()
                .bindings(),
        );
    }
    sort_qsort(&mut bindings, criteria, key_binding_order);
    bindings
}
#[cfg(test)]
mod tests {
    use super::*;

    mod model_snapshots {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::app::server_client::test_support::{register_test_client_with_flags, session};
        use crate::geometry::Size;
        use crate::mux::window::test_support::window_empty;

        /// Given byte session names, when sorted in either direction, then names retain their byte ordering.
        #[test]
        fn session_names_sort_without_utf8_conversion() {
            // Given
            let core = test_core();
            let last = session(&core, b"\xff");
            let first = session(&core, b"a");
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_NAME,
                reversed: 0,
                order_seq: &[],
            };
            // When / Then
            assert_eq!(sort_get_sessions(&core, &criteria), [first, last], "raw byte names");
            criteria.reversed = 1;
            assert_eq!(sort_get_sessions(&core, &criteria), [last, first], "reversed byte names");
        }

        /// Given attached and unattached clients, when sorted by terminal size, then only attached clients rank.
        #[test]
        fn client_sizes_filter_attachment_and_break_ties_by_name() {
            // Given
            let core = test_core();
            let last = register_test_client_with_flags(&core, b"\xff", ClientFlags::ATTACHED);
            let first = register_test_client_with_flags(&core, b"a", ClientFlags::ATTACHED);
            register_test_client_with_flags(&core, b"ignored", ClientFlags::empty());
            core.with_registry_mut(|registry| {
                for key in [last, first] {
                    let tty = registry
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
            let criteria = SortCriteria {
                order: SortOrder::SORT_SIZE,
                reversed: 0,
                order_seq: &[],
            };
            // When / Then
            assert_eq!(sort_get_clients(&core, &criteria), [first, last], "equal terminal sizes use byte names");
        }

        /// Given indexed windows with equal areas, when sorted, then size ties use names and indices stay numeric.
        #[test]
        fn linked_windows_keep_area_name_and_index_ordering() {
            // Given
            let core = test_core();
            let session = session(&core, b"windows");
            let mut links = Vec::new();
            for (index, name, width, height) in [(7, b"z".as_slice(), 10, 4), (2, b"\xff", 5, 8)] {
                let mut window = window_empty();
                window.set_size(Size {
                    width,
                    height,
                });
                let _ = window.rename(BString::from(name));
                let window = core.with_registry_mut(|registry| {
                    registry
                        .window_registry_mut()
                        .create_window(Box::new(window))
                });
                let link = core.with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(session, index)
                        .unwrap()
                });
                core.windows()
                    .set_link_window(link, window);
                links.push(link);
            }
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_SIZE,
                reversed: 0,
                order_seq: &[],
            };
            // When / Then
            assert_eq!(
                sort_get_winlinks_session(&core, session, &criteria),
                links,
                "equal areas use byte names"
            );
            criteria.order = SortOrder::SORT_INDEX;
            assert_eq!(
                sort_get_winlinks_session(&core, session, &criteria),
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
            use crate::command::arguments::{ArgString, ArgValue};
            use crate::command::cmd_choose_tree::{
                CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CHOOSE_TREE_ENTRY,
            };
            use crate::command::cmd_list_buffers::CMD_LIST_BUFFERS_ENTRY;
            use crate::command::cmd_list_clients::CMD_LIST_CLIENTS_ENTRY;
            use crate::command::cmd_list_keys::CMD_LIST_KEYS_ENTRY;
            use crate::command::cmd_list_panes::CMD_LIST_PANES_ENTRY;
            use crate::command::cmd_list_sessions::CMD_LIST_SESSIONS_ENTRY;
            use crate::command::cmd_list_windows::CMD_LIST_WINDOWS_ENTRY;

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

        /// Given an unterminated sequence, when advanced past its last entry, then it returns to the first.
        #[test]
        fn cycling_without_a_sentinel_preserves_reverse_policy() {
            // Given
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_SIZE,
                reversed: 1,
                order_seq: &[SortOrder::SORT_NAME, SortOrder::SORT_SIZE],
            };
            // When
            criteria.next_order();
            // Then
            assert_eq!(criteria.order, SortOrder::SORT_NAME);
            assert_eq!(criteria.reversed, 1, "cycling does not change direction");
        }

        /// Given input-order sorting, when reversed or disabled, then only the reverse policy changes entries.
        #[test]
        fn input_order_and_end_sentinel_do_not_compare_entries() {
            // Given
            let mut entries = [3, 1, 2];
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_ORDER,
                reversed: 1,
                order_seq: &[],
            };
            // When
            sort_qsort(&mut entries, &criteria, |_, _, _| panic!("input order must not compare"));
            // Then
            assert_eq!(entries, [2, 1, 3]);
            // When
            criteria.order = SortOrder::SORT_END;
            sort_qsort(&mut entries, &criteria, |_, _, _| panic!("disabled sort must not compare"));
            // Then
            assert_eq!(entries, [2, 1, 3]);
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

        /// Given a sentinel-terminated sequence, when advanced, then the last and unknown order wrap first.
        #[test]
        fn cycling_wraps_and_empty_sequences_do_not_change_order() {
            // Given
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_END,
                reversed: 0,
                order_seq: &[SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_END],
            };
            for expected in [SortOrder::SORT_NAME, SortOrder::SORT_SIZE, SortOrder::SORT_NAME] {
                // When
                criteria.next_order();
                // Then
                assert_eq!(criteria.order, expected);
            }
            criteria.order_seq = &[];
            criteria.next_order();
            assert_eq!(criteria.order, SortOrder::SORT_NAME);
        }
    }

    #[test]
    fn equal_sort_keys_keep_input_order() {
        let mut entries = [(2, 0), (1, 1), (2, 2)];
        let criteria = SortCriteria {
            order: SortOrder::SORT_NAME,
            reversed: 0,
            order_seq: &[],
        };
        sort_qsort(&mut entries, &criteria, |a, b, _| {
            a.0.cmp(&b.0)
        });
        let ids: Vec<_> = entries
            .iter()
            .map(|entry| entry.1)
            .collect();
        assert_eq!(ids, [1, 0, 2]);
    }

    #[test]
    fn a_comparator_that_always_says_greater_reverses_like_glibc_qsort() {
        // C tmux's key binding comparator answers "greater" for any two bindings in
        // the same table; glibc's merge then always takes the right half first.
        let mut entries: Vec<u32> = (0..7).collect();
        glibc_merge_sort(&mut entries, &mut |_, _| Ordering::Greater);
        assert_eq!(entries, [6, 5, 4, 3, 2, 1, 0]);
    }
}
