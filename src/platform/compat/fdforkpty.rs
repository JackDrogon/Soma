#![allow(unsafe_code)]

use crate::platform::libc_bindings::forkpty;
pub use crate::platform::libc_bindings::{INT_MAX, pid_t, termios, winsize};

/// Forks a child attached to a pseudoterminal while accepting the legacy
/// unused master descriptor argument.
///
/// # Safety
///
/// The output pointers must meet `forkpty`'s requirements. In the child, the
/// caller must use only async-signal-safe operations before exec or `_exit`.
pub unsafe fn fdforkpty(
    _ptmfd: ::core::ffi::c_int,
    master: *mut ::core::ffi::c_int,
    name: *mut ::core::ffi::c_char,
    tio: *mut termios,
    ws: *mut winsize,
) -> pid_t {
    // SAFETY: the caller supplies `forkpty`'s raw output and optional input pointers.
    unsafe { forkpty(master, name, tio, ws) }
}
