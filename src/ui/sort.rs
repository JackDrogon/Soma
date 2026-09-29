use crate::app::core::{CoreState, current_core};
use crate::app::paste::{PasteBuffer, paste_buffers};
pub use crate::app::server_client::Client;
use crate::app::server_client::ClientFlags;
use crate::config::key_bindings::{KeyBinding, KeyTable, KeyTableRef};
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::Session;
pub use crate::mux::window::{Pane, WinLink, Window};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::strcasecmp;
use bstr::BString;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ptr;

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
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct SortCriteria {
    pub order: SortOrder,
    pub reversed: i32,
    pub order_seq: *mut SortOrder,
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

// SAFETY: sort runs on the role thread while that role's owner is alive.
unsafe fn role_core<'a>() -> &'a CoreState {
    current_core().state()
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

fn list_by<T, K: Copy>(
    core: &CoreState,
    criteria: &SortCriteria,
    rank: impl FnOnce(&ModelRegistry, &SortCriteria) -> Vec<(K, Rank)>,
    find: impl for<'a> Fn(&'a ModelRegistry, K) -> Option<&'a T>,
) -> Vec<*mut T> {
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
    // Callers still consume addresses. Sorting has finished, so this borrow does not cross it.
    core.with_registry(|registry| {
        let mut addresses = Vec::with_capacity(keys.len());
        for key in keys {
            let address = match find(registry, key) {
                Some(object) => ptr::from_ref(object).cast_mut(),
                None => ptr::null_mut(),
            };
            addresses.push(address);
        }
        addresses
    })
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
    let panes = panes.clone();
    let z_order = &window.z_order;
    let z_order = z_order.clone();
    for candidate in &panes {
        if *candidate == key {
            break;
        }
        index += 1;
    }
    let mut zindex = 0;
    for candidate in &z_order {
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
        // SAFETY: screen() points at this pane's base screen or a mode entry still on its stack.
        let screen = unsafe { &*pane.screen() };
        let title = &screen.title;
        let title = title.clone();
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

fn session_pane_keys(registry: &ModelRegistry, session_key: SessionKey) -> Vec<PaneKey> {
    let mut panes = Vec::new();
    let links = registry.session_winlink_keys(session_key);
    let links = links.expect("session");
    for link in links {
        let window_key = {
            let link = registry.winlink(link);
            let link = link.expect("winlink");
            let window_key = link.window_key();
            window_key.expect("linked window")
        };
        let window_panes = registry.window_pane_keys(window_key);
        panes.extend(window_panes.expect("window panes"));
    }
    panes
}

fn pane_ranks(
    registry: &ModelRegistry,
    criteria: &SortCriteria,
    base_indices: &BTreeMap<WindowKey, u32>,
) -> Vec<(PaneKey, Rank)> {
    let mut keys = Vec::new();
    for session_key in session_keys(registry) {
        keys.extend(session_pane_keys(registry, session_key));
    }
    rank_keys(keys, registry, criteria, |registry, key, criteria| {
        pane_sort_key(registry, key, criteria, base_indices)
    })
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
    let left_table_name = build_c_string_or_fatal(|value| value.bytes(left.table_name()));
    let right_table_name = build_c_string_or_fatal(|value| value.bytes(right.table_name()));
    // SAFETY: both names are NUL-terminated C strings just built above.
    let same_table = unsafe { strcasecmp(left_table_name.as_ptr(), right_table_name.as_ptr()) == 0 };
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
pub unsafe fn sort_next_order(mut sort_crit: *mut SortCriteria) {
    let mut i: u32 = 0;
    // SAFETY: callers pass an initialized criteria object for the duration of this update.
    let criteria = &mut *sort_crit;
    let order_sequence = criteria.order_seq;
    if order_sequence.is_null() {
        return;
    }
    i = 0 as u32;
    while (*order_sequence.offset(i as isize)).0 != SortOrder::SORT_END.0 {
        if criteria
            .order
            .0
            == (*order_sequence.offset(i as isize)).0
        {
            break;
        }
        i += 1;
    }
    if (*order_sequence.offset(i as isize)).0 == SortOrder::SORT_END.0 {
        i = 0 as u32;
    } else {
        i += 1;
        if (*order_sequence.offset(i as isize)).0 == SortOrder::SORT_END.0 {
            i = 0 as u32;
        }
    }
    criteria.order = *order_sequence.offset(i as isize);
}
pub unsafe fn sort_order_from_string(mut order: *const ::core::ffi::c_char) -> SortOrder {
    if !order.is_null() {
        if strcasecmp(order, b"activity\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return SortOrder::SORT_ACTIVITY;
        }
        if strcasecmp(order, b"creation\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return SortOrder::SORT_CREATION;
        }
        if strcasecmp(order, b"index\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
            || strcasecmp(order, b"key\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
        {
            return SortOrder::SORT_INDEX;
        }
        if strcasecmp(order, b"modifier\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return SortOrder::SORT_MODIFIER;
        }
        if strcasecmp(order, b"name\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
            || strcasecmp(order, b"title\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
        {
            return SortOrder::SORT_NAME;
        }
        if strcasecmp(order, b"order\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return SortOrder::SORT_ORDER;
        }
        if strcasecmp(order, b"size\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return SortOrder::SORT_SIZE;
        }
        if strcasecmp(order, b"z\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return SortOrder::SORT_Z;
        }
    }
    return SortOrder::SORT_END;
}
pub fn sort_order_to_string(mut order: SortOrder) -> *const ::core::ffi::c_char {
    if order.0 == SortOrder::SORT_ACTIVITY.0 {
        return b"activity\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_CREATION.0 {
        return b"creation\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_INDEX.0 {
        return b"index\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_MODIFIER.0 {
        return b"modifier\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_NAME.0 {
        return b"name\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_ORDER.0 {
        return b"order\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_SIZE.0 {
        return b"size\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == SortOrder::SORT_Z.0 {
        return b"z\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return ptr::null();
}
pub unsafe fn sort_would_window_tree_swap(
    sort_crit: *mut SortCriteria,
    wla: *mut WinLink,
    wlb: *mut WinLink,
) -> i32 {
    let criteria = &*sort_crit;
    if criteria.order == SortOrder::SORT_INDEX {
        return 0;
    }
    let left_key = (*wla).key;
    let left_key = left_key.expect("winlink");
    let right_key = (*wlb).key;
    let right_key = right_key.expect("winlink");
    let core = role_core();
    let (left, right) = core.with_registry(|registry| {
        let left = winlink_sort_key(registry, left_key, criteria);
        let right = winlink_sort_key(registry, right_key, criteria);
        (left, right)
    });
    let order = left.cmp(&right);
    (if criteria.reversed != 0 { order.reverse() } else { order } != Ordering::Equal) as i32
}
/// Returns buffer snapshots in tmux's list order, owned by the caller.
pub unsafe fn sort_get_buffers(core: &CoreState, sort_crit: *mut SortCriteria) -> Vec<PasteBuffer> {
    let mut buffers = paste_buffers(core);
    sort_qsort(&mut buffers, &*sort_crit, sort_buffer_cmp);
    buffers
}
/// Returns the attached clients in tmux's list order, owned by the caller.
pub unsafe fn sort_get_clients(sort_crit: *mut SortCriteria) -> Vec<*mut Client> {
    list_by(role_core(), &*sort_crit, client_ranks, ModelRegistry::client)
}
/// Returns the sessions in tmux's list order, owned by the caller.
pub unsafe fn sort_get_sessions(sort_crit: *mut SortCriteria) -> Vec<*mut Session> {
    list_by(role_core(), &*sort_crit, session_ranks, ModelRegistry::session)
}
/// Returns every pane reachable through the session list, owned by the caller.
pub unsafe fn sort_get_panes(sort_crit: *mut SortCriteria) -> Vec<*mut Pane> {
    let core = role_core();
    let base_indices = pane_base_indices(core);
    list_by(
        core,
        &*sort_crit,
        |registry, criteria| pane_ranks(registry, criteria, &base_indices),
        ModelRegistry::pane,
    )
}
/// Returns one session's panes, owned by the caller.
pub unsafe fn sort_get_panes_session(session: *mut Session, sort_crit: *mut SortCriteria) -> Vec<*mut Pane> {
    let session_key = (*session).key;
    let session_key = session_key.expect("registered session");
    let core = role_core();
    let base_indices = pane_base_indices(core);
    list_by(
        core,
        &*sort_crit,
        |registry, criteria| {
            rank_keys(session_pane_keys(registry, session_key), registry, criteria, |registry, key, criteria| {
                pane_sort_key(registry, key, criteria, &base_indices)
            })
        },
        ModelRegistry::pane,
    )
}
/// Returns a window's panes in tmux's list order, owned by the caller.
pub unsafe fn sort_get_panes_window(w: *mut Window, sort_crit: *mut SortCriteria) -> Vec<*mut Pane> {
    let window_key = (*w).key;
    let window_key = window_key.expect("registered window");
    let core = role_core();
    let base_indices = pane_base_indices(core);
    list_by(
        core,
        &*sort_crit,
        |registry, criteria| {
            let panes = registry.window_pane_keys(window_key);
            rank_keys(panes.expect("window panes"), registry, criteria, |registry, key, criteria| {
                pane_sort_key(registry, key, criteria, &base_indices)
            })
        },
        ModelRegistry::pane,
    )
}
/// Returns all linked windows in tmux's list order, owned by the caller.
pub unsafe fn sort_get_winlinks(sort_crit: *mut SortCriteria) -> Vec<*mut WinLink> {
    list_by(role_core(), &*sort_crit, winlink_ranks, ModelRegistry::winlink)
}
/// Returns one session's linked windows in tmux's list order, owned by the caller.
pub unsafe fn sort_get_winlinks_session(s: *mut Session, sort_crit: *mut SortCriteria) -> Vec<*mut WinLink> {
    let session_key = (*s).key;
    let session_key = session_key.expect("registered session");
    list_by(
        role_core(),
        &*sort_crit,
        |registry, criteria| {
            let links = registry.session_winlink_keys(session_key);
            rank_keys(links.expect("session"), registry, criteria, winlink_sort_key)
        },
        ModelRegistry::winlink,
    )
}
/// Returns the bindings in tmux's list order, owned by the caller.
pub fn sort_get_key_bindings(sort_crit: *mut SortCriteria) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for table in KeyTableRef::all() {
        bindings.extend(
            table
                .table()
                .bindings(),
        );
    }
    // SAFETY: callers pass an initialized criteria object for this synchronous sort.
    unsafe { sort_qsort(&mut bindings, &*sort_crit, sort_key_binding_cmp) };
    bindings
}
/// Returns one table's bindings in tmux's list order, owned by the caller.
pub fn sort_get_key_bindings_table(table: &KeyTable, sort_crit: *mut SortCriteria) -> Vec<KeyBinding> {
    let mut bindings = table.bindings();
    // SAFETY: callers pass an initialized criteria object for this synchronous sort.
    unsafe { sort_qsort(&mut bindings, &*sort_crit, sort_key_binding_cmp) };
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_sort_keys_keep_input_order() {
        let mut entries = [(2, 0), (1, 1), (2, 2)];
        let criteria = SortCriteria {
            order: SortOrder::SORT_NAME,
            reversed: 0,
            order_seq: ptr::null_mut(),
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
