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
use crate::platform::cstr_key::CStrKey;
use crate::platform::libc_bindings::{free, time};
pub use crate::platform::libc_bindings::{size_t, time_t, u_int};
use std::cmp::Reverse;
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
}
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
static mut paste_next_index: u_int = 0;
static mut paste_next_order: u_int = 0;
static mut paste_num_automatic: u_int = 0;

static mut PASTE_BY_NAME: BTreeMap<CStrKey, *mut paste_buffer> = BTreeMap::new();
static mut PASTE_BY_TIME: BTreeMap<Reverse<u_int>, *mut paste_buffer> = BTreeMap::new();
unsafe extern "C" fn paste_name_tree_remove(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    (*(&raw mut PASTE_BY_NAME)).remove(&CStrKey((*elm).name));
    return elm;
}
unsafe extern "C" fn paste_name_tree_insert(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    match (*(&raw mut PASTE_BY_NAME)).entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    return ::core::ptr::null_mut::<paste_buffer>();
}
unsafe extern "C" fn paste_name_tree_find(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    return (*(&raw mut PASTE_BY_NAME))
        .get(&CStrKey((*elm).name))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_insert(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    match (*(&raw mut PASTE_BY_TIME)).entry(Reverse((*elm).order)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    return ::core::ptr::null_mut::<paste_buffer>();
}
unsafe extern "C" fn paste_time_tree_next(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    return (*(&raw mut PASTE_BY_TIME))
        .range((Bound::Excluded(Reverse((*elm).order)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_prev(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    return (*(&raw mut PASTE_BY_TIME))
        .range(..Reverse((*elm).order))
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_remove(mut elm: *mut paste_buffer) -> *mut paste_buffer {
    (*(&raw mut PASTE_BY_TIME)).remove(&Reverse((*elm).order));
    return elm;
}
unsafe extern "C" fn paste_time_tree_first() -> *mut paste_buffer {
    let ptr = (*(&raw mut PASTE_BY_TIME)).values().next();
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn paste_time_tree_last() -> *mut paste_buffer {
    let ptr = (*(&raw mut PASTE_BY_TIME)).values().next_back();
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
        return paste_time_tree_first();
    }
    return paste_time_tree_next(pb);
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
    pb = paste_time_tree_first();
    while !pb.is_null() && (*pb).automatic == 0 {
        pb = paste_time_tree_next(pb);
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
    };
    if name.is_null() || *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<paste_buffer>();
    }
    pbfind.name = name as *mut ::core::ffi::c_char;
    return paste_name_tree_find(&raw mut pbfind);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn paste_free(mut pb: *mut paste_buffer) {
    paste_fire_event(
        b"paste-buffer-deleted\0".as_ptr() as *const ::core::ffi::c_char,
        (*pb).name,
    );
    paste_name_tree_remove(pb);
    paste_time_tree_remove(pb);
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
    pb = paste_time_tree_last();
    while !pb.is_null() && {
        pb1 = paste_time_tree_prev(pb);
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
    paste_name_tree_insert(pb);
    paste_time_tree_insert(pb);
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
    paste_name_tree_remove(pb);
    free((*pb).name as *mut ::core::ffi::c_void);
    (*pb).name = name;
    if (*pb).automatic != 0 {
        paste_num_automatic = paste_num_automatic.wrapping_sub(1);
    }
    (*pb).automatic = 0 as ::core::ffi::c_int;
    paste_name_tree_insert(pb);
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
    paste_name_tree_insert(pb);
    paste_time_tree_insert(pb);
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
mod tests {
    mod sample {
        //! [`super::super::paste_make_sample`] against the C body it replaced.
        //!
        //! Most cases build the sample twice from the same bytes: once with the
        //! function, once with a reference that still allocates the C way and calls the
        //! same `utf8_strvis` and `strlcpy`. The two have to agree byte for byte,
        //! including where a long or heavily escaped sample is cut, so the change of
        //! owner cannot quietly change the escaped text or the cut position.

        use std::ffi::CStr;
        use std::path::Path;

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
        };
        use crate::platform::libc_bindings::strlcpy;

        use super::super::*;

        unsafe extern "C" {
            unsafe fn xreallocarray(
                _: *mut ::core::ffi::c_void,
                _: size_t,
                _: size_t,
            ) -> *mut ::core::ffi::c_void;
        }

        /// A paste buffer over borrowed bytes. `paste_make_sample` reads only the data
        /// and the size, so no buffer has to be registered with the server.
        fn buffer_over(data: &[u8]) -> paste_buffer {
            let mut pb: paste_buffer = unsafe { ::core::mem::zeroed() };
            pb.data = data.as_ptr() as *mut ::core::ffi::c_char;
            pb.size = data.len() as size_t;
            pb
        }

        /// The C body of `paste_make_sample`: one `xreallocarray` of eight bytes per
        /// source byte, one `utf8_strvis`, and `strlcpy` of the mark at the width.
        ///
        /// # Safety
        /// `pb` must hold at least one byte; `xreallocarray` ends the process on a zero
        /// size, which is what made the empty case worth stating separately.
        unsafe fn reference_sample(pb: *mut paste_buffer) -> Vec<u8> {
            let width: size_t = 200 as size_t;
            let mut len = (*pb).size;
            if len > width {
                len = width;
            }
            let buf = xreallocarray(::core::ptr::null_mut(), len, 8 as size_t)
                as *mut ::core::ffi::c_char;
            let used = utf8_strvis(
                buf,
                (*pb).data,
                len,
                VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
            );
            if (*pb).size > width || used > width {
                strlcpy(buf.offset(width as isize), c"...".as_ptr(), 4 as size_t);
            }
            let bytes = CStr::from_ptr(buf).to_bytes().to_vec();
            free(buf as *mut ::core::ffi::c_void);
            bytes
        }

        fn sample_of(data: &[u8]) -> Vec<u8> {
            let mut pb = buffer_over(data);
            unsafe { paste_make_sample(&raw mut pb) }.into_bytes()
        }

        fn assert_matches_reference(case: &str, data: &[u8]) {
            let mut pb = buffer_over(data);
            let reference = unsafe { reference_sample(&raw mut pb) };
            assert_eq!(
                sample_of(data),
                reference,
                "{case}: the sample no longer matches the C reference",
            );
        }

        /// Bytes whose escape crosses the width: the 200th source byte opens a
        /// multi-byte character that `utf8_strvis` cannot complete, so it is escaped
        /// octally and the cut lands inside that escape.
        fn utf8_across_the_cut() -> Vec<u8> {
            let mut data = vec![b'a'; 199];
            data.extend_from_slice("ééé".as_bytes());
            data
        }

        #[test]
        fn escaped_samples_match_the_c_reference() {
            for (case, data) in [
                ("one byte", vec![b'a']),
                ("nul, control and high bytes", vec![0, 1, 0x7f, 0x80, 0xff]),
                ("tab, newline and escape", b"a\tb\nc\r\x1bd".to_vec()),
                ("just below the width", vec![b'a'; 199]),
                ("exactly the width", vec![b'a'; 200]),
                ("one past the width", vec![b'a'; 201]),
                ("escapes grown past the width", vec![0xff; 60]),
                ("whole multi-byte characters", "→→→→→".as_bytes().to_vec()),
                ("multi-byte character across the cut", utf8_across_the_cut()),
            ] {
                assert_matches_reference(case, &data);
            }
        }

        #[test]
        fn a_sample_at_or_below_the_width_is_not_marked() {
            assert_eq!(sample_of(&vec![b'a'; 199]), vec![b'a'; 199]);
            assert_eq!(sample_of(&vec![b'a'; 200]), vec![b'a'; 200]);
        }

        #[test]
        fn a_longer_buffer_is_cut_at_the_width_and_marked() {
            let mut expected = vec![b'a'; 200];
            expected.extend_from_slice(b"...");
            assert_eq!(sample_of(&vec![b'a'; 201]), expected);
        }

        /// Escaping alone can pass the width even when the buffer does not: sixty high
        /// bytes become four octal digits each.
        #[test]
        fn an_escape_past_the_width_is_cut_at_the_same_place() {
            let sample = sample_of(&vec![0xff; 60]);
            let mut expected = b"\\377".repeat(50);
            expected.truncate(200);
            expected.extend_from_slice(b"...");
            assert_eq!(sample, expected);
        }

        /// The cut is a byte position, so it may fall inside an escape.
        #[test]
        fn the_cut_ignores_character_boundaries() {
            let sample = sample_of(&utf8_across_the_cut());
            let mut expected = vec![b'a'; 199];
            expected.extend_from_slice(b"\\...");
            assert_eq!(sample, expected);
        }

        /// `paste_add`, `paste_set` and the one `paste_replace` call site all refuse a
        /// zero-length buffer, so an empty sample is unreachable in the server. Asking
        /// anyway is still the old `xreallocarray` error, not a one-byte overrun and
        /// not an empty sample: a zero count ends the process under `fatalx` before
        /// any allocation. No interposer is involved; nothing is reserved to refuse.
        #[test]
        fn a_zero_length_buffer_exits_like_fatalx() {
            let run_root = new_run_root("paste-sample-zero-size");

            let output = run_child(&run_root, ZERO_ENV, ZERO_TEST, 0, None);
            let log = child_log(&run_root, ZERO_LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "a zero-length sample did not exit like fatalx: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert_timestamped_fatal(&log, "fatal: xreallocarray: zero size");
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "the child finished a sample of a zero-length buffer",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the paste sample zero-size directory");
        }

        const CHILD_ENV: &str = "SOMA_PASTE_SAMPLE_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "app::paste::tests::sample::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-paste-sample-allocation-";
        const PROCEEDED: &str = "proceeded";

        const ZERO_ENV: &str = "SOMA_PASTE_SAMPLE_ZERO_SIZE_CHILD";
        const ZERO_TEST: &str = "app::paste::tests::sample::zero_length_child";
        const ZERO_LOG_PREFIX: &str = "tmux-paste-sample-zero-";

        /// Bytes the refused reservation asks for: the widest sample, eight per source
        /// byte, the count C passed to `xreallocarray`. The terminator `utf8_strvis`
        /// writes fits in that reservation, so the diagnostic quotes 1600, not 1601.
        /// No other allocation in the child has that size.
        const FAIL_SIZE: usize = SAMPLE_WIDTH * 8;

        /// Source bytes the child samples. Longer than the width so the reservation is
        /// the largest one, and allocated before the interposer is armed.
        const CHILD_SIZE: usize = 300;

        #[test]
        fn sample_allocation_failure_exits_like_fatal() {
            let run_root = new_run_root("paste-sample-buffer");
            let preload = compile_interposer(&run_root);

            let output = spawn(&run_root, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "refused sample allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "the sample aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(
                &log,
                &format!(
                    "fatal: Cannot allocate memory: xreallocarray: allocating {FAIL_SIZE} bytes"
                ),
            );
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "the child finished a sample after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the paste sample failure directory");
        }

        /// Negative control: the same child and the same bytes with only the
        /// interposer removed, so the fatal above is attributable to the injected
        /// failure rather than to the sample or the harness.
        #[test]
        fn sampling_proceeds_without_the_injected_failure() {
            let run_root = new_run_root("paste-sample-proceeds");

            let output = spawn(&run_root, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root.join(PROCEEDED).is_file(),
                "control child never finished a sample",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the paste sample control directory");
        }

        fn spawn(run_root: &Path, preload: Option<&Path>) -> std::process::Output {
            run_child(run_root, CHILD_ENV, CHILD_TEST, FAIL_SIZE, preload)
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"paste-sample-allocation".as_ptr());
            }

            // Built with spare capacity before arming, so neither the source bytes nor
            // their length can be confused with the reservation under test.
            let mut data = Vec::with_capacity(2 * CHILD_SIZE);
            data.resize(CHILD_SIZE, b'a');
            let mut pb = buffer_over(&data);

            arm_interposer();
            let sample = unsafe { paste_make_sample(&raw mut pb) };

            std::fs::write(PROCEEDED, sample.as_bytes())
                .expect("failed to record paste sample progress");
        }

        #[test]
        fn zero_length_child() {
            if std::env::var_os(ZERO_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"paste-sample-zero".as_ptr());
            }

            let mut pb = buffer_over(b"");
            let sample = unsafe { paste_make_sample(&raw mut pb) };

            std::fs::write(PROCEEDED, sample.as_bytes())
                .expect("failed to record paste sample progress");
        }
    }
}
