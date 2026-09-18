use std::io;
use std::mem::MaybeUninit;
use std::os::fd::RawFd;

use core::ffi::c_uint;

use crate::src::platform::libc_bindings::{
    __S_IFMT, S_IFCHR, S_IFREG, fstat, gnu_dev_major, gnu_dev_minor, stat,
};

const LINUX_MEMORY_DEVICE_MAJOR: c_uint = 1;
const LINUX_NULL_MINOR: c_uint = 3;
const LINUX_ZERO_MINOR: c_uint = 5;
const LINUX_FULL_MINOR: c_uint = 7;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FdClass {
    Pollable,
    Immediate(ImmediateKind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ImmediateKind {
    RegularFile,
    Null,
    Full,
    Zero,
}

pub(super) fn classify(fd: RawFd) -> io::Result<FdClass> {
    let mut metadata = MaybeUninit::<stat>::uninit();
    // SAFETY: fstat borrows fd and initializes metadata on success. It neither
    // takes descriptor ownership nor changes descriptor status flags or offset.
    if unsafe { fstat(fd, metadata.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstat returned success, so the complete stat object is initialized.
    let metadata = unsafe { metadata.assume_init() };
    let file_type = (metadata.st_mode as core::ffi::c_int) & __S_IFMT;

    if file_type == S_IFREG {
        return Ok(FdClass::Immediate(ImmediateKind::RegularFile));
    }
    if file_type != S_IFCHR {
        return Ok(FdClass::Pollable);
    }

    // SAFETY: st_rdev is a valid dev_t returned by fstat for this descriptor.
    let (major, minor) = unsafe {
        (
            gnu_dev_major(metadata.st_rdev),
            gnu_dev_minor(metadata.st_rdev),
        )
    };
    if major != LINUX_MEMORY_DEVICE_MAJOR {
        return Ok(FdClass::Pollable);
    }

    Ok(match minor {
        LINUX_NULL_MINOR => FdClass::Immediate(ImmediateKind::Null),
        LINUX_FULL_MINOR => FdClass::Immediate(ImmediateKind::Full),
        LINUX_ZERO_MINOR => FdClass::Immediate(ImmediateKind::Zero),
        _ => FdClass::Pollable,
    })
}

#[cfg(test)]
#[path = "fd_tests.rs"]
mod tests;
