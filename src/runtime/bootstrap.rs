//! Signal-mask handoff across the pre-runtime client/server daemon forks.
//!
//! Only a copyable libc sigset is kept before fork. In particular, the server
//! must restore this original mask, not the already-blocked mask observed by
//! its nested bootstrap guard.

use std::cell::Cell;
use std::io;
use std::ptr;

use crate::platform::libc_bindings::{SIG_BLOCK, SIG_SETMASK, sigfillset, sigprocmask, sigset_t};

thread_local! {
    static ORIGINAL_MASK: Cell<Option<sigset_t>> = const { Cell::new(None) };
}

pub(crate) fn block_signals() -> io::Result<()> {
    ORIGINAL_MASK.with(|saved| {
        if saved
            .get()
            .is_some()
        {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "bootstrap mask already saved"));
        }
        let mut all = sigset_t {
            __val: [0; 16],
        };
        let mut previous = sigset_t {
            __val: [0; 16],
        };
        // SAFETY: `all` is a writable sigset output for this libc call.
        if unsafe { sigfillset(&raw mut all) } == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both sigsets are live for this process-mask update.
        if unsafe { sigprocmask(SIG_BLOCK, &all, &raw mut previous) } == -1 {
            return Err(io::Error::last_os_error());
        }
        saved.set(Some(previous));
        Ok(())
    })
}

pub(crate) fn restore_signals() -> io::Result<()> {
    ORIGINAL_MASK.with(|saved| {
        let previous = saved
            .get()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "bootstrap mask was not saved"))?;
        // SAFETY: `previous` is the initialized mask saved by `block_signals`.
        if unsafe { sigprocmask(SIG_SETMASK, &previous, ptr::null_mut()) } == -1 {
            return Err(io::Error::last_os_error());
        }
        saved.set(None);
        Ok(())
    })
}

pub(crate) fn original_mask() -> Option<sigset_t> {
    ORIGINAL_MASK.with(Cell::get)
}
