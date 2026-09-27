pub use crate::platform::libc_bindings::{EOF, FILE, MAXPATHLEN, TIOCGSID};
use crate::platform::libc_bindings::{
    fclose, fgetc, fopen, free, ioctl, pid_t, readlink, size_t, ssize_t, tcgetpgrp,
};
use crate::platform::xmalloc::{xasprintf, xrealloc};
use std::ptr;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn osdep_get_name(
    mut fd: ::core::ffi::c_int,
    _tty: *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut f: *mut FILE = ptr::null_mut();
    let mut path: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    // fgetc returns c_int, including EOF.
    let mut ch: i32 = 0;
    // tcgetpgrp returns a process-group id (pid_t).
    let pgrp: pid_t = tcgetpgrp(fd);
    if pgrp == -1 {
        return ptr::null_mut();
    }
    xasprintf(
        &raw mut path,
        b"/proc/%lld/cmdline\0".as_ptr() as *const ::core::ffi::c_char,
        pgrp as ::core::ffi::c_longlong,
    );
    f = fopen(path, b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        free(path as *mut ::core::ffi::c_void);
        return ptr::null_mut();
    }
    free(path as *mut ::core::ffi::c_void);
    buf = ptr::null_mut();
    loop {
        ch = fgetc(f);
        if ch == EOF {
            break;
        }
        if ch == 0 {
            break;
        }
        // One more byte plus the trailing NUL. A cmdline that cannot grow is fatal,
        // not a wrapped allocation.
        let grown = match len.checked_add(2) {
            Some(grown) => grown,
            None => crate::fatalx!("xrealloc: size overflow"),
        };
        buf = xrealloc(buf as *mut ::core::ffi::c_void, grown) as *mut ::core::ffi::c_char;
        let fresh = len;
        len += 1;
        *buf.offset(fresh as isize) = ch as ::core::ffi::c_char;
    }
    if !buf.is_null() {
        *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
    }
    fclose(f);
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn osdep_get_cwd(mut fd: ::core::ffi::c_int) -> *mut ::core::ffi::c_char {
    static mut target: [::core::ffi::c_char; 4097] = [0; 4097];
    let mut path: *mut ::core::ffi::c_char = ptr::null_mut();
    // tcgetpgrp / TIOCGSID both yield a process-group id (pid_t).
    let pgrp: pid_t = tcgetpgrp(fd);
    let mut sid: pid_t = 0;
    let mut n: ssize_t = 0;
    if pgrp == -1 {
        return ptr::null_mut();
    }
    xasprintf(
        &raw mut path,
        b"/proc/%lld/cwd\0".as_ptr() as *const ::core::ffi::c_char,
        pgrp as ::core::ffi::c_longlong,
    );
    n = readlink(path, &raw mut target as *mut ::core::ffi::c_char, MAXPATHLEN as size_t);
    free(path as *mut ::core::ffi::c_void);
    if n == -1 && ioctl(fd, TIOCGSID as ::core::ffi::c_ulong, &raw mut sid) != -1 as ::core::ffi::c_int {
        xasprintf(
            &raw mut path,
            b"/proc/%lld/cwd\0".as_ptr() as *const ::core::ffi::c_char,
            sid as ::core::ffi::c_longlong,
        );
        n = readlink(path, &raw mut target as *mut ::core::ffi::c_char, MAXPATHLEN as size_t);
        free(path as *mut ::core::ffi::c_void);
    }
    if n > 0 {
        target[n as usize] = '\0' as ::core::ffi::c_char;
        return &raw mut target as *mut ::core::ffi::c_char;
    }
    return ptr::null_mut();
}
