#![allow(unsafe_code)]

use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::PR_SET_NAME;
use crate::platform::libc_bindings::{getprogname, prctl, snprintf, strrchr, vsnprintf};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setproctitle(fmt: *const ::core::ffi::c_char, c2rust_args: ...) {
    let mut title: [::core::ffi::c_char; 16] = [0; 16];
    let mut name: [::core::ffi::c_char; 16] = [0; 16];
    let program_name = getprogname();
    let program_name = build_c_string_or_fatal(|writer| writer.bytes(&program_name));
    let ap = c2rust_args.clone();
    vsnprintf(
        &raw mut title as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 16]>(),
        fmt,
        ap.clone(),
    );
    let used = snprintf(
        &raw mut name as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 16]>(),
        c"%s: %s".as_ptr(),
        program_name.as_ptr(),
        &raw mut title as *mut ::core::ffi::c_char,
    );
    if used >= size_of::<[::core::ffi::c_char; 16]>() as i32 {
        let cp = strrchr(&raw mut name as *mut ::core::ffi::c_char, ' ' as ::core::ffi::c_int);
        if !cp.is_null() {
            *cp = '\0' as ::core::ffi::c_char;
        }
    }
    prctl(PR_SET_NAME, &raw mut name as *mut ::core::ffi::c_char);
}
