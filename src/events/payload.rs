use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::{free, strcmp};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::io::Write;
use std::ops::Bound;

use crate::format::format_add;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink, winlinks};

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xmemdup(_: *const ::core::ffi::c_void, _: size_t) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xvasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_session(_: *mut cmd_find_state, _: *mut session, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_winlink(_: *mut cmd_find_state, _: *mut winlink, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_session_window(
        _: *mut cmd_find_state,
        _: *mut session,
        _: *mut window,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_find_from_pane(
        _: *mut cmd_find_state,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_nothing(
        _: *mut cmd_find_state,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_add_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_remove_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_pane_add_ref(_: *mut window_pane, _: *const ::core::ffi::c_char);
    unsafe fn window_pane_remove_ref(_: *mut window_pane, _: *const ::core::ffi::c_char);
    unsafe fn session_alive(_: *mut session) -> ::core::ffi::c_int;
    unsafe fn session_add_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn session_remove_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::{size_t, time_t, u_int};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_payload {
    pub items: event_payload_tree,
    pub target: cmd_find_state,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_payload_tree {
    pub rbh_root: *mut event_payload_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_payload_item {
    pub name: *mut ::core::ffi::c_char,
    pub r#type: event_payload_type,
    pub c2rust_unnamed: C2Rust_Unnamed_36,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub rbe_left: *mut event_payload_item,
    pub rbe_right: *mut event_payload_item,
    pub rbe_parent: *mut event_payload_item,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_36 {
    pub string: *mut ::core::ffi::c_char,
    pub time: time_t,
    pub number: ::core::ffi::c_int,
    pub unsigned_number: u_int,
    pub client: *mut client,
    pub session: *mut session,
    pub window: *mut window,
    pub pane: *mut window_pane,
    pub pointer: C2Rust_Unnamed_37,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub ptr: *mut ::core::ffi::c_void,
    pub free_cb: event_payload_free_cb,
}
pub type event_payload_free_cb = Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct event_payload_type(pub ::core::ffi::c_uint);
impl event_payload_type {
    pub const EVENT_PAYLOAD_STRING: Self = Self(0);
    pub const EVENT_PAYLOAD_TIME: Self = Self(1);
    pub const EVENT_PAYLOAD_INT: Self = Self(2);
    pub const EVENT_PAYLOAD_UINT: Self = Self(3);
    pub const EVENT_PAYLOAD_CLIENT: Self = Self(4);
    pub const EVENT_PAYLOAD_SESSION: Self = Self(5);
    pub const EVENT_PAYLOAD_WINDOW: Self = Self(6);
    pub const EVENT_PAYLOAD_PANE: Self = Self(7);
    pub const EVENT_PAYLOAD_POINTER: Self = Self(8);
}
pub use crate::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;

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

static mut EVENT_PAYLOAD_TREES: BTreeMap<usize, BTreeMap<CStrKey, *mut event_payload_item>> =
    BTreeMap::new();
static mut EVENT_PAYLOAD_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn event_payload_tree_RB_NEXT(
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    let Some(head) = (*(&raw mut EVENT_PAYLOAD_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut EVENT_PAYLOAD_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(CStrKey((*elm).name)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn event_payload_tree_RB_MINMAX(
    mut head: *mut event_payload_tree,
    mut val: ::core::ffi::c_int,
) -> *mut event_payload_item {
    let Some(tree) = (*(&raw mut EVENT_PAYLOAD_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn event_payload_tree_RB_REMOVE(
    mut head: *mut event_payload_tree,
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    (*(&raw mut EVENT_PAYLOAD_OWNER)).remove(&(elm as usize));
    let trees = &raw mut EVENT_PAYLOAD_TREES;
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
unsafe extern "C" fn event_payload_tree_RB_INSERT(
    mut head: *mut event_payload_tree,
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    let tree = (*(&raw mut EVENT_PAYLOAD_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut EVENT_PAYLOAD_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<event_payload_item>();
}
unsafe extern "C" fn event_payload_tree_RB_FIND(
    mut head: *mut event_payload_tree,
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    return (*(&raw mut EVENT_PAYLOAD_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&CStrKey((*elm).name)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn event_payload_find(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut event_payload_item {
    let mut find: event_payload_item = event_payload_item {
        name: name as *mut ::core::ffi::c_char,
        r#type: event_payload_type::EVENT_PAYLOAD_STRING,
        c2rust_unnamed: C2Rust_Unnamed_36 {
            string: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        },
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<event_payload_item>(),
            rbe_right: ::core::ptr::null_mut::<event_payload_item>(),
            rbe_parent: ::core::ptr::null_mut::<event_payload_item>(),
            rbe_color: 0,
        },
    };
    return event_payload_tree_RB_FIND(&raw mut (*ep).items, &raw mut find);
}
unsafe extern "C" fn event_payload_free_target(mut ep: *mut event_payload) {
    let mut target: *mut cmd_find_state = &raw mut (*ep).target;
    if !(*target).s.is_null() {
        session_remove_ref(
            (*target).s,
            b"event_payload_free_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*target).w.is_null() {
        window_remove_ref(
            (*target).w,
            b"event_payload_free_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*target).wp.is_null() {
        window_pane_remove_ref(
            (*target).wp,
            b"event_payload_free_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    cmd_find_clear_state(target, 0 as ::core::ffi::c_int);
}
unsafe extern "C" fn event_payload_free_value(mut epi: *mut event_payload_item) {
    match (*epi).r#type {
        event_payload_type::EVENT_PAYLOAD_STRING => {
            free((*epi).c2rust_unnamed.string as *mut ::core::ffi::c_void);
        }
        event_payload_type::EVENT_PAYLOAD_CLIENT => {
            server_client_unref((*epi).c2rust_unnamed.client);
        }
        event_payload_type::EVENT_PAYLOAD_SESSION => {
            session_remove_ref(
                (*epi).c2rust_unnamed.session,
                b"event_payload_free_value\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        event_payload_type::EVENT_PAYLOAD_WINDOW => {
            window_remove_ref(
                (*epi).c2rust_unnamed.window,
                b"event_payload_free_value\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        event_payload_type::EVENT_PAYLOAD_PANE => {
            window_pane_remove_ref(
                (*epi).c2rust_unnamed.pane,
                b"event_payload_free_value\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        event_payload_type::EVENT_PAYLOAD_POINTER => {
            if (*epi).c2rust_unnamed.pointer.free_cb.is_some() {
                (*epi)
                    .c2rust_unnamed
                    .pointer
                    .free_cb
                    .expect("non-null function pointer")(
                    (*epi).c2rust_unnamed.pointer.ptr
                );
            }
        }
        event_payload_type::EVENT_PAYLOAD_INT
        | event_payload_type::EVENT_PAYLOAD_UINT
        | event_payload_type::EVENT_PAYLOAD_TIME
        | _ => {}
    };
}
unsafe extern "C" fn event_payload_set_item(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut new: *mut event_payload_item,
) {
    let mut old: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    (*new).name = xstrdup(name);
    old = event_payload_tree_RB_INSERT(&raw mut (*ep).items, new);
    if !old.is_null() {
        event_payload_tree_RB_REMOVE(&raw mut (*ep).items, old);
        event_payload_free_value(old);
        free((*old).name as *mut ::core::ffi::c_void);
        free(old as *mut ::core::ffi::c_void);
        event_payload_tree_RB_INSERT(&raw mut (*ep).items, new);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_create() -> *mut event_payload {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    ep = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload>()) as *mut event_payload;
    (*ep).items.rbh_root = ::core::ptr::null_mut::<event_payload_item>();
    cmd_find_clear_state(&raw mut (*ep).target, 0 as ::core::ffi::c_int);
    return ep;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_free(mut ep: *mut event_payload) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut epi1: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    if !ep.is_null() {
        epi = event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
        while !epi.is_null() && {
            epi1 = event_payload_tree_RB_NEXT(epi);
            1 as ::core::ffi::c_int != 0
        } {
            event_payload_tree_RB_REMOVE(&raw mut (*ep).items, epi);
            event_payload_free_value(epi);
            free((*epi).name as *mut ::core::ffi::c_void);
            free(epi as *mut ::core::ffi::c_void);
            epi = epi1;
        }
        event_payload_free_target(ep);
        free(ep as *mut ::core::ffi::c_void);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_target(
    mut ep: *mut event_payload,
    mut fs: *mut cmd_find_state,
) {
    let mut target: *mut cmd_find_state = &raw mut (*ep).target;
    event_payload_free_target(ep);
    if !(*fs).s.is_null() {
        session_add_ref(
            (*fs).s,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).s = (*fs).s;
    }
    if !(*fs).wl.is_null() {
        (*target).idx = (*(*fs).wl).idx;
        if (*target).s.is_null() {
            session_add_ref(
                (*(*fs).wl).session,
                b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
            );
            (*target).s = (*(*fs).wl).session as *mut session;
        }
    } else {
        (*target).idx = -1 as ::core::ffi::c_int;
    }
    if !(*fs).w.is_null() {
        window_add_ref(
            (*fs).w,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).w = (*fs).w;
    } else if !(*fs).wl.is_null() {
        window_add_ref(
            (*(*fs).wl).window,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).w = (*(*fs).wl).window;
    }
    if !(*fs).wp.is_null() {
        window_pane_add_ref(
            (*fs).wp,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).wp = (*fs).wp;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_target(
    mut ep: *mut event_payload,
    mut fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let mut t: *mut cmd_find_state = &raw mut (*ep).target;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut flags: ::core::ffi::c_int = (*fs).flags;
    if (*t).idx != -1 as ::core::ffi::c_int
        && !(*t).s.is_null()
        && !(*t).w.is_null()
        && session_alive((*t).s) != 0
    {
        wl = winlink_find_by_index(&raw mut (*(*t).s).windows, (*t).idx);
        if !wl.is_null() && (*wl).window != (*t).w {
            wl = ::core::ptr::null_mut::<winlink>();
        }
    }
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*t).s;
    (*fs).w = (*t).w;
    (*fs).wp = (*t).wp;
    (*fs).wl = wl;
    (*fs).idx = if !wl.is_null() {
        (*wl).idx
    } else {
        -1 as ::core::ffi::c_int
    };
    if cmd_find_valid_state(fs) != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if !wl.is_null() && !(*t).wp.is_null() && window_has_pane((*wl).window, (*t).wp) != 0 {
        cmd_find_from_winlink_pane(fs, wl, (*t).wp, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t).wp.is_null()
        && cmd_find_from_pane(fs, (*t).wp, flags) == 0 as ::core::ffi::c_int
        && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !wl.is_null() {
        cmd_find_from_winlink(fs, wl, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t).s.is_null()
        && !(*t).w.is_null()
        && session_alive((*t).s) != 0
        && cmd_find_from_session_window(fs, (*t).s, (*t).w, flags) == 0 as ::core::ffi::c_int
        && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*t).s.is_null() && session_alive((*t).s) != 0 {
        cmd_find_from_session(fs, (*t).s, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if cmd_find_from_nothing(fs, flags) == 0 as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    cmd_find_clear_state(fs, flags);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_string(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut ap: ::core::ffi::VaList;
    ap = c2rust_args.clone();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_STRING;
    xvasprintf(&raw mut (*epi).c2rust_unnamed.string, fmt, ap.clone());
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_time(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: time_t,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_TIME;
    (*epi).c2rust_unnamed.time = value;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_int(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: ::core::ffi::c_int,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_INT;
    (*epi).c2rust_unnamed.number = value;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_uint(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: u_int,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_UINT;
    (*epi).c2rust_unnamed.unsigned_number = value;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_client(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut c: *mut client,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    (*c).references += 1;
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_CLIENT;
    (*epi).c2rust_unnamed.client = c;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_session(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut s: *mut session,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    session_add_ref(
        s,
        b"event_payload_set_session\0".as_ptr() as *const ::core::ffi::c_char,
    );
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_SESSION;
    (*epi).c2rust_unnamed.session = s;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_window(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut w: *mut window,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    window_add_ref(
        w,
        b"event_payload_set_window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_WINDOW;
    (*epi).c2rust_unnamed.window = w;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_pane(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    window_pane_add_ref(
        wp,
        b"event_payload_set_pane\0".as_ptr() as *const ::core::ffi::c_char,
    );
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_PANE;
    (*epi).c2rust_unnamed.pane = wp;
    event_payload_set_item(ep, name, epi);
}
pub unsafe fn event_payload_set_pointer(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut ptr: *mut ::core::ffi::c_void,
    mut free_cb: event_payload_free_cb,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_POINTER;
    (*epi).c2rust_unnamed.pointer.ptr = ptr;
    (*epi).c2rust_unnamed.pointer.free_cb = free_cb;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_string(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_STRING.0 {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return (*epi).c2rust_unnamed.string;
}
fn event_payload_append_number(bytes: &mut Vec<u8>, number: impl std::fmt::Display) {
    write!(bytes, "{number}").expect("writing to Vec cannot fail");
}

unsafe fn event_payload_append_c_str(bytes: &mut Vec<u8>, value: *const ::core::ffi::c_char) {
    bytes.extend_from_slice(unsafe { CStr::from_ptr(value) }.to_bytes());
}

fn event_payload_append_pointer(bytes: &mut Vec<u8>, pointer: *mut ::core::ffi::c_void) {
    if pointer.is_null() {
        bytes.extend_from_slice(b"(nil)");
    } else {
        write!(bytes, "{pointer:p}").expect("writing to Vec cannot fail");
    }
}

unsafe fn event_payload_add_item(mut epi: *mut event_payload_item, bytes: &mut Vec<u8>) {
    match (*epi).r#type {
        event_payload_type::EVENT_PAYLOAD_STRING => {
            event_payload_append_c_str(bytes, (*epi).c2rust_unnamed.string);
        }
        event_payload_type::EVENT_PAYLOAD_TIME => {
            event_payload_append_number(bytes, (*epi).c2rust_unnamed.time);
        }
        event_payload_type::EVENT_PAYLOAD_INT => {
            event_payload_append_number(bytes, (*epi).c2rust_unnamed.number);
        }
        event_payload_type::EVENT_PAYLOAD_UINT => {
            event_payload_append_number(bytes, (*epi).c2rust_unnamed.unsigned_number);
        }
        event_payload_type::EVENT_PAYLOAD_CLIENT => {
            event_payload_append_c_str(bytes, (*(*epi).c2rust_unnamed.client).name);
        }
        event_payload_type::EVENT_PAYLOAD_SESSION => {
            bytes.push(b'$');
            event_payload_append_number(bytes, (*(*epi).c2rust_unnamed.session).id.get());
        }
        event_payload_type::EVENT_PAYLOAD_WINDOW => {
            bytes.push(b'@');
            event_payload_append_number(bytes, (*(*epi).c2rust_unnamed.window).id.get());
        }
        event_payload_type::EVENT_PAYLOAD_PANE => {
            bytes.push(b'%');
            event_payload_append_number(bytes, (*(*epi).c2rust_unnamed.pane).id.get());
        }
        event_payload_type::EVENT_PAYLOAD_POINTER => {
            event_payload_append_pointer(bytes, (*epi).c2rust_unnamed.pointer.ptr);
        }
        _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_item_print(
    mut epi: *mut event_payload_item,
) -> *mut ::core::ffi::c_char {
    let mut bytes = Vec::new();
    event_payload_add_item(epi, &mut bytes);
    return xmemdup(bytes.as_ptr().cast(), bytes.len());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_print(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    return event_payload_item_print(epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_add_formats(
    mut ep: *mut event_payload,
    mut ft: *mut format_tree,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if prefix.is_null() {
        prefix = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    epi = event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
    while !epi.is_null() {
        key = (*epi).name;
        if *key as ::core::ffi::c_int != '_' as ::core::ffi::c_int {
            value = event_payload_item_print(epi);
            xasprintf(
                &raw mut name,
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                prefix,
                key,
            );
            format_add(
                ft,
                name,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                value,
            );
            free(name as *mut ::core::ffi::c_void);
            free(value as *mut ::core::ffi::c_void);
            if (*epi).r#type.0 == event_payload_type::EVENT_PAYLOAD_SESSION.0 {
                xasprintf(
                    &raw mut name,
                    b"%s%s_name\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix,
                    key,
                );
                format_add(
                    ft,
                    name,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*(*epi).c2rust_unnamed.session).name,
                );
                free(name as *mut ::core::ffi::c_void);
            } else if (*epi).r#type.0 == event_payload_type::EVENT_PAYLOAD_WINDOW.0 {
                xasprintf(
                    &raw mut name,
                    b"%s%s_name\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix,
                    key,
                );
                format_add(
                    ft,
                    name,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*(*epi).c2rust_unnamed.window).name,
                );
                free(name as *mut ::core::ffi::c_void);
            }
        }
        epi = event_payload_tree_RB_NEXT(epi);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_first(
    mut ep: *mut event_payload,
) -> *mut event_payload_item {
    return event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_next(
    mut epi: *mut event_payload_item,
) -> *mut event_payload_item {
    return event_payload_tree_RB_NEXT(epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_item_name(
    mut epi: *mut event_payload_item,
) -> *const ::core::ffi::c_char {
    return (*epi).name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_item_type(
    mut epi: *mut event_payload_item,
) -> event_payload_type {
    return (*epi).r#type;
}

unsafe fn event_payload_log_bytes(mut ep: *mut event_payload) -> Vec<u8> {
    let mut bytes = Vec::new();
    if ep.is_null() {
        return bytes;
    }

    let mut epi = event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
    while !epi.is_null() {
        if !bytes.is_empty() {
            bytes.extend_from_slice(b", ");
        }
        event_payload_append_c_str(&mut bytes, (*epi).name);
        bytes.push(b'=');
        event_payload_add_item(epi, &mut bytes);
        epi = event_payload_tree_RB_NEXT(epi);
    }
    bytes
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_log(
    mut ep: *mut event_payload,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut ap: ::core::ffi::VaList;
    let mut prefix: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    ap = c2rust_args.clone();
    xvasprintf(&raw mut prefix, fmt, ap.clone());
    let bytes = event_payload_log_bytes(ep);
    log_debug(
        b"%s%.*s\0".as_ptr() as *const ::core::ffi::c_char,
        prefix,
        bytes.len() as ::core::ffi::c_int,
        bytes.as_ptr() as *const ::core::ffi::c_char,
    );
    free(prefix as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_time(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> time_t {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_TIME.0 {
        return 0 as time_t;
    }
    return (*epi).c2rust_unnamed.time;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_int(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_INT.0 {
        return -1 as ::core::ffi::c_int;
    }
    *value = (*epi).c2rust_unnamed.number;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_uint(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: *mut u_int,
) -> ::core::ffi::c_int {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_UINT.0 {
        return -1 as ::core::ffi::c_int;
    }
    *value = (*epi).c2rust_unnamed.unsigned_number;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_client(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut client {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_CLIENT.0 {
        return ::core::ptr::null_mut::<client>();
    }
    return (*epi).c2rust_unnamed.client;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_session(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut session {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_SESSION.0 {
        return ::core::ptr::null_mut::<session>();
    }
    return (*epi).c2rust_unnamed.session;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_window(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut window {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_WINDOW.0 {
        return ::core::ptr::null_mut::<window>();
    }
    return (*epi).c2rust_unnamed.window;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_pane(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut window_pane {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_PANE.0 {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return (*epi).c2rust_unnamed.pane;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_pointer(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_void {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_POINTER.0 {
        return NULL;
    }
    return (*epi).c2rust_unnamed.pointer.ptr;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    unsafe fn printed_bytes(ep: *mut event_payload, name: *const ::core::ffi::c_char) -> Vec<u8> {
        let value = unsafe { event_payload_print(ep, name) };
        assert!(!value.is_null());
        let bytes = unsafe { CStr::from_ptr(value) }.to_bytes().to_vec();
        unsafe { free(value.cast()) };
        bytes
    }

    #[test]
    fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
        unsafe {
            let ep = event_payload_create();
            let raw = [0xff_u8, b'=', 0];

            event_payload_set_uint(ep, c"z".as_ptr(), u_int::MAX);
            event_payload_set_string(ep, c"raw".as_ptr(), c"%s".as_ptr(), raw.as_ptr());
            event_payload_set_time(ep, c"middle".as_ptr(), time_t::MIN);
            event_payload_set_string(ep, c"empty".as_ptr(), c"%s".as_ptr(), c"".as_ptr());
            event_payload_set_int(ep, c"a".as_ptr(), ::core::ffi::c_int::MIN);
            event_payload_set_pointer(
                ep,
                c"pointer".as_ptr(),
                0x1234_usize as *mut ::core::ffi::c_void,
                None,
            );
            event_payload_set_pointer(ep, c"null".as_ptr(), NULL, None);

            assert_eq!(printed_bytes(ep, c"raw".as_ptr()), &raw[..2]);
            assert_eq!(printed_bytes(ep, c"empty".as_ptr()), b"");
            assert_eq!(
                printed_bytes(ep, c"middle".as_ptr()),
                time_t::MIN.to_string().as_bytes()
            );
            assert_eq!(
                printed_bytes(ep, c"a".as_ptr()),
                ::core::ffi::c_int::MIN.to_string().as_bytes()
            );
            assert_eq!(
                printed_bytes(ep, c"z".as_ptr()),
                u_int::MAX.to_string().as_bytes()
            );
            assert_eq!(printed_bytes(ep, c"pointer".as_ptr()), b"0x1234");
            assert_eq!(printed_bytes(ep, c"null".as_ptr()), b"(nil)");

            let mut names = Vec::new();
            let mut item = event_payload_first(ep);
            while !item.is_null() {
                names.push(
                    CStr::from_ptr(event_payload_item_name(item))
                        .to_bytes()
                        .to_vec(),
                );
                item = event_payload_next(item);
            }
            assert_eq!(
                names,
                [
                    b"a".as_slice(),
                    b"empty".as_slice(),
                    b"middle".as_slice(),
                    b"null".as_slice(),
                    b"pointer".as_slice(),
                    b"raw".as_slice(),
                    b"z".as_slice(),
                ]
            );

            let mut expected_log = Vec::new();
            expected_log.extend_from_slice(b"a=");
            expected_log.extend_from_slice(::core::ffi::c_int::MIN.to_string().as_bytes());
            expected_log.extend_from_slice(b", empty=, middle=");
            expected_log.extend_from_slice(time_t::MIN.to_string().as_bytes());
            expected_log.extend_from_slice(b", null=(nil), pointer=0x1234, raw=");
            expected_log.extend_from_slice(&raw[..2]);
            expected_log.extend_from_slice(b", z=");
            expected_log.extend_from_slice(u_int::MAX.to_string().as_bytes());
            assert_eq!(event_payload_log_bytes(ep), expected_log);

            event_payload_free(ep);
        }
    }
}
