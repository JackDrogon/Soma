use crate::platform::libc_bindings::forkpty;
pub use crate::platform::libc_bindings::{INT_MAX, pid_t, termios, winsize};
pub const fn getptmfd() -> ::core::ffi::c_int {
    INT_MAX
}

/// Forks a child attached to a pseudoterminal while accepting the legacy
/// unused master descriptor argument.
///
/// # Safety
///
/// The output pointers must meet `forkpty`'s requirements. In the child, the
/// caller must use only async-signal-safe operations before exec or `_exit`.
pub unsafe fn fdforkpty(
    _ptmfd: ::core::ffi::c_int,
    mut master: *mut ::core::ffi::c_int,
    mut name: *mut ::core::ffi::c_char,
    mut tio: *mut termios,
    mut ws: *mut winsize,
) -> pid_t {
    // SAFETY: the caller supplies `forkpty`'s raw output and optional input pointers.
    unsafe { forkpty(master, name, tio, ws) }
}
