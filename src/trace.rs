//! Optional Linux USDT probe contract.
//!
//! Probe arguments are deliberately limited to scalar runtime metadata. They
//! never include terminal payloads, command arguments, or environment data.
//! `runtime-ready` marks backend initialization and role-signal handoff; it
//! does not mean a server is listening, a client is identified, or a user
//! service is ready.

use std::io;

use crate::runtime::EventToken;

#[usdt::provider(provider = "soma")]
pub(crate) mod probes {
    fn runtime__start(role: u8) {}
    fn runtime__ready(role: u8) {}
    fn runtime__stop() {}
    fn runtime__stopped() {}

    fn wait__start(mode: u8) {}
    fn wait__done(outcome: u8) {}

    fn dispatch__start(token: u64, fd: i32, events: i16) {}
    fn dispatch__done(token: u64) {}
    fn fd__register(fd: i32, kind: u8, status: i32) {}

    fn buffer__read(token: u64, fd: i32, result: i64, errno: i32) {}
    fn buffer__write(token: u64, fd: i32, result: i64, errno: i32) {}

    fn spawn__start(kind: u8) {}
    fn spawn__parent(kind: u8, pid: i32, error: i32) {}
}

pub(crate) const ROLE_CLIENT: u8 = 1;
pub(crate) const ROLE_SERVER: u8 = 2;

pub(crate) const WAIT_BLOCK: u8 = 0;
pub(crate) const WAIT_NONBLOCK: u8 = 1;
pub(crate) const WAIT_COMPLETED: u8 = 0;
pub(crate) const WAIT_ERROR: u8 = 1;

pub(crate) const FD_UNKNOWN: u8 = 0;
pub(crate) const FD_POLLABLE: u8 = 1;
pub(crate) const FD_REGULAR_FILE: u8 = 2;
pub(crate) const FD_NULL: u8 = 3;
pub(crate) const FD_FULL: u8 = 4;
pub(crate) const FD_ZERO: u8 = 5;

pub(crate) const SPAWN_PANE: u8 = 1;
pub(crate) const SPAWN_JOB: u8 = 2;
pub(crate) const SPAWN_PIPE_PANE: u8 = 3;

/// Packs a one-based slot in bits 0..32 and its reuse generation in bits 32..64.
///
/// The invalid `{ slot: 0, generation: 0 }` token therefore remains zero.
pub(crate) const fn pack_token(token: EventToken) -> u64 {
    ((token.generation as u64) << 32) | token.slot as u64
}

pub(crate) fn io_result(result: &io::Result<usize>) -> (i64, i32) {
    match result {
        Ok(length) => (*length as i64, 0),
        Err(error) => (-1, error.raw_os_error().unwrap_or(0)),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, io};

    use super::{SPAWN_JOB, io_result, pack_token, probes};
    use crate::runtime::EventToken;

    #[test]
    fn token_pack_preserves_slot_and_generation() {
        assert_eq!(pack_token(EventToken::INVALID), 0);
        assert_eq!(
            pack_token(EventToken {
                slot: 0x89ab_cdef,
                generation: 0x0123_4567,
            }),
            0x0123_4567_89ab_cdef,
        );
    }

    #[test]
    fn disabled_probe_arguments_stay_lazy() {
        let evaluations = Cell::new(0);
        probes::runtime__start!(|| {
            evaluations.set(evaluations.get() + 1);
            1_u8
        });
        probes::dispatch__start!(|| {
            evaluations.set(evaluations.get() + 1);
            (1_u64, -1_i32, 2_i16)
        });
        probes::spawn__parent!(|| {
            evaluations.set(evaluations.get() + 1);
            (SPAWN_JOB, -1_i32, 5_i32)
        });
        assert_eq!(evaluations.get(), 0);
    }

    #[test]
    fn io_result_preserves_signed_result_and_errno() {
        assert_eq!(io_result(&Ok(17)), (17_i64, 0_i32));
        assert_eq!(
            io_result(&Err(io::Error::from_raw_os_error(-5))),
            (-1_i64, -5_i32),
        );
    }
}
