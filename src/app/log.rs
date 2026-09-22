use std::collections::TryReserveError;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use nix::fcntl::{FcntlArg, FdFlag, fcntl};

use crate::platform::bytes::try_build_bytes;
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::timeval;
use crate::platform::libc_bindings::{
    __errno_location, exit, free, getpid, gettimeofday, snprintf, stravis, strerror, vasprintf,
};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
static mut LOG_FILE: Option<File> = None;
static mut log_level: ::core::ffi::c_int = 0;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_add_level() {
    log_level += 1;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_get_level() -> ::core::ffi::c_int {
    return log_level;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_open(mut name: *const ::core::ffi::c_char) {
    if log_level == 0 as ::core::ffi::c_int {
        return;
    }
    log_close();
    // Failing to open the debug log stays silent: diagnostics must never
    // become the reason a session cannot start.
    if let Ok(file) = log_file_open(&log_file_path(name)) {
        (*(&raw mut LOG_FILE)) = Some(file);
    }
}

/// `tmux-<name>-<pid>.log`, built over the caller's raw bytes because a
/// diagnostic name arrives as a C string and is not required to be UTF-8.
///
/// A refused allocation is the old `xasprintf` failure. `log_open` has already
/// closed the logfile, so `fatal` exits 1 and its own line may be absent.
unsafe fn log_file_path(name: *const ::core::ffi::c_char) -> PathBuf {
    let path = try_build_bytes(|message| {
        message.bytes(b"tmux-");
        unsafe { message.c_str(name) };
        write!(message, "-{}.log", getpid() as ::core::ffi::c_long);
    })
    .unwrap_or_else(|_| unsafe { fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char) });
    PathBuf::from(OsString::from_vec(path))
}

/// Reproduces `fopen(path, "a")`: append to an existing file, else create it
/// with mode 0666 before umask. `OpenOptions` always adds `O_CLOEXEC`, which
/// `fopen` does not, so clear the flag again to keep the descriptor a forked
/// child observes identical to the C base.
fn log_file_open(path: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o666)
        .open(path)?;
    fcntl(file.as_fd(), FcntlArg::F_SETFD(FdFlag::empty()))?;
    Ok(file)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_toggle(mut name: *const ::core::ffi::c_char) {
    if log_level == 0 as ::core::ffi::c_int {
        log_level = 1 as ::core::ffi::c_int;
        log_open(name);
        log_debug(b"log opened\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        log_debug(b"log closed\0".as_ptr() as *const ::core::ffi::c_char);
        log_level = 0 as ::core::ffi::c_int;
        log_close();
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_close() {
    // Dropping the owner closes the descriptor exactly once; every record was
    // already written whole, so there is no buffered tail to flush.
    (*(&raw mut LOG_FILE)) = None;
}
unsafe extern "C" fn log_vwrite(
    mut msg: *const ::core::ffi::c_char,
    mut ap: ::core::ffi::VaList,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    if (*(&raw const LOG_FILE)).is_none() {
        return;
    }
    // Formatting and escaping remain C boundaries pending their own migration.
    if vasprintf(&raw mut s, msg, ap.clone()) == -1 as ::core::ffi::c_int {
        return;
    }
    let escaped = stravis(&raw mut out, s, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL);
    free(s as *mut ::core::ffi::c_void);
    if escaped == -1 as ::core::ffi::c_int {
        return;
    }
    gettimeofday(&raw mut tv, NULL);
    let record = log_record(&tv, prefix, out);
    // Released whether the record was built: a refused allocation must not
    // leak the escaped buffer on the way out.
    free(out as *mut ::core::ffi::c_void);
    let Ok(record) = record else {
        return;
    };
    // The record is one complete buffer, so a prefix is not split from its
    // body on purpose. write_all may still issue more than one syscall and is
    // not atomic; a short or failed write stays best effort, as fprintf was.
    if let Some(file) = (*(&raw mut LOG_FILE)).as_mut() {
        let _ = file.write_all(&record);
    }
}

/// `"%lld.%06d %s%s\n"` over raw bytes: prefix and message keep whatever the
/// C escape boundary produced. A refused allocation abandons the whole record;
/// nothing partial is returned for the sink to write.
unsafe fn log_record(
    tv: &timeval,
    prefix: *const ::core::ffi::c_char,
    out: *const ::core::ffi::c_char,
) -> Result<Vec<u8>, TryReserveError> {
    try_build_bytes(|record| {
        write!(
            record,
            "{}.{:06} ",
            tv.tv_sec as ::core::ffi::c_longlong, tv.tv_usec as ::core::ffi::c_int,
        );
        unsafe {
            record.c_str(prefix);
            record.c_str(out);
        }
        record.bytes(b"\n");
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn log_debug(mut msg: *const ::core::ffi::c_char, mut c2rust_args: ...) {
    let mut ap: ::core::ffi::VaList;
    if (*(&raw const LOG_FILE)).is_none() {
        return;
    }
    ap = c2rust_args.clone();
    log_vwrite(
        msg,
        ap.clone(),
        b"\0".as_ptr() as *const ::core::ffi::c_char,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fatal(mut msg: *const ::core::ffi::c_char, mut c2rust_args: ...) -> ! {
    let mut tmp: [::core::ffi::c_char; 256] = [0; 256];
    let mut ap: ::core::ffi::VaList;
    if snprintf(
        &raw mut tmp as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        b"fatal: %s: \0".as_ptr() as *const ::core::ffi::c_char,
        strerror(*__errno_location()),
    ) < 0 as ::core::ffi::c_int
    {
        exit(1 as ::core::ffi::c_int);
    }
    ap = c2rust_args.clone();
    log_vwrite(msg, ap.clone(), &raw mut tmp as *mut ::core::ffi::c_char);
    exit(1 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fatalx(mut msg: *const ::core::ffi::c_char, mut c2rust_args: ...) -> ! {
    let mut ap: ::core::ffi::VaList;
    ap = c2rust_args.clone();
    log_vwrite(
        msg,
        ap.clone(),
        b"fatal: \0".as_ptr() as *const ::core::ffi::c_char,
    );
    exit(1 as ::core::ffi::c_int);
}

#[cfg(test)]
#[path = "log_allocation_tests.rs"]
mod log_allocation_tests;
#[cfg(test)]
#[path = "log_ownership_tests.rs"]
mod log_ownership_tests;
