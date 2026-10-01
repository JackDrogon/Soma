//! Signal-mask handoff across the pre-runtime client/server daemon forks.
//!
//! Only a copyable libc sigset is kept before fork. In particular, the server
//! must restore this original mask, not the already-blocked mask observed by
//! its nested bootstrap guard.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::io;
use std::mem;

use nix::sys::signal::{SigSet, SigmaskHow};

use crate::platform::libc_bindings::sigset_t;

thread_local! {
    static ORIGINAL_MASK: Cell<Option<SigSet>> = const { Cell::new(None) };
}

pub(crate) fn block_signals() -> io::Result<()> {
    ORIGINAL_MASK.with(|saved| {
        if saved
            .get()
            .is_some()
        {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "bootstrap mask already saved"));
        }
        let previous = SigSet::all()
            .thread_swap_mask(SigmaskHow::SIG_BLOCK)
            .map_err(io::Error::from)?;
        saved.set(Some(previous));
        Ok(())
    })
}

pub(crate) fn restore_signals() -> io::Result<()> {
    ORIGINAL_MASK.with(|saved| {
        let previous = saved
            .get()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "bootstrap mask was not saved"))?;
        previous
            .thread_set_mask()
            .map_err(io::Error::from)?;
        saved.set(None);
        Ok(())
    })
}

pub(crate) fn original_mask() -> Option<sigset_t> {
    ORIGINAL_MASK.with(|saved| {
        saved
            .get()
            .map(|mask| {
                // SAFETY: `SigSet` is transparent over libc's initialized `sigset_t`;
                // this fixed Linux ABI mirror has the same size and accepts every bit pattern.
                unsafe { mem::transmute(mask) }
            })
    })
}
