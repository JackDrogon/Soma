pub use crate::config::options::options;
use crate::config::options::options_get_number;

use crate::events::events_fire;
pub use crate::events::payload::event_payload;
use crate::events::payload::{event_payload_create, event_payload_set_string};

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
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
    unsafe fn utf8_strvis(
        _: *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: size_t,
        _: ::core::ffi::c_int,
    ) -> size_t;
}
use crate::app::log::{fatal, fatalx};
use crate::platform::libc_bindings::{free, strcmp, time};
pub use crate::platform::libc_bindings::{size_t, time_t, u_int};
use std::cmp::{Ordering, Reverse};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::ops::Bound;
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
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const RB_INF: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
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
unsafe extern "C" fn paste_time_tree_RB_NEXT(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    return (*(&raw mut PASTE_BY_TIME))
        .range((Bound::Excluded(Reverse((*elm).order)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_RB_PREV(mut elm: *mut paste_buffer) -> *mut paste_buffer {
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
    event_payload_set_string(ep, c"paste_buffer".as_ptr(), |value| value.c_str(pbname));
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
pub unsafe extern "C" fn paste_get_name(mut name: *const ::core::ffi::c_char) -> *mut paste_buffer {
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
    while !pb.is_null() && {
        pb1 = paste_time_tree_RB_PREV(pb);
        1 as ::core::ffi::c_int != 0
    } {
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
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if !cause.is_null() {
        *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if oldname.is_null() || *oldname as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        if !cause.is_null() {
            *cause = xstrdup(b"no buffer\0".as_ptr() as *const ::core::ffi::c_char);
        }
        return -1 as ::core::ffi::c_int;
    }
    if newname.is_null() || *newname as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        if !cause.is_null() {
            *cause = xstrdup(b"new name is empty\0".as_ptr() as *const ::core::ffi::c_char);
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
    let mut newname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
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
            *cause = xstrdup(b"empty buffer name\0".as_ptr() as *const ::core::ffi::c_char);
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
/// Escaped bytes a sample shows before it is cut short.
const SAMPLE_WIDTH: usize = 200;

/// What a cut sample ends with, in place of the escaped bytes at the cut.
const SAMPLE_ELLIPSIS: &[u8] = b"...";

/// A short printable preview of a paste buffer, the value behind
/// `#{buffer_sample}`.
///
/// The sample is the buffer's leading bytes escaped by [`utf8_strvis`], cut at
/// [`SAMPLE_WIDTH`] escaped bytes and marked with [`SAMPLE_ELLIPSIS`] when
/// anything was left out. The cut is a byte position, not a character boundary:
/// C overwrote the escaped bytes there and that position is kept exactly,
/// including in the middle of a multi-byte character.
///
/// `paste_add`, `paste_set` and the one `paste_replace` call site all refuse a
/// zero-length buffer, so an empty sample is unreachable in the server. A zero
/// length is still the old `xreallocarray` error: the process ends under
/// `fatalx` before any allocation, rather than returning an empty string.
///
/// The returned string is the caller's; nothing is handed back to C to free.
///
/// # Safety
/// `pb` must point at a live paste buffer whose `data` holds `size` bytes.
pub(crate) unsafe fn paste_make_sample(pb: *mut paste_buffer) -> CString {
    /// Bytes `utf8_strvis` can write per source byte. It expands one byte to at
    /// most four, and C reserved twice that.
    const EXPANSION: usize = 4 + 4;

    let flags: ::core::ffi::c_int = VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL;
    let size = (*pb).size as usize;
    let len = size.min(SAMPLE_WIDTH);

    // C's `xreallocarray(NULL, len, 8)` ends the process on a zero count before
    // allocating. Production never stores an empty buffer; the old error stays.
    if len == 0 {
        fatalx(c"xreallocarray: zero size".as_ptr());
    }

    // Eight bytes per source byte, as C reserved. `utf8_strvis` writes at most
    // four per byte plus a terminator, which fits in `8 * len` once `len` is
    // nonzero, so the reservation is not padded. A refused reservation ends
    // the process under the diagnostic C's `xreallocarray` reported, quoting
    // the bytes actually asked for.
    let capacity = len * EXPANSION;
    let mut sample: Vec<u8> = Vec::new();
    if sample.try_reserve_exact(capacity).is_err() {
        fatal(
            c"xreallocarray: allocating %zu bytes".as_ptr(),
            capacity as size_t,
        );
    }
    sample.resize(capacity, 0);

    let used = utf8_strvis(
        sample.as_mut_ptr().cast::<::core::ffi::c_char>(),
        (*pb).data,
        len as size_t,
        flags,
    ) as usize;

    // Either the buffer had more bytes than the width, or escaping grew them
    // past it. Escaping never shrinks, so a sample wide enough to cut has
    // already reserved the room the mark needs.
    let sample_len = if size > SAMPLE_WIDTH || used > SAMPLE_WIDTH {
        sample[SAMPLE_WIDTH..SAMPLE_WIDTH + SAMPLE_ELLIPSIS.len()].copy_from_slice(SAMPLE_ELLIPSIS);
        SAMPLE_WIDTH + SAMPLE_ELLIPSIS.len()
    } else {
        used
    };
    sample.truncate(sample_len);

    // `VIS_OCTAL` and `VIS_CSTYLE` escape a NUL source byte, and a multi-byte
    // character never holds one, so the escaped sample carries none.
    CString::new(sample).expect("an escaped sample has no interior NUL")
}

#[cfg(test)]
#[path = "paste_sample_tests.rs"]
mod paste_sample_tests;
