use crate::app::core::CoreState;
use crate::app::paste::{PasteBuffer, paste_buffers};
use crate::app::server_client::ClientFlags;
use crate::config::key_bindings::{KeyBinding, KeyTable, KeyTableRef};
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::platform::bytes::c_string_bytes;
use bstr::BString;
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct SortOrder(pub u32);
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
fn sort_buffer_cmp(left: &PasteBuffer, right: &PasteBuffer, criteria: &SortCriteria) -> Ordering {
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
    Clock(i64, i64),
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

fn session_keys(registry: &ModelRegistry) -> Vec<SessionKey> {
    let mut keys = Vec::new();
    let mut key = registry.first_session_key();
    while let Some(current) = key {
        let name = {
            let session = registry.session(current);
            let session = session.expect("listed session");
            let name = &session.name;
            name.clone()
        };
        keys.push(current);
        key = registry.next_session_key(&name);
    }
    keys
}

fn session_sort_key(registry: &ModelRegistry, key: SessionKey, criteria: &SortCriteria) -> Rank {
    let session = registry.session(key);
    let session = session.expect("listed session");
    let id = session.id;
    let created = session.creation_time;
    let active = session.activity_time;
    let name = &session.name;
    let name = name.clone();
    // Negating the clock lists the newest activity first; apply_reverse flips the finished order.
    let primary = match criteria.order {
        SortOrder::SORT_INDEX => Primary::U32(id.get()),
        SortOrder::SORT_CREATION => Primary::Clock(created.tv_sec, created.tv_usec),
        SortOrder::SORT_ACTIVITY => Primary::Clock(-active.tv_sec, -active.tv_usec),
        _ => Primary::Empty,
    };
    (primary, name)
}

fn session_ranks(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<(SessionKey, Rank)> {
    rank_keys(session_keys(registry), registry, criteria, session_sort_key)
}

fn client_ranks(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<(ClientKey, Rank)> {
    let mut ranked = Vec::new();
    for key in registry.client_keys() {
        let Some(client) = registry.active_client(key) else {
            continue;
        };
        let flags = client.flags;
        if flags.intersects(ClientFlags::UNATTACHED) || !flags.intersects(ClientFlags::ATTACHED) {
            continue;
        }
        let tty = &client.tty;
        let created = client.creation_time;
        let active = client.activity_time;
        let name = BString::from(client.name());
        let primary = match criteria.order {
            SortOrder::SORT_SIZE => Primary::Extent(tty.width, tty.height),
            SortOrder::SORT_CREATION => Primary::Clock(created.tv_sec, created.tv_usec),
            SortOrder::SORT_ACTIVITY => Primary::Clock(-active.tv_sec, -active.tv_usec),
            _ => Primary::Empty,
        };
        ranked.push((key, (primary, name)));
    }
    ranked
}

fn winlink_sort_key(registry: &ModelRegistry, key: WinLinkKey, criteria: &SortCriteria) -> Rank {
    let (idx, window_key) = {
        let link = registry.winlink(key);
        let link = link.expect("listed winlink");
        let window_key = link.window_key();
        (link.idx, window_key.expect("linked window"))
    };
    let window = registry.window(window_key);
    let window = window.expect("linked window");
    let created = window.creation_time;
    let active = window.activity_time;
    let size = window.sx * window.sy;
    let name = &window.name;
    let name = name.clone();
    let primary = match criteria.order {
        SortOrder::SORT_INDEX => Primary::I32(idx),
        SortOrder::SORT_CREATION => Primary::Clock(created.tv_sec, created.tv_usec),
        SortOrder::SORT_ACTIVITY => Primary::Clock(-active.tv_sec, -active.tv_usec),
        SortOrder::SORT_SIZE => Primary::U32(size),
        _ => Primary::Empty,
    };
    (primary, name)
}

fn winlink_ranks(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<(WinLinkKey, Rank)> {
    let mut links = Vec::new();
    for session_key in session_keys(registry) {
        let session_links = registry.session_winlink_keys(session_key);
        links.extend(session_links.expect("listed session"));
    }
    rank_keys(links, registry, criteria, winlink_sort_key)
}

fn pane_floating(registry: &ModelRegistry, pane_key: PaneKey, window_key: WindowKey) -> bool {
    let pane = registry.pane(pane_key);
    let pane = pane.expect("z-order pane");
    let Some(cell) = pane.layout_cell() else {
        return false;
    };
    let window = registry.window_storage(window_key);
    let window = window.expect("pane window");
    let layout = &window.layout;
    layout.is_floating(cell)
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
    let panes = &window.panes;
    let z_order = &window.z_order;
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
        let floating = pane_floating(registry, *candidate, window_key);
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
                .title
                .clone()
        });
        let window_key = pane.window_key();
        (pane.active_point, pane.id, pane.sx * pane.sy, title, window_key.expect("pane window"))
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
            key = registry.next_window_key(window.id);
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

fn sort_key_binding_cmp(left: &KeyBinding, right: &KeyBinding, criteria: &SortCriteria) -> Ordering {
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
pub fn sort_next_order(criteria: &mut SortCriteria) {
    let sequence = criteria.order_seq;
    if sequence.is_empty() {
        return;
    }
    let end = sequence
        .iter()
        .position(|order| *order == SortOrder::SORT_END)
        .unwrap_or(sequence.len());
    let next = match sequence[..end]
        .iter()
        .position(|order| *order == criteria.order)
    {
        Some(index) if index + 1 < end => index + 1,
        _ => 0,
    };
    criteria.order = sequence[next];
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
        let left = winlink_sort_key(registry, left_key, criteria);
        let right = winlink_sort_key(registry, right_key, criteria);
        (left, right)
    });
    let order = left.cmp(&right);
    (if criteria.reversed != 0 { order.reverse() } else { order } != Ordering::Equal) as i32
}
/// Returns buffer snapshots in tmux's list order, owned by the caller.
pub fn sort_get_buffers(core: &CoreState, criteria: &SortCriteria) -> Vec<PasteBuffer> {
    let mut buffers = paste_buffers(core);
    sort_qsort(&mut buffers, criteria, sort_buffer_cmp);
    buffers
}
/// Returns the attached clients in tmux's list order, owned by the caller.
pub fn sort_get_clients(core: &CoreState, criteria: &SortCriteria) -> Vec<ClientKey> {
    list_keys_by(core, criteria, client_ranks)
}
/// Returns the sessions in tmux's list order, owned by the caller.
pub fn sort_get_sessions(core: &CoreState, criteria: &SortCriteria) -> Vec<SessionKey> {
    list_keys_by(core, criteria, session_ranks)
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
        rank_keys(links.expect("session"), registry, criteria, winlink_sort_key)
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
    sort_qsort(&mut bindings, criteria, sort_key_binding_cmp);
    bindings
}
/// Returns one table's bindings in tmux's list order, owned by the caller.
pub fn sort_get_key_bindings_table(table: &KeyTable, criteria: &SortCriteria) -> Vec<KeyBinding> {
    let mut bindings = table.bindings();
    sort_qsort(&mut bindings, criteria, sort_key_binding_cmp);
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    mod orders {
        use super::*;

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
                assert_eq!(sort_order_from_string(name).0, expected.0, "name {name:?}");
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
                sort_next_order(&mut criteria);
                // Then
                assert_eq!(
                    criteria
                        .order
                        .0,
                    expected.0
                );
            }
            criteria.order_seq = &[];
            sort_next_order(&mut criteria);
            assert_eq!(
                criteria
                    .order
                    .0,
                SortOrder::SORT_NAME.0
            );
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
