#![allow(unsafe_code)]

use crate::geometry::Size;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::{EOF, MAXPATHLEN, TIOCGSID};
use crate::platform::libc_bindings::{FIONREAD, TIOCSWINSZ, fclose, fgetc, fopen, ioctl, tcgetpgrp, winsize};
use crate::platform::libc_bindings::{GLOB_NOMATCH, GLOB_NOSPACE, glob, glob_t, globfree};
use bstr::BString;
use nix::errno::Errno;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::{ffi::CStr, mem};

fn process_cwd(pid: i32) -> Option<BString> {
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

/// Returns the foreground process's argv[0] bytes; Linux does not need the tty name.
pub(crate) fn osdep_get_name(fd: Option<BorrowedFd<'_>>, _tty: &[u8]) -> Option<BString> {
    let fd = fd?;
    // SAFETY: the borrowed descriptor is live. fopen owns the stream, read only until NUL/EOF and closed once.
    unsafe {
        let pgrp = tcgetpgrp(fd.as_raw_fd());
        if pgrp == -1 {
            return None;
        }
        let path = build_c_string_or_fatal(|path| write!(path, "/proc/{pgrp}/cmdline"));
        let stream = fopen(path.as_ptr(), c"r".as_ptr());
        if stream.is_null() {
            return None;
        }
        let mut name = Vec::new();
        loop {
            let byte = fgetc(stream);
            if byte == EOF || byte == 0 {
                break;
            }
            name.push(byte as u8);
        }
        fclose(stream);
        if name.is_empty() {
            None
        } else {
            Some(BString::from(name))
        }
    }
}

/// Returns the foreground process group's current directory as owned bytes.
pub(crate) fn osdep_get_cwd(fd: Option<BorrowedFd<'_>>) -> Option<BString> {
    let fd = fd?;
    // SAFETY: the borrowed descriptor stays live; TIOCGSID writes one pid_t to the initialized local sid.
    unsafe {
        let pgrp = tcgetpgrp(fd.as_raw_fd());
        if pgrp == -1 {
            return None;
        }
        if let Some(cwd) = process_cwd(pgrp) {
            return Some(cwd);
        }
        let mut sid: i32 = 0;
        if ioctl(fd.as_raw_fd(), TIOCGSID as u64, &raw mut sid) == -1 {
            return None;
        }
        process_cwd(sid)
    }
}

/// Applies the kernel's 16-bit size representation, including tmux's truncated pixel products.
pub(crate) fn set_terminal_size(fd: BorrowedFd<'_>, size: Size, pixels: Size) -> Result<(), Errno> {
    let columns = size.width as u16;
    let rows = size.height as u16;
    let size = winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: (u64::from(pixels.width) * u64::from(columns)) as u16,
        ws_ypixel: (u64::from(pixels.height) * u64::from(rows)) as u16,
    };
    // SAFETY: the borrowed descriptor is live; TIOCSWINSZ reads only this initialized winsize synchronously.
    let result = unsafe { ioctl(fd.as_raw_fd(), TIOCSWINSZ as u64, &size) };
    if result == -1 { Err(Errno::last()) } else { Ok(()) }
}

/// Failed FIONREAD and EOF both mean no pending bytes, as in pane destruction's original predicate.
pub(crate) fn has_pending_data(fd: BorrowedFd<'_>) -> bool {
    let mut bytes_available: i32 = 0;
    // SAFETY: the borrowed descriptor is live and FIONREAD writes exactly one integer into this local.
    let result = unsafe { ioctl(fd.as_raw_fd(), FIONREAD as u64, &raw mut bytes_available) };
    result != -1 && bytes_available > 0
}

pub(crate) enum GlobError {
    NoMatch,
    NoSpace,
    Other,
}

/// Expands with C flags=0 and locale ordering, copying all path bytes before releasing libc's list.
pub(crate) fn glob_matches(pattern: &CStr) -> Result<Vec<BString>, GlobError> {
    // SAFETY: zero is valid for glob_t; the terminated pattern is live. On success libc owns gl_pathc
    // terminated paths; they are copied before globfree releases the list on every result class.
    unsafe {
        let mut matches: glob_t = mem::zeroed();
        let result = match glob(pattern.as_ptr(), 0, None, &mut matches) {
            0 => {
                let mut paths = Vec::with_capacity(matches.gl_pathc);
                for index in 0..matches.gl_pathc {
                    let path = CStr::from_ptr(
                        *matches
                            .gl_pathv
                            .add(index),
                    );
                    paths.push(BString::from(path.to_bytes()));
                }
                Ok(paths)
            }
            GLOB_NOMATCH => Err(GlobError::NoMatch),
            GLOB_NOSPACE => Err(GlobError::NoSpace),
            _ => Err(GlobError::Other),
        };
        globfree(&mut matches);
        result
    }
}
