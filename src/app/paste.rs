pub use crate::src::config::options::options;

pub use crate::src::events::payload::event_payload;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn clean_name(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_create() -> *mut event_payload;
    unsafe fn event_payload_set_string(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn events_fire(_: *const ::core::ffi::c_char, _: *mut event_payload);
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn utf8_strvis(
        _: *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: size_t,
        _: ::core::ffi::c_int,
    ) -> size_t;
}
use crate::src::platform::libc_bindings::{free, strcmp, strlcpy, time};
use std::cmp::{Ordering, Reverse};
use std::collections::BTreeMap;
use std::ops::Bound;
pub use crate::src::platform::libc_bindings::{size_t, time_t, u_int};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct paste_buffer {
    pub data: *mut ::core::ffi::c_char,
    pub size: size_t,
    pub name: *mut ::core::ffi::c_char,
    pub created: time_t,
    pub automatic: ::core::ffi::c_int,
    pub order: u_int,
    pub name_entry: C2Rust_Unnamed_0,
    pub time_entry: C2Rust_Unnamed,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed {
    pub rbe_left: *mut paste_buffer,
    pub rbe_right: *mut paste_buffer,
    pub rbe_parent: *mut paste_buffer,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub rbe_left: *mut paste_buffer,
    pub rbe_right: *mut paste_buffer,
    pub rbe_parent: *mut paste_buffer,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct paste_time_tree {
    pub rbh_root: *mut paste_buffer,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct paste_name_tree {
    pub rbh_root: *mut paste_buffer,
}
pub use crate::src::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const RB_INF: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub use crate::src::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
static mut paste_next_index: u_int = 0;
static mut paste_next_order: u_int = 0;
static mut paste_num_automatic: u_int = 0;
static mut paste_by_name: paste_name_tree = paste_name_tree {
    rbh_root: ::core::ptr::null_mut::<paste_buffer>(),
};
static mut paste_by_time: paste_time_tree = paste_time_tree {
    rbh_root: ::core::ptr::null_mut::<paste_buffer>(),
};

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

static mut PASTE_BY_NAME: BTreeMap<CStrKey, *mut paste_buffer> = BTreeMap::new();
static mut PASTE_BY_TIME: BTreeMap<Reverse<u_int>, *mut paste_buffer> = BTreeMap::new();
unsafe extern "C" fn paste_name_tree_RB_REMOVE(
    mut head: *mut paste_name_tree,
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    (*(&raw mut PASTE_BY_NAME)).remove(&CStrKey((*elm).name));
    let _ = head;
    return elm;
}
unsafe extern "C" fn paste_name_tree_RB_INSERT(
    mut head: *mut paste_name_tree,
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    match (*(&raw mut PASTE_BY_NAME)).entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    let _ = head;
    return ::core::ptr::null_mut::<paste_buffer>();
}
unsafe extern "C" fn paste_name_tree_RB_FIND(
    mut head: *mut paste_name_tree,
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    let _ = head;
    return (*(&raw mut PASTE_BY_NAME))
        .get(&CStrKey((*elm).name))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_RB_INSERT(
    mut head: *mut paste_time_tree,
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    match (*(&raw mut PASTE_BY_TIME)).entry(Reverse((*elm).order)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    let _ = head;
    return ::core::ptr::null_mut::<paste_buffer>();
}
unsafe extern "C" fn paste_time_tree_RB_NEXT(
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    return (*(&raw mut PASTE_BY_TIME))
        .range((Bound::Excluded(Reverse((*elm).order)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_RB_PREV(
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    return (*(&raw mut PASTE_BY_TIME))
        .range(..Reverse((*elm).order))
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_RB_REMOVE(
    mut head: *mut paste_time_tree,
    mut elm: *mut paste_buffer,
) -> *mut paste_buffer {
    (*(&raw mut PASTE_BY_TIME)).remove(&Reverse((*elm).order));
    let _ = head;
    return elm;
}
unsafe extern "C" fn paste_time_tree_RB_MINMAX(
    mut head: *mut paste_time_tree,
    mut val: ::core::ffi::c_int,
) -> *mut paste_buffer {
    let _ = head;
    let ptr = if val < 0 as ::core::ffi::c_int {
        (*(&raw mut PASTE_BY_TIME)).values().next()
    } else {
        (*(&raw mut PASTE_BY_TIME)).values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_fire_event(
    mut name: *const ::core::ffi::c_char,
    mut pbname: *const ::core::ffi::c_char,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    ep = event_payload_create();
    event_payload_set_string(
        ep,
        b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        pbname,
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_buffer_name(
    mut pb: *mut paste_buffer,
) -> *const ::core::ffi::c_char {
    return (*pb).name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_buffer_order(mut pb: *mut paste_buffer) -> u_int {
    return (*pb).order;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_buffer_created(mut pb: *mut paste_buffer) -> time_t {
    return (*pb).created;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_buffer_data(
    mut pb: *mut paste_buffer,
    mut size: *mut size_t,
) -> *const ::core::ffi::c_char {
    if !size.is_null() {
        *size = (*pb).size;
    }
    return (*pb).data;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_walk(mut pb: *mut paste_buffer) -> *mut paste_buffer {
    if pb.is_null() {
        return paste_time_tree_RB_MINMAX(&raw mut paste_by_time, RB_NEGINF);
    }
    return paste_time_tree_RB_NEXT(pb);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_is_empty() -> ::core::ffi::c_int {
    return (*(&raw mut PASTE_BY_TIME)).is_empty() as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_get_top(
    mut name: *mut *mut ::core::ffi::c_char,
) -> *mut paste_buffer {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    pb = paste_time_tree_RB_MINMAX(&raw mut paste_by_time, RB_NEGINF);
    while !pb.is_null() && (*pb).automatic == 0 {
        pb = paste_time_tree_RB_NEXT(pb);
    }
    if pb.is_null() {
        return ::core::ptr::null_mut::<paste_buffer>();
    }
    if !name.is_null() {
        *name = xstrdup((*pb).name);
    }
    return pb;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_get_name(
    mut name: *const ::core::ffi::c_char,
) -> *mut paste_buffer {
    let mut pbfind: paste_buffer = paste_buffer {
        data: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        size: 0,
        name: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        created: 0,
        automatic: 0,
        order: 0,
        name_entry: C2Rust_Unnamed_0 {
            rbe_left: ::core::ptr::null_mut::<paste_buffer>(),
            rbe_right: ::core::ptr::null_mut::<paste_buffer>(),
            rbe_parent: ::core::ptr::null_mut::<paste_buffer>(),
            rbe_color: 0,
        },
        time_entry: C2Rust_Unnamed {
            rbe_left: ::core::ptr::null_mut::<paste_buffer>(),
            rbe_right: ::core::ptr::null_mut::<paste_buffer>(),
            rbe_parent: ::core::ptr::null_mut::<paste_buffer>(),
            rbe_color: 0,
        },
    };
    if name.is_null() || *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<paste_buffer>();
    }
    pbfind.name = name as *mut ::core::ffi::c_char;
    return paste_name_tree_RB_FIND(&raw mut paste_by_name, &raw mut pbfind);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_free(mut pb: *mut paste_buffer) {
    paste_fire_event(
        b"paste-buffer-deleted\0".as_ptr() as *const ::core::ffi::c_char,
        (*pb).name,
    );
    paste_name_tree_RB_REMOVE(&raw mut paste_by_name, pb);
    paste_time_tree_RB_REMOVE(&raw mut paste_by_time, pb);
    if (*pb).automatic != 0 {
        paste_num_automatic = paste_num_automatic.wrapping_sub(1);
    }
    free((*pb).data as *mut ::core::ffi::c_void);
    free((*pb).name as *mut ::core::ffi::c_void);
    free(pb as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_add(
    mut prefix: *const ::core::ffi::c_char,
    mut data: *mut ::core::ffi::c_char,
    mut size: size_t,
) {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut pb1: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut limit: u_int = 0;
    if prefix.is_null() {
        prefix = b"buffer\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if size == 0 as size_t {
        free(data as *mut ::core::ffi::c_void);
        return;
    }
    limit = options_get_number(
        global_options,
        b"buffer-limit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    pb = paste_time_tree_RB_MINMAX(&raw mut paste_by_time, RB_INF);
    while !pb.is_null()
        && {
            pb1 = paste_time_tree_RB_PREV(pb);
            1 as ::core::ffi::c_int != 0
        }
    {
        if paste_num_automatic < limit {
            break;
        }
        if (*pb).automatic != 0 {
            paste_free(pb);
        }
        pb = pb1;
    }
    pb = xmalloc(::core::mem::size_of::<paste_buffer>()) as *mut paste_buffer;
    (*pb).name = ::core::ptr::null_mut::<::core::ffi::c_char>();
    loop {
        free((*pb).name as *mut ::core::ffi::c_void);
        xasprintf(
            &raw mut (*pb).name,
            b"%s%u\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            paste_next_index,
        );
        paste_next_index = paste_next_index.wrapping_add(1);
        if paste_get_name((*pb).name).is_null() {
            break;
        }
    }
    (*pb).data = data;
    (*pb).size = size;
    (*pb).automatic = 1 as ::core::ffi::c_int;
    paste_num_automatic = paste_num_automatic.wrapping_add(1);
    (*pb).created = time(::core::ptr::null_mut::<time_t>());
    let c2rust_fresh0 = paste_next_order;
    paste_next_order = paste_next_order.wrapping_add(1);
    (*pb).order = c2rust_fresh0;
    paste_name_tree_RB_INSERT(&raw mut paste_by_name, pb);
    paste_time_tree_RB_INSERT(&raw mut paste_by_time, pb);
    paste_fire_event(
        b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
        (*pb).name,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_rename(
    mut oldname: *const ::core::ffi::c_char,
    mut newname: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut pb_new: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if !cause.is_null() {
        *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if oldname.is_null() || *oldname as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        if !cause.is_null() {
            *cause = xstrdup(b"no buffer\0".as_ptr() as *const ::core::ffi::c_char);
        }
        return -1 as ::core::ffi::c_int;
    }
    if newname.is_null() || *newname as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        if !cause.is_null() {
            *cause = xstrdup(
                b"new name is empty\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        return -1 as ::core::ffi::c_int;
    }
    name = clean_name(newname, 0 as ::core::ffi::c_int);
    if name.is_null() {
        if !cause.is_null() {
            xasprintf(
                cause,
                b"invalid buffer name: %s\0".as_ptr() as *const ::core::ffi::c_char,
                newname,
            );
        }
        return -1 as ::core::ffi::c_int;
    }
    pb = paste_get_name(oldname);
    if pb.is_null() {
        if !cause.is_null() {
            xasprintf(
                cause,
                b"no buffer %s\0".as_ptr() as *const ::core::ffi::c_char,
                oldname,
            );
        }
        free(name as *mut ::core::ffi::c_void);
        return -1 as ::core::ffi::c_int;
    }
    pb_new = paste_get_name(name);
    if pb_new == pb {
        free(name as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    if !pb_new.is_null() {
        paste_free(pb_new);
    }
    paste_name_tree_RB_REMOVE(&raw mut paste_by_name, pb);
    free((*pb).name as *mut ::core::ffi::c_void);
    (*pb).name = name;
    if (*pb).automatic != 0 {
        paste_num_automatic = paste_num_automatic.wrapping_sub(1);
    }
    (*pb).automatic = 0 as ::core::ffi::c_int;
    paste_name_tree_RB_INSERT(&raw mut paste_by_name, pb);
    paste_fire_event(
        b"paste-buffer-deleted\0".as_ptr() as *const ::core::ffi::c_char,
        oldname,
    );
    paste_fire_event(
        b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
        (*pb).name,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_set(
    mut data: *mut ::core::ffi::c_char,
    mut size: size_t,
    mut name: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut old: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut newname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if !cause.is_null() {
        *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if size == 0 as size_t {
        free(data as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    if name.is_null() {
        paste_add(::core::ptr::null::<::core::ffi::c_char>(), data, size);
        return 0 as ::core::ffi::c_int;
    }
    if *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        if !cause.is_null() {
            *cause = xstrdup(
                b"empty buffer name\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        return -1 as ::core::ffi::c_int;
    }
    newname = clean_name(name, 0 as ::core::ffi::c_int);
    if newname.is_null() {
        if !cause.is_null() {
            xasprintf(
                cause,
                b"invalid buffer name: %s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
            );
        }
        return -1 as ::core::ffi::c_int;
    }
    pb = xmalloc(::core::mem::size_of::<paste_buffer>()) as *mut paste_buffer;
    (*pb).name = newname;
    (*pb).data = data;
    (*pb).size = size;
    (*pb).automatic = 0 as ::core::ffi::c_int;
    let c2rust_fresh1 = paste_next_order;
    paste_next_order = paste_next_order.wrapping_add(1);
    (*pb).order = c2rust_fresh1;
    (*pb).created = time(::core::ptr::null_mut::<time_t>());
    old = paste_get_name((*pb).name);
    if !old.is_null() {
        paste_free(old);
    }
    paste_name_tree_RB_INSERT(&raw mut paste_by_name, pb);
    paste_time_tree_RB_INSERT(&raw mut paste_by_time, pb);
    paste_fire_event(
        b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
        (*pb).name,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_replace(
    mut pb: *mut paste_buffer,
    mut data: *mut ::core::ffi::c_char,
    mut size: size_t,
) {
    free((*pb).data as *mut ::core::ffi::c_void);
    (*pb).data = data;
    (*pb).size = size;
    paste_fire_event(
        b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
        (*pb).name,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_make_sample(
    mut pb: *mut paste_buffer,
) -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut len: size_t = 0;
    let mut used: size_t = 0;
    let flags: ::core::ffi::c_int = VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL;
    let width: size_t = 200 as size_t;
    len = (*pb).size;
    if len > width {
        len = width;
    }
    buf = xreallocarray(
        NULL,
        len,
        (4 as ::core::ffi::c_int + 4 as ::core::ffi::c_int) as size_t,
    ) as *mut ::core::ffi::c_char;
    used = utf8_strvis(buf, (*pb).data, len, flags);
    if (*pb).size > width || used > width {
        strlcpy(
            buf.offset(width as isize),
            b"...\0".as_ptr() as *const ::core::ffi::c_char,
            4 as size_t,
        );
    }
    return buf;
}
