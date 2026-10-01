//! Aborting C-heap allocation, from tmux `xmalloc.c`.
//!
//! Remaining Rust callers still free these allocations with `free`.
//! The adapters retire with the last C-heap owner (adapter `xmalloc-c-heap`);
//! they no longer need exported C symbols.
//! A failed libc allocation is reported with the `Errno` read right after it.
#![allow(unsafe_code)]

use core::ffi::c_void;

use nix::errno::Errno;

use crate::platform::libc_bindings::reallocarray;

/// # Safety
/// `ptr` must be null or a live C-heap block.
pub unsafe extern "C" fn xrealloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    // SAFETY: forwarded.
    unsafe { xreallocarray(ptr, 1, size) }
}

/// # Safety
/// `ptr` must be null or a live C-heap block.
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
