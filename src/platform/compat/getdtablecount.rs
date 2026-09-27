use crate::app::log::fatal;
pub use crate::platform::libc_bindings::glob_t;
use crate::platform::libc_bindings::{getpid, glob, globfree, snprintf};
use std::ptr;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getdtablecount() -> ::core::ffi::c_int {
    let mut path: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut g: glob_t = glob_t {
        gl_pathc: 0,
        gl_pathv: ptr::null_mut(),
        gl_offs: 0,
        gl_flags: 0,
        gl_closedir: None,
        gl_readdir: None,
        gl_opendir: None,
        gl_lstat: None,
        gl_stat: None,
    };
    let mut n: ::core::ffi::c_int = 0;
    if snprintf(
        &raw mut path as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 4096]>(),
        b"/proc/%ld/fd/*\0".as_ptr() as *const ::core::ffi::c_char,
        getpid() as ::core::ffi::c_long,
    ) < 0
    {
        fatal(b"snprintf overflow\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if glob(&raw mut path as *mut ::core::ffi::c_char, 0, None, &raw mut g) == 0 {
        // glob's path count is a size; the C return is a c_int.
        n = ::core::ffi::c_int::try_from(g.gl_pathc).unwrap_or(::core::ffi::c_int::MAX);
    }
    globfree(&raw mut g);
    return n;
}
