use crate::src::platform::libc_bindings::forkpty;
pub use crate::src::platform::libc_bindings::{
    pid_t, termios, winsize, INT_MAX,
};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getptmfd() -> ::core::ffi::c_int {
    return INT_MAX;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fdforkpty(
    _ptmfd: ::core::ffi::c_int,
    mut master: *mut ::core::ffi::c_int,
    mut name: *mut ::core::ffi::c_char,
    mut tio: *mut termios,
    mut ws: *mut winsize,
) -> pid_t {
    return forkpty(master, name, tio, ws);
}
