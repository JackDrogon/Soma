//! Aborting C-heap allocation, from tmux `xmalloc.c`.
//!
//! These stay `no_mangle` C entry points because the translated modules still
//! reach them through their own `extern "C"` declarations and free the results
//! with `free`. They retire with the last C-heap owner (adapter `xmalloc-c-heap`).
//! A failed libc allocation is reported with the `Errno` read right after it.

use core::ffi::{VaList, c_char, c_int, c_void};
use std::ptr;

use nix::errno::Errno;

use crate::platform::libc_bindings::{
    INT_MAX, calloc, malloc, reallocarray, recallocarray, strdup, strndup, vasprintf, vsnprintf,
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xmalloc(size: usize) -> *mut c_void {
    if size == 0 {
        crate::fatalx!("xmalloc: zero size");
    }
    // SAFETY: plain allocation.
    let ptr = unsafe { malloc(size) };
    if ptr.is_null() {
        crate::fatal!(Errno::last(), "xmalloc: allocating {size} bytes");
    }
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xcalloc(nmemb: usize, size: usize) -> *mut c_void {
    if size == 0 || nmemb == 0 {
        crate::fatalx!("xcalloc: zero size");
    }
    if usize::MAX / nmemb < size {
        crate::fatalx!("xcalloc: nmemb * size > SIZE_MAX");
    }
    // SAFETY: plain allocation.
    let ptr = unsafe { calloc(nmemb, size) };
    if ptr.is_null() {
        crate::fatal!(Errno::last(), "xcalloc: allocating {} bytes", nmemb * size);
    }
    ptr
}

/// # Safety
/// `ptr` must be null or a live C-heap block.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrealloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    // SAFETY: forwarded.
    unsafe { xreallocarray(ptr, 1, size) }
}

/// # Safety
/// `ptr` must be null or a live C-heap block.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xreallocarray(ptr: *mut c_void, nmemb: usize, size: usize) -> *mut c_void {
    if nmemb == 0 || size == 0 {
        crate::fatalx!("xreallocarray: zero size");
    }
    if usize::MAX / nmemb < size {
        crate::fatalx!("xreallocarray: nmemb * size > SIZE_MAX");
    }
    // SAFETY: the caller guarantees `ptr`.
    let new_ptr = unsafe { reallocarray(ptr, nmemb, size) };
    if new_ptr.is_null() {
        crate::fatal!(Errno::last(), "xreallocarray: allocating {} bytes", size * nmemb);
    }
    new_ptr
}

/// # Safety
/// `ptr` must be null or a live C-heap block of `oldnmemb * size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xrecallocarray(
    ptr: *mut c_void,
    oldnmemb: usize,
    nmemb: usize,
    size: usize,
) -> *mut c_void {
    if nmemb == 0 || size == 0 {
        crate::fatalx!("xrecallocarray: zero size");
    }
    if usize::MAX / nmemb < size {
        crate::fatalx!("xrecallocarray: nmemb * size > SIZE_MAX");
    }
    // SAFETY: the caller guarantees `ptr`.
    match unsafe { recallocarray(ptr, oldnmemb, nmemb, size) } {
        Ok(new_ptr) => new_ptr.as_ptr(),
        Err(error) => crate::fatal!(error, "xrecallocarray: allocating {} bytes", size * nmemb),
    }
}

/// # Safety
/// `str` must be a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xstrdup(str: *const c_char) -> *mut c_char {
    // SAFETY: the caller guarantees `str`.
    let cp = unsafe { strdup(str) };
    if cp.is_null() {
        crate::fatal!(Errno::last(), "xstrdup");
    }
    cp
}

/// # Safety
/// `str` must be readable up to `maxlen` bytes or its NUL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xstrndup(str: *const c_char, maxlen: usize) -> *mut c_char {
    // SAFETY: the caller guarantees `str`.
    let cp = unsafe { strndup(str, maxlen) };
    if cp.is_null() {
        crate::fatal!(Errno::last(), "xstrndup");
    }
    cp
}

/// Copies `len` bytes and appends a NUL.
///
/// # Safety
/// `ptr` must be readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xmemdup(ptr: *const c_void, len: usize) -> *mut c_char {
    // SAFETY: the new block has `len + 1` bytes; the caller guarantees the source.
    // An empty copy is skipped, as in C, because `ptr` may then be null.
    unsafe {
        // C's `len + 1` wraps to 0 and `xmalloc` then rejects the zero size.
        let bytes = match len.checked_add(1) {
            Some(bytes) => bytes,
            None => crate::fatalx!("xmalloc: zero size"),
        };
        let cp = xmalloc(bytes).cast::<u8>();
        if len != 0 {
            ptr::copy_nonoverlapping(ptr.cast::<u8>(), cp, len);
        }
        *cp.add(len) = 0;
        cp.cast()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xasprintf(ret: *mut *mut c_char, fmt: *const c_char, args: ...) -> c_int {
    // SAFETY: forwarded.
    unsafe { xvasprintf(ret, fmt, args.clone()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvasprintf(ret: *mut *mut c_char, fmt: *const c_char, ap: VaList) -> c_int {
    // SAFETY: the caller guarantees a writable `ret` and matching arguments.
    let i = unsafe { vasprintf(ret, fmt, ap.clone()) };
    if i == -1 || unsafe { (*ret).is_null() } {
        crate::fatal!(Errno::last(), "xvasprintf");
    }
    i
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xsnprintf(str: *mut c_char, len: usize, fmt: *const c_char, args: ...) -> c_int {
    // SAFETY: forwarded.
    unsafe { xvsnprintf(str, len, fmt, args.clone()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xvsnprintf(str: *mut c_char, len: usize, fmt: *const c_char, ap: VaList) -> c_int {
    if len > INT_MAX as usize {
        crate::fatalx!("xsnprintf: len > INT_MAX");
    }
    // SAFETY: the caller guarantees `str` has `len` bytes and matching arguments.
    let i = unsafe { vsnprintf(str, len, fmt, ap.clone()) };
    if i < 0 || i >= len as c_int {
        crate::fatalx!("xsnprintf: overflow");
    }
    i
}
