use crate::app::paste::{paste_buffer, paste_walk};
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::config::key_bindings::{
    KeyBinding, KeyTable, key_bindings_first, key_bindings_first_table, key_bindings_next,
    key_bindings_next_table,
};
pub use crate::mux::session::session;
use crate::mux::session::{sessions_first, sessions_next};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{window_pane_index, window_pane_zindex, winlinks_first, winlinks_next};
use crate::platform::libc_bindings::{strcasecmp, strcmp};
use crate::platform::xmalloc::xreallocarray;
use std::cmp::Ordering;
use std::ptr;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct sort_order(pub u32);
impl sort_order {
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
pub struct sort_criteria {
    pub order: sort_order,
    pub reversed: i32,
    pub order_seq: *mut sort_order,
}
pub const CLIENT_EXIT: i32 = 0x4 as i32;
pub const CLIENT_SUSPENDED: i32 = 0x40 as i32;
pub const CLIENT_ATTACHED: i32 = 0x80 as i32;
pub const CLIENT_DEAD: i32 = 0x200 as i32;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
unsafe fn sort_qsort<T>(
    list: *mut *mut T,
    len: u32,
    sort_crit: *mut sort_criteria,
    compare: fn(&*mut T, &*mut T, &sort_criteria) -> Ordering,
) {
    if len < 2 || (*sort_crit).order == sort_order::SORT_END {
        return;
    }
    // SAFETY: each caller owns len initialized pointers in its list.
    let entries = unsafe { std::slice::from_raw_parts_mut(list, len as usize) };
    if (*sort_crit).order == sort_order::SORT_ORDER {
        if (*sort_crit).reversed != 0 {
            entries.reverse();
        }
    } else {
        glibc_merge_sort(entries, &mut |a, b| compare(a, b, unsafe { &*sort_crit }));
    }
}
/// The order glibc's qsort gives (msort_with_tmp, glibc 2.39+): split at n / 2, sort both
/// halves, then merge taking the left entry unless it compares greater. Equal to a stable sort
/// for a total order, but C tmux's key binding comparator is not one, so its list order
/// depends on this exact procedure.
fn glibc_merge_sort<T: Copy>(entries: &mut [T], compare: &mut impl FnMut(&T, &T) -> Ordering) {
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
            merged.push(right[j]);
            j += 1;
        } else {
            merged.push(left[i]);
            i += 1;
        }
    }
    merged.extend_from_slice(&left[i..]);
    merged.extend_from_slice(&right[j..]);
    entries.copy_from_slice(&merged);
}
fn sort_buffer_cmp(a: &*mut paste_buffer, b: &*mut paste_buffer, criteria: &sort_criteria) -> Ordering {
    unsafe {
        let left = &**a;
        let right = &**b;
        // Unsigned size subtraction can wrap for large buffers; compare sizes directly.
        let order = match criteria.order {
            sort_order::SORT_CREATION => right
                .order
                .cmp(&left.order),
            sort_order::SORT_SIZE => left
                .size
                .cmp(&right.size),
            _ => Ordering::Equal,
        };
        let order = order.then_with(|| strcmp(left.name, right.name).cmp(&0));
        if criteria.reversed != 0 { order.reverse() } else { order }
    }
}
fn sort_client_cmp(a: &*mut client, b: &*mut client, criteria: &sort_criteria) -> Ordering {
    unsafe {
        let left = &**a;
        let right = &**b;
        // Terminal replies can report arbitrary u32 dimensions; direct comparison remains ordered.
        let order = match criteria.order {
            sort_order::SORT_SIZE => (
                left.tty
                    .width,
                left.tty
                    .height,
            )
                .cmp(&(
                    right
                        .tty
                        .width,
                    right
                        .tty
                        .height,
                )),
            sort_order::SORT_CREATION => (
                left.creation_time
                    .tv_sec,
                left.creation_time
                    .tv_usec,
            )
                .cmp(&(
                    right
                        .creation_time
                        .tv_sec,
                    right
                        .creation_time
                        .tv_usec,
                )),
            sort_order::SORT_ACTIVITY => (
                right
                    .activity_time
                    .tv_sec,
                right
                    .activity_time
                    .tv_usec,
            )
                .cmp(&(
                    left.activity_time
                        .tv_sec,
                    left.activity_time
                        .tv_usec,
                )),
            _ => Ordering::Equal,
        };
        let order = order.then_with(|| strcmp(left.name, right.name).cmp(&0));
        if criteria.reversed != 0 { order.reverse() } else { order }
    }
}
fn sort_session_cmp(a: &*mut session, b: &*mut session, criteria: &sort_criteria) -> Ordering {
    unsafe {
        let left = &**a;
        let right = &**b;
        let order = match criteria.order {
            sort_order::SORT_INDEX => left
                .id
                .get()
                .cmp(
                    &right
                        .id
                        .get(),
                ),
            sort_order::SORT_CREATION => (
                left.creation_time
                    .tv_sec,
                left.creation_time
                    .tv_usec,
            )
                .cmp(&(
                    right
                        .creation_time
                        .tv_sec,
                    right
                        .creation_time
                        .tv_usec,
                )),
            sort_order::SORT_ACTIVITY => (
                right
                    .activity_time
                    .tv_sec,
                right
                    .activity_time
                    .tv_usec,
            )
                .cmp(&(
                    left.activity_time
                        .tv_sec,
                    left.activity_time
                        .tv_usec,
                )),
            _ => Ordering::Equal,
        };
        let order = order.then_with(|| {
            left.name
                .cmp(&right.name)
        });
        if criteria.reversed != 0 { order.reverse() } else { order }
    }
}
fn sort_pane_cmp(a: &*mut window_pane, b: &*mut window_pane, criteria: &sort_criteria) -> Ordering {
    unsafe {
        let left = &**a;
        let right = &**b;
        let order = match criteria.order {
            sort_order::SORT_ACTIVITY => left
                .active_point
                .cmp(&right.active_point),
            sort_order::SORT_CREATION => left
                .id
                .get()
                .cmp(
                    &right
                        .id
                        .get(),
                ),
            sort_order::SORT_SIZE => (left.sx * left.sy).cmp(&(right.sx * right.sy)),
            sort_order::SORT_INDEX | sort_order::SORT_Z => {
                let (mut left_index, mut right_index) = (0, 0);
                if criteria.order == sort_order::SORT_INDEX {
                    window_pane_index(*a, &raw mut left_index);
                    window_pane_index(*b, &raw mut right_index);
                } else {
                    window_pane_zindex(*a, &raw mut left_index);
                    window_pane_zindex(*b, &raw mut right_index);
                }
                left_index.cmp(&right_index)
            }
            _ => Ordering::Equal,
        };
        let order = order.then_with(|| {
            (*left.screen)
                .title
                .cmp(&(*right.screen).title)
        });
        if criteria.reversed != 0 { order.reverse() } else { order }
    }
}
fn sort_winlink_cmp(a: &*mut winlink, b: &*mut winlink, criteria: &sort_criteria) -> Ordering {
    unsafe {
        let left = &**a;
        let right = &**b;
        let left_window = &*(**a).window();
        let right_window = &*(**b).window();
        let order = match criteria.order {
            sort_order::SORT_INDEX => left
                .idx
                .cmp(&right.idx),
            sort_order::SORT_CREATION => (
                left_window
                    .creation_time
                    .tv_sec,
                left_window
                    .creation_time
                    .tv_usec,
            )
                .cmp(&(
                    right_window
                        .creation_time
                        .tv_sec,
                    right_window
                        .creation_time
                        .tv_usec,
                )),
            sort_order::SORT_ACTIVITY => (
                right_window
                    .activity_time
                    .tv_sec,
                right_window
                    .activity_time
                    .tv_usec,
            )
                .cmp(&(
                    left_window
                        .activity_time
                        .tv_sec,
                    left_window
                        .activity_time
                        .tv_usec,
                )),
            sort_order::SORT_SIZE => (left_window.sx * left_window.sy).cmp(&(right_window.sx * right_window.sy)),
            _ => Ordering::Equal,
        };
        let order = order.then_with(|| strcmp(left_window.name, right_window.name).cmp(&0));
        if criteria.reversed != 0 { order.reverse() } else { order }
    }
}
fn sort_key_binding_cmp(a: &*mut KeyBinding, b: &*mut KeyBinding, criteria: &sort_criteria) -> Ordering {
    unsafe {
        let left = &**a;
        let right = &**b;
        // Not a total order, as in C: key differences wrap and are narrowed to int (dropping the
        // modifier bits), and bindings in the same table compare as "greater". The resulting list
        // order comes from glibc's merge sort, which sort_qsort reproduces.
        let same_table = strcasecmp(
            left.table_name()
                .as_ptr(),
            right
                .table_name()
                .as_ptr(),
        ) == 0;
        let mut result = match criteria.order {
            sort_order::SORT_INDEX => u64::from(left.key()).wrapping_sub(u64::from(right.key())) as i32,
            sort_order::SORT_MODIFIER => {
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
            sort_order::SORT_NAME => same_table as i32,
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
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_next_order(mut sort_crit: *mut sort_criteria) {
    let mut i: u32 = 0;
    // SAFETY: callers pass an initialized criteria object for the duration of this update.
    let criteria = &mut *sort_crit;
    let order_sequence = criteria.order_seq;
    if order_sequence.is_null() {
        return;
    }
    i = 0 as u32;
    while (*order_sequence.offset(i as isize)).0 != sort_order::SORT_END.0 {
        if criteria
            .order
            .0
            == (*order_sequence.offset(i as isize)).0
        {
            break;
        }
        i += 1;
    }
    if (*order_sequence.offset(i as isize)).0 == sort_order::SORT_END.0 {
        i = 0 as u32;
    } else {
        i += 1;
        if (*order_sequence.offset(i as isize)).0 == sort_order::SORT_END.0 {
            i = 0 as u32;
        }
    }
    criteria.order = *order_sequence.offset(i as isize);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_order_from_string(mut order: *const ::core::ffi::c_char) -> sort_order {
    if !order.is_null() {
        if strcasecmp(order, b"activity\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return sort_order::SORT_ACTIVITY;
        }
        if strcasecmp(order, b"creation\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return sort_order::SORT_CREATION;
        }
        if strcasecmp(order, b"index\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
            || strcasecmp(order, b"key\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
        {
            return sort_order::SORT_INDEX;
        }
        if strcasecmp(order, b"modifier\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return sort_order::SORT_MODIFIER;
        }
        if strcasecmp(order, b"name\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
            || strcasecmp(order, b"title\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
        {
            return sort_order::SORT_NAME;
        }
        if strcasecmp(order, b"order\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return sort_order::SORT_ORDER;
        }
        if strcasecmp(order, b"size\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return sort_order::SORT_SIZE;
        }
        if strcasecmp(order, b"z\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            return sort_order::SORT_Z;
        }
    }
    return sort_order::SORT_END;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_order_to_string(mut order: sort_order) -> *const ::core::ffi::c_char {
    if order.0 == sort_order::SORT_ACTIVITY.0 {
        return b"activity\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_CREATION.0 {
        return b"creation\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_INDEX.0 {
        return b"index\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_MODIFIER.0 {
        return b"modifier\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_NAME.0 {
        return b"name\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_ORDER.0 {
        return b"order\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_SIZE.0 {
        return b"size\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if order.0 == sort_order::SORT_Z.0 {
        return b"z\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return ptr::null();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_would_window_tree_swap(
    mut sort_crit: *mut sort_criteria,
    mut wla: *mut winlink,
    mut wlb: *mut winlink,
) -> i32 {
    if (*sort_crit)
        .order
        .0
        == sort_order::SORT_INDEX.0
    {
        return 0 as i32;
    }
    return (sort_winlink_cmp(&wla, &wlb, &*sort_crit) != Ordering::Equal) as i32;
}
/// Returns the buffers in tmux's list order, owned by the caller.
pub unsafe fn sort_get_buffers(sort_crit: *mut sort_criteria) -> Vec<*mut paste_buffer> {
    let mut buffers = Vec::new();
    let mut pb = ptr::null_mut();
    loop {
        pb = paste_walk(pb);
        if pb.is_null() {
            break;
        }
        buffers.push(pb);
    }
    sort_qsort(buffers.as_mut_ptr(), buffers.len() as u32, sort_crit, sort_buffer_cmp);
    buffers
}
/// Returns the attached clients in tmux's list order, owned by the caller.
pub unsafe fn sort_get_clients(sort_crit: *mut sort_criteria) -> Vec<*mut client> {
    let mut clients = Vec::new();
    let mut c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 && (*c).flags & CLIENT_ATTACHED as u64 != 0 {
            clients.push(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    sort_qsort(clients.as_mut_ptr(), clients.len() as u32, sort_crit, sort_client_cmp);
    clients
}
/// Returns the sessions in tmux's list order, owned by the caller.
pub unsafe fn sort_get_sessions(sort_crit: *mut sort_criteria) -> Vec<*mut session> {
    let mut sessions = Vec::new();
    let mut s = sessions_first();
    while !s.is_null() {
        sessions.push(s);
        s = sessions_next(s);
    }
    sort_qsort(sessions.as_mut_ptr(), sessions.len() as u32, sort_crit, sort_session_cmp);
    sessions
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes(
    mut n: *mut u32,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut i: u32 = 0;
    static mut l: *mut *mut window_pane = ptr::null_mut();
    static mut lsz: u32 = 0 as u32;
    i = 0 as u32;
    s = sessions_first();
    while !s.is_null() {
        wl = winlinks_first(&raw mut (*s).windows);
        while !wl.is_null() {
            // SAFETY: the session's winlink list contains live registry entries.
            let winlink = &*wl;
            w = winlink.window();
            wp = crate::mux::window::window_pane_first(w);
            while !wp.is_null() {
                if lsz <= i {
                    lsz += 100;
                    l = xreallocarray(l as *mut ::core::ffi::c_void, lsz as usize, size_of::<*mut window_pane>())
                        as *mut *mut window_pane;
                }
                let c2rust_fresh3 = i;
                i += 1;
                *l.offset(c2rust_fresh3 as isize) = wp;
                wp = crate::mux::window::window_pane_next(w, wp);
            }
            wl = winlinks_next(wl);
        }
        s = sessions_next(s);
    }
    sort_qsort(l, i, sort_crit, sort_pane_cmp);
    *n = i;
    return l;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sort_get_panes_session(
    mut s: *mut session,
    mut n: *mut u32,
    mut sort_crit: *mut sort_criteria,
) -> *mut *mut window_pane {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut i: u32 = 0;
    static mut l: *mut *mut window_pane = ptr::null_mut();
    static mut lsz: u32 = 0 as u32;
    i = 0 as u32;
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        // SAFETY: the session's winlink list contains live registry entries.
        let winlink = &*wl;
        w = winlink.window();
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if lsz <= i {
                lsz += 100;
                l = xreallocarray(l as *mut ::core::ffi::c_void, lsz as usize, size_of::<*mut window_pane>())
                    as *mut *mut window_pane;
            }
            let c2rust_fresh4 = i;
            i += 1;
            *l.offset(c2rust_fresh4 as isize) = wp;
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        wl = winlinks_next(wl);
    }
    sort_qsort(l, i, sort_crit, sort_pane_cmp);
    *n = i;
    return l;
}
/// Returns a window's panes in tmux's list order, owned by the caller.
pub unsafe fn sort_get_panes_window(w: *mut window, sort_crit: *mut sort_criteria) -> Vec<*mut window_pane> {
    let mut panes = Vec::new();
    let mut wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        panes.push(wp);
        wp = crate::mux::window::window_pane_next(w, wp);
    }
    sort_qsort(panes.as_mut_ptr(), panes.len() as u32, sort_crit, sort_pane_cmp);
    panes
}
/// Returns all linked windows in tmux's list order, owned by the caller.
pub unsafe fn sort_get_winlinks(sort_crit: *mut sort_criteria) -> Vec<*mut winlink> {
    let mut winlinks = Vec::new();
    let mut s = sessions_first();
    while !s.is_null() {
        let mut wl = winlinks_first(&raw mut (*s).windows);
        while !wl.is_null() {
            winlinks.push(wl);
            wl = winlinks_next(wl);
        }
        s = sessions_next(s);
    }
    sort_qsort(winlinks.as_mut_ptr(), winlinks.len() as u32, sort_crit, sort_winlink_cmp);
    winlinks
}
/// Returns one session's linked windows in tmux's list order, owned by the caller.
pub unsafe fn sort_get_winlinks_session(s: *mut session, sort_crit: *mut sort_criteria) -> Vec<*mut winlink> {
    let mut winlinks = Vec::new();
    let mut wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        winlinks.push(wl);
        wl = winlinks_next(wl);
    }
    sort_qsort(winlinks.as_mut_ptr(), winlinks.len() as u32, sort_crit, sort_winlink_cmp);
    winlinks
}
/// Returns the bindings in tmux's list order, owned by the caller until it finishes listing.
pub unsafe fn sort_get_key_bindings(sort_crit: *mut sort_criteria) -> Vec<*mut KeyBinding> {
    let mut bindings = Vec::new();
    let mut table = key_bindings_first_table();
    while !table.is_null() {
        let mut bd = key_bindings_first(table);
        while !bd.is_null() {
            bindings.push(bd);
            bd = key_bindings_next(table, bd);
        }
        table = key_bindings_next_table(table);
    }
    sort_qsort(bindings.as_mut_ptr(), bindings.len() as u32, sort_crit, sort_key_binding_cmp);
    bindings
}
/// Returns one table's bindings in tmux's list order, owned by the caller.
pub unsafe fn sort_get_key_bindings_table(
    table: *mut KeyTable,
    sort_crit: *mut sort_criteria,
) -> Vec<*mut KeyBinding> {
    let mut bindings = Vec::new();
    let mut bd = key_bindings_first(table);
    while !bd.is_null() {
        bindings.push(bd);
        bd = key_bindings_next(table, bd);
    }
    sort_qsort(bindings.as_mut_ptr(), bindings.len() as u32, sort_crit, sort_key_binding_cmp);
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_sort_keys_keep_input_order() {
        let mut first = (2, 0);
        let mut second = (1, 1);
        let mut third = (2, 2);
        let mut entries = [&raw mut first, &raw mut second, &raw mut third];
        let mut criteria = sort_criteria {
            order: sort_order::SORT_NAME,
            reversed: 0,
            order_seq: ptr::null_mut(),
        };
        unsafe {
            sort_qsort(entries.as_mut_ptr(), 3, &raw mut criteria, |a, b, _| {
                (**a)
                    .0
                    .cmp(&(**b).0)
            });
        }
        let ids: Vec<_> = entries
            .iter()
            .map(|entry| unsafe { (**entry).1 })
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
