unsafe extern "C" {
    pub type event_base;
    #[cfg(not(feature = "tokio-backend"))]
    #[link_name = "soma_event_init"]
    unsafe fn event_init() -> *mut event_base;
    unsafe fn xrealloc(
        _: *mut ::core::ffi::c_void,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
}
use crate::libc_bindings::{
    fclose, fgetc, fopen, free, ioctl, readlink, setenv, tcgetpgrp, unsetenv,
};
pub use crate::libc_bindings::{
    _IO_FILE, _IO_codecvt, _IO_lock_t, _IO_marker, _IO_wide_data, FILE, __off_t, __off64_t,
    __pid_t, __uint64_t, EOF, MAXPATHLEN, PATH_MAX, TIOCGSID, pid_t, size_t, ssize_t,
};
pub use crate::libc_bindings::NULL;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn osdep_get_name(
    mut fd: ::core::ffi::c_int,
    mut tty: *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut len: size_t = 0;
    let mut ch: ::core::ffi::c_int = 0;
    let mut pgrp: pid_t = 0;
    pgrp = tcgetpgrp(fd) as pid_t;
    if pgrp == -1 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    xasprintf(
        &raw mut path,
        b"/proc/%lld/cmdline\0".as_ptr() as *const ::core::ffi::c_char,
        pgrp as ::core::ffi::c_longlong,
    );
    f = fopen(path, b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        free(path as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    free(path as *mut ::core::ffi::c_void);
    len = 0 as size_t;
    buf = ::core::ptr::null_mut::<::core::ffi::c_char>();
    loop {
        ch = fgetc(f);
        if ch == EOF {
            break;
        }
        if ch == '\0' as ::core::ffi::c_int {
            break;
        }
        buf = xrealloc(buf as *mut ::core::ffi::c_void, len.wrapping_add(2 as size_t))
            as *mut ::core::ffi::c_char;
        let c2rust_fresh0 = len;
        len = len.wrapping_add(1);
        *buf.offset(c2rust_fresh0 as isize) = ch as ::core::ffi::c_char;
    }
    if !buf.is_null() {
        *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
    }
    fclose(f);
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn osdep_get_cwd(
    mut fd: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    static mut target: [::core::ffi::c_char; 4097] = [0; 4097];
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut pgrp: pid_t = 0;
    let mut sid: pid_t = 0;
    let mut n: ssize_t = 0;
    pgrp = tcgetpgrp(fd) as pid_t;
    if pgrp == -1 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    xasprintf(
        &raw mut path,
        b"/proc/%lld/cwd\0".as_ptr() as *const ::core::ffi::c_char,
        pgrp as ::core::ffi::c_longlong,
    );
    n = readlink(
        path,
        &raw mut target as *mut ::core::ffi::c_char,
        MAXPATHLEN as size_t,
    );
    free(path as *mut ::core::ffi::c_void);
    if n == -1 as ssize_t
        && ioctl(fd, TIOCGSID as ::core::ffi::c_ulong, &raw mut sid)
            != -1 as ::core::ffi::c_int
    {
        xasprintf(
            &raw mut path,
            b"/proc/%lld/cwd\0".as_ptr() as *const ::core::ffi::c_char,
            sid as ::core::ffi::c_longlong,
        );
        n = readlink(
            path,
            &raw mut target as *mut ::core::ffi::c_char,
            MAXPATHLEN as size_t,
        );
        free(path as *mut ::core::ffi::c_void);
    }
    if n > 0 as ssize_t {
        target[n as usize] = '\0' as ::core::ffi::c_char;
        return &raw mut target as *mut ::core::ffi::c_char;
    }
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn osdep_event_init() -> *mut event_base {
    #[cfg(feature = "tokio-backend")]
    {
        return ::core::ptr::NonNull::<u8>::dangling().as_ptr() as *mut event_base;
    }
    #[cfg(not(feature = "tokio-backend"))]
    {
    let mut base: *mut event_base = ::core::ptr::null_mut::<event_base>();
    setenv(
        b"EVENT_NOEPOLL\0".as_ptr() as *const ::core::ffi::c_char,
        b"1\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    base = event_init() as *mut event_base;
    unsetenv(b"EVENT_NOEPOLL\0".as_ptr() as *const ::core::ffi::c_char);
    return base;
    }
}
