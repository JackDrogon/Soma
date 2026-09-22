use crate::app::server_client::client;
use crate::app::{core::CoreHandle, driver::IoContext};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::format::{
    format_create_no_jobs, format_defaults, format_expand, format_free, format_true,
};
use crate::mux::model::MonitorKey;
pub use crate::mux::session::session;
use crate::mux::session::{session_find_by_id, sessions, sessions_RB_MINMAX};
pub use crate::mux::window::{window, window_pane, winlink, winlinks};
use crate::mux::window::{window_find_by_id, window_pane_find_by_id};
use crate::mux::{PaneId, WindowId};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut current_time: time_t;
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn session_add_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn session_remove_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
use crate::platform::libc_bindings::{free, sscanf, strchr, strcmp};
pub use crate::platform::libc_bindings::{time_t, u_int};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Bound;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct monitor_type(pub ::core::ffi::c_uint);
impl monitor_type {
    pub const MONITOR_SESSION: Self = Self(0);
    pub const MONITOR_PANE: Self = Self(1);
    pub const MONITOR_ALL_PANES: Self = Self(2);
    pub const MONITOR_WINDOW: Self = Self(3);
    pub const MONITOR_ALL_WINDOWS: Self = Self(4);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_change {
    pub name: *const ::core::ffi::c_char,
    pub value: *const ::core::ffi::c_char,
    pub last: *const ::core::ffi::c_char,
    pub c: *mut client,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub wp: *mut window_pane,
}
pub type monitor_cb =
    Option<unsafe extern "C" fn(*mut monitor_change, *mut ::core::ffi::c_void) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_set {
    pub client: *mut client,
    pub session: *mut session,
    pub cb: monitor_cb,
    pub data: *mut ::core::ffi::c_void,
    pub items: monitor_items,
    pub(crate) core: CoreHandle,
    pub(crate) key: Option<MonitorKey>,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub generation: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_items {
    pub rbh_root: *mut monitor_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_item {
    pub name: *mut ::core::ffi::c_char,
    pub format: *mut ::core::ffi::c_char,
    pub r#type: monitor_type,
    pub id: u_int,
    pub flags: ::core::ffi::c_int,
    pub last: *mut ::core::ffi::c_char,
    pub panes: monitor_panes,
    pub windows: monitor_windows,
    pub fire_count: u_int,
    pub fire_time: time_t,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub rbe_left: *mut monitor_item,
    pub rbe_right: *mut monitor_item,
    pub rbe_parent: *mut monitor_item,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_windows {
    pub rbh_root: *mut monitor_window,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_window {
    pub window: u_int,
    pub idx: u_int,
    pub last: *mut ::core::ffi::c_char,
    pub generation: u_int,
    pub entry: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub rbe_left: *mut monitor_window,
    pub rbe_right: *mut monitor_window,
    pub rbe_parent: *mut monitor_window,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_panes {
    pub rbh_root: *mut monitor_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_pane {
    pub pane: u_int,
    pub idx: u_int,
    pub last: *mut ::core::ffi::c_char,
    pub generation: u_int,
    pub entry: C2Rust_Unnamed_37,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub rbe_left: *mut monitor_pane,
    pub rbe_right: *mut monitor_pane,
    pub rbe_parent: *mut monitor_pane,
    pub rbe_color: ::core::ffi::c_int,
}
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const MONITOR_NOTIFY_INITIAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MONITOR_NOTIFY_TRUE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
unsafe extern "C" fn monitor_get_session(mut ms: *mut monitor_set) -> *mut session {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if !(*ms).client.is_null() {
        return (*(*ms).client).session;
    }
    s = (*ms).session;
    if s.is_null() {
        return sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    }
    if session_find_by_id((*s).id) != s {
        return ::core::ptr::null_mut::<session>();
    }
    return s;
}
unsafe extern "C" fn monitor_create_formats(
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) -> *mut format_tree {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    ft = format_create_no_jobs(
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        0 as ::core::ffi::c_int,
        FORMAT_NOJOBS,
    );
    format_defaults(ft, c, s, wl, wp);
    return ft;
}
#[derive(Clone, Copy)]
struct CStrKey(*const ::core::ffi::c_char);
impl PartialEq for CStrKey {
    fn eq(&self, other: &Self) -> bool {
        unsafe { strcmp(self.0, other.0) == 0 }
    }
}
impl Eq for CStrKey {}
impl Ord for CStrKey {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe { strcmp(self.0, other.0) }.cmp(&0)
    }
}
impl PartialOrd for CStrKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MonitorPaneKey {
    pane: u_int,
    idx: u_int,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MonitorWindowKey {
    window: u_int,
    idx: u_int,
}

static mut MONITOR_ITEM_TREES: BTreeMap<usize, BTreeMap<CStrKey, *mut monitor_item>> =
    BTreeMap::new();
static mut MONITOR_ITEM_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
static mut MONITOR_PANE_TREES: BTreeMap<usize, BTreeMap<MonitorPaneKey, *mut monitor_pane>> =
    BTreeMap::new();
static mut MONITOR_PANE_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
static mut MONITOR_WINDOW_TREES: BTreeMap<usize, BTreeMap<MonitorWindowKey, *mut monitor_window>> =
    BTreeMap::new();
static mut MONITOR_WINDOW_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe fn monitor_items_empty(head: *mut monitor_items) -> ::core::ffi::c_int {
    (*(&raw mut MONITOR_ITEM_TREES))
        .get(&(head as usize))
        .is_none_or(|tree| tree.is_empty()) as ::core::ffi::c_int
}

unsafe fn monitor_pane_key(elm: *mut monitor_pane) -> MonitorPaneKey {
    MonitorPaneKey {
        pane: (*elm).pane,
        idx: (*elm).idx,
    }
}

unsafe fn monitor_window_key(elm: *mut monitor_window) -> MonitorWindowKey {
    MonitorWindowKey {
        window: (*elm).window,
        idx: (*elm).idx,
    }
}

unsafe extern "C" fn monitor_items_RB_FIND(
    mut head: *mut monitor_items,
    mut elm: *mut monitor_item,
) -> *mut monitor_item {
    return (*(&raw mut MONITOR_ITEM_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&CStrKey((*elm).name)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_items_RB_MINMAX(
    mut head: *mut monitor_items,
    mut val: ::core::ffi::c_int,
) -> *mut monitor_item {
    let Some(tree) = (*(&raw mut MONITOR_ITEM_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_items_RB_NEXT(mut elm: *mut monitor_item) -> *mut monitor_item {
    let Some(head) = (*(&raw mut MONITOR_ITEM_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut MONITOR_ITEM_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(CStrKey((*elm).name)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_items_RB_REMOVE(
    mut head: *mut monitor_items,
    mut elm: *mut monitor_item,
) -> *mut monitor_item {
    (*(&raw mut MONITOR_ITEM_OWNER)).remove(&(elm as usize));
    let trees = &raw mut MONITOR_ITEM_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&CStrKey((*elm).name));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn monitor_items_RB_INSERT(
    mut head: *mut monitor_items,
    mut elm: *mut monitor_item,
) -> *mut monitor_item {
    let tree = (*(&raw mut MONITOR_ITEM_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut MONITOR_ITEM_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<monitor_item>();
}
unsafe extern "C" fn monitor_panes_RB_INSERT(
    mut head: *mut monitor_panes,
    mut elm: *mut monitor_pane,
) -> *mut monitor_pane {
    let tree = (*(&raw mut MONITOR_PANE_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(monitor_pane_key(elm)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut MONITOR_PANE_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<monitor_pane>();
}
unsafe extern "C" fn monitor_panes_RB_FIND(
    mut head: *mut monitor_panes,
    mut elm: *mut monitor_pane,
) -> *mut monitor_pane {
    return (*(&raw mut MONITOR_PANE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&monitor_pane_key(elm)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_panes_RB_MINMAX(
    mut head: *mut monitor_panes,
    mut val: ::core::ffi::c_int,
) -> *mut monitor_pane {
    let Some(tree) = (*(&raw mut MONITOR_PANE_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_panes_RB_NEXT(mut elm: *mut monitor_pane) -> *mut monitor_pane {
    let Some(head) = (*(&raw mut MONITOR_PANE_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut MONITOR_PANE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(monitor_pane_key(elm)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_panes_RB_REMOVE(
    mut head: *mut monitor_panes,
    mut elm: *mut monitor_pane,
) -> *mut monitor_pane {
    (*(&raw mut MONITOR_PANE_OWNER)).remove(&(elm as usize));
    let trees = &raw mut MONITOR_PANE_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&monitor_pane_key(elm));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn monitor_windows_RB_NEXT(mut elm: *mut monitor_window) -> *mut monitor_window {
    let Some(head) = (*(&raw mut MONITOR_WINDOW_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut MONITOR_WINDOW_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(monitor_window_key(elm)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_windows_RB_FIND(
    mut head: *mut monitor_windows,
    mut elm: *mut monitor_window,
) -> *mut monitor_window {
    return (*(&raw mut MONITOR_WINDOW_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&monitor_window_key(elm)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_windows_RB_MINMAX(
    mut head: *mut monitor_windows,
    mut val: ::core::ffi::c_int,
) -> *mut monitor_window {
    let Some(tree) = (*(&raw mut MONITOR_WINDOW_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn monitor_windows_RB_INSERT(
    mut head: *mut monitor_windows,
    mut elm: *mut monitor_window,
) -> *mut monitor_window {
    let tree = (*(&raw mut MONITOR_WINDOW_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(monitor_window_key(elm)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut MONITOR_WINDOW_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<monitor_window>();
}
unsafe extern "C" fn monitor_windows_RB_REMOVE(
    mut head: *mut monitor_windows,
    mut elm: *mut monitor_window,
) -> *mut monitor_window {
    (*(&raw mut MONITOR_WINDOW_OWNER)).remove(&(elm as usize));
    let trees = &raw mut MONITOR_WINDOW_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&monitor_window_key(elm));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn monitor_free_item(mut ms: *mut monitor_set, mut me: *mut monitor_item) {
    let mut mp: *mut monitor_pane = ::core::ptr::null_mut::<monitor_pane>();
    let mut mp1: *mut monitor_pane = ::core::ptr::null_mut::<monitor_pane>();
    let mut mw: *mut monitor_window = ::core::ptr::null_mut::<monitor_window>();
    let mut mw1: *mut monitor_window = ::core::ptr::null_mut::<monitor_window>();
    mp = monitor_panes_RB_MINMAX(&raw mut (*me).panes, RB_NEGINF);
    while !mp.is_null() && {
        mp1 = monitor_panes_RB_NEXT(mp);
        1 as ::core::ffi::c_int != 0
    } {
        monitor_panes_RB_REMOVE(&raw mut (*me).panes, mp);
        free((*mp).last as *mut ::core::ffi::c_void);
        drop(Box::from_raw(mp));
        mp = mp1;
    }
    mw = monitor_windows_RB_MINMAX(&raw mut (*me).windows, RB_NEGINF);
    while !mw.is_null() && {
        mw1 = monitor_windows_RB_NEXT(mw);
        1 as ::core::ffi::c_int != 0
    } {
        monitor_windows_RB_REMOVE(&raw mut (*me).windows, mw);
        free((*mw).last as *mut ::core::ffi::c_void);
        drop(Box::from_raw(mw));
        mw = mw1;
    }
    free((*me).last as *mut ::core::ffi::c_void);
    monitor_items_RB_REMOVE(&raw mut (*ms).items, me);
    free((*me).name as *mut ::core::ffi::c_void);
    free((*me).format as *mut ::core::ffi::c_void);
    drop(Box::from_raw(me));
}
unsafe extern "C" fn monitor_report(
    mut ms: *mut monitor_set,
    mut me: *mut monitor_item,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut value: *const ::core::ffi::c_char,
    mut last: *const ::core::ffi::c_char,
) {
    let mut change: monitor_change = monitor_change {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        value: ::core::ptr::null::<::core::ffi::c_char>(),
        last: ::core::ptr::null::<::core::ffi::c_char>(),
        c: ::core::ptr::null_mut::<client>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
    };
    log_debug(
        b"%s: %s changed to %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"monitor_report\0".as_ptr() as *const ::core::ffi::c_char,
        (*me).name,
        value,
    );
    (*me).fire_count = (*me).fire_count.wrapping_add(1);
    (*me).fire_time = current_time;
    change.name = (*me).name;
    change.value = value;
    change.last = last;
    change.c = (*ms).client;
    change.s = s;
    change.wl = wl;
    change.wp = wp;
    (*ms).cb.expect("non-null function pointer")(&raw mut change, (*ms).data);
}
unsafe extern "C" fn monitor_check_value(
    mut ms: *mut monitor_set,
    mut me: *mut monitor_item,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut value: *mut ::core::ffi::c_char,
    mut last: *mut *mut ::core::ffi::c_char,
) {
    if (*last).is_null() {
        *last = value;
        if (*me).flags & MONITOR_NOTIFY_INITIAL != 0
            && (!(*me).flags & MONITOR_NOTIFY_TRUE != 0 || format_true(value) != 0)
        {
            monitor_report(
                ms,
                me,
                s,
                wl,
                wp,
                value,
                ::core::ptr::null::<::core::ffi::c_char>(),
            );
        }
        return;
    }
    if strcmp(value, *last) == 0 as ::core::ffi::c_int {
        free(value as *mut ::core::ffi::c_void);
        return;
    }
    if !(*me).flags & MONITOR_NOTIFY_TRUE != 0 || format_true(value) != 0 {
        monitor_report(ms, me, s, wl, wp, value, *last);
    }
    free(*last as *mut ::core::ffi::c_void);
    *last = value;
}
unsafe extern "C" fn monitor_check_session(
    mut ms: *mut monitor_set,
    mut me: *mut monitor_item,
    mut ft: *mut format_tree,
) {
    let mut s: *mut session = monitor_get_session(ms);
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    value = format_expand(ft, (*me).format);
    monitor_check_value(
        ms,
        me,
        s,
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
        value,
        &raw mut (*me).last,
    );
}
unsafe extern "C" fn monitor_check_pane(mut ms: *mut monitor_set, mut me: *mut monitor_item) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mp: *mut monitor_pane = ::core::ptr::null_mut::<monitor_pane>();
    let mut find: monitor_pane = monitor_pane {
        pane: 0,
        idx: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        generation: 0,
        entry: C2Rust_Unnamed_37 {
            rbe_left: ::core::ptr::null_mut::<monitor_pane>(),
            rbe_right: ::core::ptr::null_mut::<monitor_pane>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_pane>(),
            rbe_color: 0,
        },
    };
    wp = window_pane_find_by_id(PaneId::new((*me).id));
    if wp.is_null() || (*wp).fd == -1 as ::core::ffi::c_int {
        return;
    }
    w = (*wp).window as *mut window;
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).session == s {
            ft = monitor_create_formats(c, s, wl, wp);
            value = format_expand(ft, (*me).format);
            format_free(ft);
            find.pane = (*wp).id.get();
            find.idx = (*wl).idx as u_int;
            mp = monitor_panes_RB_FIND(&raw mut (*me).panes, &raw mut find);
            if mp.is_null() {
                mp = Box::into_raw(Box::new(monitor_pane {
                    pane: (*wp).id.get(),
                    idx: (*wl).idx as u_int,
                    last: ::core::ptr::null_mut(),
                    generation: 0,
                    entry: C2Rust_Unnamed_37 {
                        rbe_left: ::core::ptr::null_mut(),
                        rbe_right: ::core::ptr::null_mut(),
                        rbe_parent: ::core::ptr::null_mut(),
                        rbe_color: 0,
                    },
                }));
                monitor_panes_RB_INSERT(&raw mut (*me).panes, mp);
            }
            monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
        }
        wl = (*wl).wentry.tqe_next;
    }
}
unsafe extern "C" fn monitor_check_all_panes_one(
    mut ms: *mut monitor_set,
    mut me: *mut monitor_item,
    mut ft: *mut format_tree,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) {
    let mut s: *mut session = monitor_get_session(ms);
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mp: *mut monitor_pane = ::core::ptr::null_mut::<monitor_pane>();
    let mut find: monitor_pane = monitor_pane {
        pane: 0,
        idx: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        generation: 0,
        entry: C2Rust_Unnamed_37 {
            rbe_left: ::core::ptr::null_mut::<monitor_pane>(),
            rbe_right: ::core::ptr::null_mut::<monitor_pane>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_pane>(),
            rbe_color: 0,
        },
    };
    value = format_expand(ft, (*me).format);
    find.pane = (*wp).id.get();
    find.idx = (*wl).idx as u_int;
    mp = monitor_panes_RB_FIND(&raw mut (*me).panes, &raw mut find);
    if mp.is_null() {
        mp = Box::into_raw(Box::new(monitor_pane {
            pane: (*wp).id.get(),
            idx: (*wl).idx as u_int,
            last: ::core::ptr::null_mut(),
            generation: 0,
            entry: C2Rust_Unnamed_37 {
                rbe_left: ::core::ptr::null_mut(),
                rbe_right: ::core::ptr::null_mut(),
                rbe_parent: ::core::ptr::null_mut(),
                rbe_color: 0,
            },
        }));
        monitor_panes_RB_INSERT(&raw mut (*me).panes, mp);
    }
    (*mp).generation = (*ms).generation;
    monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
}
unsafe extern "C" fn monitor_sweep_all_panes(mut me: *mut monitor_item, mut generation: u_int) {
    let mut mp: *mut monitor_pane = ::core::ptr::null_mut::<monitor_pane>();
    let mut mp1: *mut monitor_pane = ::core::ptr::null_mut::<monitor_pane>();
    mp = monitor_panes_RB_MINMAX(&raw mut (*me).panes, RB_NEGINF);
    while !mp.is_null() && {
        mp1 = monitor_panes_RB_NEXT(mp);
        1 as ::core::ffi::c_int != 0
    } {
        if (*mp).generation != generation {
            monitor_panes_RB_REMOVE(&raw mut (*me).panes, mp);
            free((*mp).last as *mut ::core::ffi::c_void);
            drop(Box::from_raw(mp));
        }
        mp = mp1;
    }
}
unsafe extern "C" fn monitor_check_window(mut ms: *mut monitor_set, mut me: *mut monitor_item) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mw: *mut monitor_window = ::core::ptr::null_mut::<monitor_window>();
    let mut find: monitor_window = monitor_window {
        window: 0,
        idx: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        generation: 0,
        entry: C2Rust_Unnamed_36 {
            rbe_left: ::core::ptr::null_mut::<monitor_window>(),
            rbe_right: ::core::ptr::null_mut::<monitor_window>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_window>(),
            rbe_color: 0,
        },
    };
    w = window_find_by_id(WindowId::new((*me).id));
    if w.is_null() {
        return;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).session == s {
            ft = monitor_create_formats(c, s, wl, ::core::ptr::null_mut::<window_pane>());
            value = format_expand(ft, (*me).format);
            format_free(ft);
            find.window = (*w).id.get();
            find.idx = (*wl).idx as u_int;
            mw = monitor_windows_RB_FIND(&raw mut (*me).windows, &raw mut find);
            if mw.is_null() {
                mw = Box::into_raw(Box::new(monitor_window {
                    window: (*w).id.get(),
                    idx: (*wl).idx as u_int,
                    last: ::core::ptr::null_mut(),
                    generation: 0,
                    entry: C2Rust_Unnamed_36 {
                        rbe_left: ::core::ptr::null_mut(),
                        rbe_right: ::core::ptr::null_mut(),
                        rbe_parent: ::core::ptr::null_mut(),
                        rbe_color: 0,
                    },
                }));
                monitor_windows_RB_INSERT(&raw mut (*me).windows, mw);
            }
            monitor_check_value(
                ms,
                me,
                s,
                wl,
                ::core::ptr::null_mut::<window_pane>(),
                value,
                &raw mut (*mw).last,
            );
        }
        wl = (*wl).wentry.tqe_next;
    }
}
unsafe extern "C" fn monitor_check_all_windows_one(
    mut ms: *mut monitor_set,
    mut me: *mut monitor_item,
    mut ft: *mut format_tree,
    mut wl: *mut winlink,
) {
    let mut s: *mut session = monitor_get_session(ms);
    let mut w: *mut window = (*wl).window;
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mw: *mut monitor_window = ::core::ptr::null_mut::<monitor_window>();
    let mut find: monitor_window = monitor_window {
        window: 0,
        idx: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        generation: 0,
        entry: C2Rust_Unnamed_36 {
            rbe_left: ::core::ptr::null_mut::<monitor_window>(),
            rbe_right: ::core::ptr::null_mut::<monitor_window>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_window>(),
            rbe_color: 0,
        },
    };
    value = format_expand(ft, (*me).format);
    find.window = (*w).id.get();
    find.idx = (*wl).idx as u_int;
    mw = monitor_windows_RB_FIND(&raw mut (*me).windows, &raw mut find);
    if mw.is_null() {
        mw = Box::into_raw(Box::new(monitor_window {
            window: (*w).id.get(),
            idx: (*wl).idx as u_int,
            last: ::core::ptr::null_mut(),
            generation: 0,
            entry: C2Rust_Unnamed_36 {
                rbe_left: ::core::ptr::null_mut(),
                rbe_right: ::core::ptr::null_mut(),
                rbe_parent: ::core::ptr::null_mut(),
                rbe_color: 0,
            },
        }));
        monitor_windows_RB_INSERT(&raw mut (*me).windows, mw);
    }
    (*mw).generation = (*ms).generation;
    monitor_check_value(
        ms,
        me,
        s,
        wl,
        ::core::ptr::null_mut::<window_pane>(),
        value,
        &raw mut (*mw).last,
    );
}
unsafe extern "C" fn monitor_sweep_all_windows(mut me: *mut monitor_item, mut generation: u_int) {
    let mut mw: *mut monitor_window = ::core::ptr::null_mut::<monitor_window>();
    let mut mw1: *mut monitor_window = ::core::ptr::null_mut::<monitor_window>();
    mw = monitor_windows_RB_MINMAX(&raw mut (*me).windows, RB_NEGINF);
    while !mw.is_null() && {
        mw1 = monitor_windows_RB_NEXT(mw);
        1 as ::core::ffi::c_int != 0
    } {
        if (*mw).generation != generation {
            monitor_windows_RB_REMOVE(&raw mut (*me).windows, mw);
            free((*mw).last as *mut ::core::ffi::c_void);
            drop(Box::from_raw(mw));
        }
        mw = mw1;
    }
}
unsafe extern "C" fn monitor_check_sessions(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut me1: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    ft = monitor_create_formats(
        c,
        s,
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
    while !me.is_null() && {
        me1 = monitor_items_RB_NEXT(me);
        1 as ::core::ffi::c_int != 0
    } {
        if (*me).r#type.0 == monitor_type::MONITOR_SESSION.0 {
            monitor_check_session(ms, me, ft);
        }
        me = me1;
    }
    format_free(ft);
}
unsafe extern "C" fn monitor_check_panes_windows(mut ms: *mut monitor_set) {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut me1: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
    while !me.is_null() && {
        me1 = monitor_items_RB_NEXT(me);
        1 as ::core::ffi::c_int != 0
    } {
        match (*me).r#type {
            monitor_type::MONITOR_PANE => {
                monitor_check_pane(ms, me);
            }
            monitor_type::MONITOR_WINDOW => {
                monitor_check_window(ms, me);
            }
            monitor_type::MONITOR_SESSION
            | monitor_type::MONITOR_ALL_PANES
            | monitor_type::MONITOR_ALL_WINDOWS
            | _ => {}
        }
        me = me1;
    }
}
unsafe extern "C" fn monitor_check_all_panes(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut me1: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    (*ms).generation = (*ms).generation.wrapping_add(1);
    if (*ms).generation == 0 as u_int {
        (*ms).generation = 1 as u_int;
    }
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        wp = (*(*wl).window).panes.tqh_first;
        while !wp.is_null() {
            ft = monitor_create_formats(c, s, wl, wp);
            me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
            while !me.is_null() && {
                me1 = monitor_items_RB_NEXT(me);
                1 as ::core::ffi::c_int != 0
            } {
                if (*me).r#type.0 == monitor_type::MONITOR_ALL_PANES.0 {
                    monitor_check_all_panes_one(ms, me, ft, wl, wp);
                }
                me = me1;
            }
            format_free(ft);
            wp = (*wp).entry.tqe_next;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
    while !me.is_null() && {
        me1 = monitor_items_RB_NEXT(me);
        1 as ::core::ffi::c_int != 0
    } {
        if (*me).r#type.0 == monitor_type::MONITOR_ALL_PANES.0 {
            monitor_sweep_all_panes(me, (*ms).generation);
        }
        me = me1;
    }
}
unsafe extern "C" fn monitor_check_all_windows(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut me1: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    (*ms).generation = (*ms).generation.wrapping_add(1);
    if (*ms).generation == 0 as u_int {
        (*ms).generation = 1 as u_int;
    }
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        ft = monitor_create_formats(c, s, wl, ::core::ptr::null_mut::<window_pane>());
        me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
        while !me.is_null() && {
            me1 = monitor_items_RB_NEXT(me);
            1 as ::core::ffi::c_int != 0
        } {
            if (*me).r#type.0 == monitor_type::MONITOR_ALL_WINDOWS.0 {
                monitor_check_all_windows_one(ms, me, ft, wl);
            }
            me = me1;
        }
        format_free(ft);
        wl = winlinks_RB_NEXT(wl);
    }
    me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
    while !me.is_null() && {
        me1 = monitor_items_RB_NEXT(me);
        1 as ::core::ffi::c_int != 0
    } {
        if (*me).r#type.0 == monitor_type::MONITOR_ALL_WINDOWS.0 {
            monitor_sweep_all_windows(me, (*ms).generation);
        }
        me = me1;
    }
}
unsafe fn monitor_arm(ms: *mut monitor_set) {
    let owner = DeadlineOwner::Monitor((*ms).key.expect("registered monitor missing key"));
    if (*ms)
        .core
        .is_armed(owner, DeadlineKind::MonitorSubscriptions)
    {
        return;
    }
    (*ms)
        .core
        .try_arm(
            owner,
            DeadlineKind::MonitorSubscriptions,
            (*ms).deadline_order,
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
}

unsafe fn monitor_timer(mut ms: *mut monitor_set) {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut have_session: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut have_all_panes: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut have_all_windows: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    log_debug(
        b"%s: timer fired\0".as_ptr() as *const ::core::ffi::c_char,
        b"monitor_timer\0".as_ptr() as *const ::core::ffi::c_char,
    );
    monitor_arm(ms);
    if monitor_get_session(ms).is_null() {
        return;
    }
    me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
    while !me.is_null() {
        match (*me).r#type {
            monitor_type::MONITOR_SESSION => {
                have_session = 1 as ::core::ffi::c_int;
            }
            monitor_type::MONITOR_ALL_PANES => {
                have_all_panes = 1 as ::core::ffi::c_int;
            }
            monitor_type::MONITOR_ALL_WINDOWS => {
                have_all_windows = 1 as ::core::ffi::c_int;
            }
            monitor_type::MONITOR_PANE | monitor_type::MONITOR_WINDOW | _ => {}
        }
        me = monitor_items_RB_NEXT(me);
    }
    if have_session != 0 {
        monitor_check_sessions(ms);
    }
    monitor_check_panes_windows(ms);
    if have_all_panes != 0 {
        monitor_check_all_panes(ms);
    }
    if have_all_windows != 0 {
        monitor_check_all_windows(ms);
    }
}
unsafe fn monitor_create(
    core: CoreHandle,
    client: *mut client,
    session: *mut session,
    mut cb: monitor_cb,
    mut data: *mut ::core::ffi::c_void,
) -> *mut monitor_set {
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| fatalx(b"monitor deadline order exhausted\0".as_ptr().cast()));
    let mut owner = Box::new(monitor_set {
        client,
        session,
        cb,
        data,
        items: monitor_items {
            rbh_root: ::core::ptr::null_mut(),
        },
        core,
        key: None,
        deadline_order,
        generation: 0,
    });
    let ms = owner.as_mut() as *mut monitor_set;
    let key = core.with_registry(|registry| {
        let key = registry
            .try_insert_monitor(owner)
            .unwrap_or_else(|_| fatalx(b"monitor registry full\0".as_ptr().cast()));
        registry
            .monitor_mut(key)
            .expect("newly registered monitor disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*ms).key, Some(key));
    return ms;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_create_client(
    mut c: *mut client,
    mut cb: monitor_cb,
    mut data: *mut ::core::ffi::c_void,
) -> *mut monitor_set {
    let core = (*c)
        .core_handle
        .expect("monitor client missing core handle");
    monitor_create(core, c, ::core::ptr::null_mut(), cb, data)
}
pub(crate) unsafe fn monitor_create_session(
    mut s: *mut session,
    core: CoreHandle,
    mut cb: monitor_cb,
    mut data: *mut ::core::ffi::c_void,
) -> *mut monitor_set {
    if !s.is_null() {
        session_add_ref(
            s,
            b"monitor_create_session\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    monitor_create(core, ::core::ptr::null_mut(), s, cb, data)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_destroy(mut ms: *mut monitor_set) {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut me1: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    if !ms.is_null() {
        let core = (*ms).core;
        let key = (*ms).key.expect("registered monitor missing key");
        core.remove_deadline_owner(DeadlineOwner::Monitor(key));
        let mut owner = core
            .with_registry(|registry| registry.remove_monitor(key))
            .expect("registered monitor disappeared before destroy");
        ms = owner.as_mut();
        me = monitor_items_RB_MINMAX(&raw mut (*ms).items, RB_NEGINF);
        while !me.is_null() && {
            me1 = monitor_items_RB_NEXT(me);
            1 as ::core::ffi::c_int != 0
        } {
            monitor_free_item(ms, me);
            me = me1;
        }
        if !(*ms).session.is_null() {
            session_remove_ref(
                (*ms).session,
                b"monitor_destroy\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        drop(owner);
    }
}

pub(crate) unsafe fn monitor_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::Monitor(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::MonitorSubscriptions {
        return;
    }
    let ms = io.core_handle().with_registry(|registry| {
        registry
            .monitor_mut(key)
            .map(|monitor| monitor as *mut monitor_set)
    });
    if let Some(ms) = ms {
        monitor_timer(ms);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_parse(
    mut value: *const ::core::ffi::c_char,
    mut name: *mut *mut ::core::ffi::c_char,
    mut r#type: *mut monitor_type,
    mut id: *mut ::core::ffi::c_int,
    mut format: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut what: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut split: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    copy = xstrdup(value);
    *id = -1 as ::core::ffi::c_int;
    what = strchr(copy, ':' as ::core::ffi::c_int);
    '_fail: {
        if !what.is_null() {
            let c2rust_fresh0 = what;
            what = what.offset(1);
            *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
            split = strchr(what, ':' as ::core::ffi::c_int);
            if !split.is_null() {
                let c2rust_fresh1 = split;
                split = split.offset(1);
                *c2rust_fresh1 = '\0' as ::core::ffi::c_char;
                if strcmp(what, b"%*\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_ALL_PANES;
                } else if sscanf(what, b"%%%d\0".as_ptr() as *const ::core::ffi::c_char, id)
                    == 1 as ::core::ffi::c_int
                    && *id >= 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_PANE;
                } else if strcmp(what, b"@*\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_ALL_WINDOWS;
                } else if sscanf(what, b"@%d\0".as_ptr() as *const ::core::ffi::c_char, id)
                    == 1 as ::core::ffi::c_int
                    && *id >= 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_WINDOW;
                } else if *what as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                    *r#type = monitor_type::MONITOR_SESSION;
                } else {
                    break '_fail;
                }
                *name = xstrdup(copy);
                *format = xstrdup(split);
                free(copy as *mut ::core::ffi::c_void);
                return 0 as ::core::ffi::c_int;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_add(
    mut ms: *mut monitor_set,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: ::core::ffi::c_int,
    mut format: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
) {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut find: monitor_item = monitor_item {
        name: name as *mut ::core::ffi::c_char,
        format: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        r#type: monitor_type::MONITOR_SESSION,
        id: 0,
        flags: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        panes: monitor_panes {
            rbh_root: ::core::ptr::null_mut::<monitor_pane>(),
        },
        windows: monitor_windows {
            rbh_root: ::core::ptr::null_mut::<monitor_window>(),
        },
        fire_count: 0,
        fire_time: 0,
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<monitor_item>(),
            rbe_right: ::core::ptr::null_mut::<monitor_item>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_item>(),
            rbe_color: 0,
        },
    };
    me = monitor_items_RB_FIND(&raw mut (*ms).items, &raw mut find);
    if !me.is_null() {
        monitor_free_item(ms, me);
    }
    me = Box::into_raw(Box::new(monitor_item {
        name: xstrdup(name),
        format: xstrdup(format),
        r#type,
        id: id as u_int,
        flags,
        last: ::core::ptr::null_mut(),
        panes: monitor_panes {
            rbh_root: ::core::ptr::null_mut(),
        },
        windows: monitor_windows {
            rbh_root: ::core::ptr::null_mut(),
        },
        fire_count: 0,
        fire_time: 0,
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut(),
            rbe_right: ::core::ptr::null_mut(),
            rbe_parent: ::core::ptr::null_mut(),
            rbe_color: 0,
        },
    }));
    monitor_items_RB_INSERT(&raw mut (*ms).items, me);
    monitor_arm(ms);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_remove(
    mut ms: *mut monitor_set,
    mut name: *const ::core::ffi::c_char,
) {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut find: monitor_item = monitor_item {
        name: name as *mut ::core::ffi::c_char,
        format: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        r#type: monitor_type::MONITOR_SESSION,
        id: 0,
        flags: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        panes: monitor_panes {
            rbh_root: ::core::ptr::null_mut::<monitor_pane>(),
        },
        windows: monitor_windows {
            rbh_root: ::core::ptr::null_mut::<monitor_window>(),
        },
        fire_count: 0,
        fire_time: 0,
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<monitor_item>(),
            rbe_right: ::core::ptr::null_mut::<monitor_item>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_item>(),
            rbe_color: 0,
        },
    };
    me = monitor_items_RB_FIND(&raw mut (*ms).items, &raw mut find);
    if !me.is_null() {
        monitor_free_item(ms, me);
    }
    if monitor_items_empty(&raw mut (*ms).items) != 0 {
        let owner = DeadlineOwner::Monitor((*ms).key.expect("registered monitor missing key"));
        (*ms).core.disarm(owner, DeadlineKind::MonitorSubscriptions);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_get_fire_count(
    mut ms: *mut monitor_set,
    mut name: *const ::core::ffi::c_char,
) -> u_int {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut find: monitor_item = monitor_item {
        name: name as *mut ::core::ffi::c_char,
        format: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        r#type: monitor_type::MONITOR_SESSION,
        id: 0,
        flags: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        panes: monitor_panes {
            rbh_root: ::core::ptr::null_mut::<monitor_pane>(),
        },
        windows: monitor_windows {
            rbh_root: ::core::ptr::null_mut::<monitor_window>(),
        },
        fire_count: 0,
        fire_time: 0,
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<monitor_item>(),
            rbe_right: ::core::ptr::null_mut::<monitor_item>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_item>(),
            rbe_color: 0,
        },
    };
    me = monitor_items_RB_FIND(&raw mut (*ms).items, &raw mut find);
    if me.is_null() {
        return 0 as u_int;
    }
    return (*me).fire_count;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_get_fire_time(
    mut ms: *mut monitor_set,
    mut name: *const ::core::ffi::c_char,
) -> time_t {
    let mut me: *mut monitor_item = ::core::ptr::null_mut::<monitor_item>();
    let mut find: monitor_item = monitor_item {
        name: name as *mut ::core::ffi::c_char,
        format: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        r#type: monitor_type::MONITOR_SESSION,
        id: 0,
        flags: 0,
        last: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        panes: monitor_panes {
            rbh_root: ::core::ptr::null_mut::<monitor_pane>(),
        },
        windows: monitor_windows {
            rbh_root: ::core::ptr::null_mut::<monitor_window>(),
        },
        fire_count: 0,
        fire_time: 0,
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<monitor_item>(),
            rbe_right: ::core::ptr::null_mut::<monitor_item>(),
            rbe_parent: ::core::ptr::null_mut::<monitor_item>(),
            rbe_color: 0,
        },
    };
    me = monitor_items_RB_FIND(&raw mut (*ms).items, &raw mut find);
    if me.is_null() {
        return 0 as time_t;
    }
    return (*me).fire_time;
}
