use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::{EOF, MAXPATHLEN, TIOCGSID};
use crate::platform::libc_bindings::{fclose, fgetc, fopen, ioctl, pid_t, tcgetpgrp};
use crate::platform::xmalloc::xrealloc;
use bstr::BString;
use std::os::unix::ffi::OsStrExt;
use std::ptr;

fn process_cwd(pid: pid_t) -> Option<BString> {
    let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    let bytes = path
        .as_os_str()
        .as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let length = bytes
        .len()
        .min(MAXPATHLEN as usize);
    Some(BString::from(&bytes[..length]))
}

/// # Safety
/// `fd` must be live; the returned C allocation belongs to the caller.
pub unsafe fn osdep_get_name(
    fd: ::core::ffi::c_int,
    _tty: *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    let pgrp: pid_t = tcgetpgrp(fd);
    if pgrp == -1 {
        return ptr::null_mut();
    }
    let path = build_c_string_or_fatal(|path| write!(path, "/proc/{pgrp}/cmdline"));
    let f = fopen(path.as_ptr(), c"r".as_ptr());
    if f.is_null() {
        return ptr::null_mut();
    }
    loop {
        let ch = fgetc(f);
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

/// Returns the foreground process group's current directory as owned bytes.
///
/// # Safety
/// `fd` must be live.
pub unsafe fn osdep_get_cwd(fd: ::core::ffi::c_int) -> Option<BString> {
    // tcgetpgrp / TIOCGSID both yield a process-group id (pid_t).
    let pgrp: pid_t = tcgetpgrp(fd);
    if pgrp == -1 {
        return None;
    }
    if let Some(cwd) = process_cwd(pgrp) {
        return Some(cwd);
    }
    let mut sid: pid_t = 0;
    if ioctl(fd, TIOCGSID as ::core::ffi::c_ulong, &raw mut sid) == -1 {
        return None;
    }
    process_cwd(sid)
}
