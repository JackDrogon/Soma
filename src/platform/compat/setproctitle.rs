use crate::src::platform::libc_bindings::{getprogname, prctl, snprintf, strrchr, vsnprintf};
pub use crate::src::platform::libc_bindings::{
    __builtin_va_list, __va_list_tag, size_t, va_list, NULL, PR_SET_NAME,
};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setproctitle(
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut title: [::core::ffi::c_char; 16] = [0; 16];
    let mut name: [::core::ffi::c_char; 16] = [0; 16];
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ap: ::core::ffi::VaList;
    let mut used: ::core::ffi::c_int = 0;
    ap = c2rust_args.clone();
    vsnprintf(
        &raw mut title as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
        fmt,
        ap.clone(),
    );
    used = snprintf(
        &raw mut name as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        getprogname(),
        &raw mut title as *mut ::core::ffi::c_char,
    );
    if used >= ::core::mem::size_of::<[::core::ffi::c_char; 16]>() as ::core::ffi::c_int
    {
        cp = strrchr(
            &raw mut name as *mut ::core::ffi::c_char,
            ' ' as ::core::ffi::c_int,
        );
        if !cp.is_null() {
            *cp = '\0' as ::core::ffi::c_char;
        }
    }
    prctl(PR_SET_NAME, &raw mut name as *mut ::core::ffi::c_char);
}
