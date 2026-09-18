use crate::src::platform::libc_bindings::forkpty;
pub use crate::src::platform::libc_bindings::{
    __pid_t, cc_t, pid_t, speed_t, tcflag_t, termios, termios_input_speed as C2Rust_Unnamed_0,
    termios_output_speed as C2Rust_Unnamed, winsize, INT_MAX, __INT_MAX__,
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
