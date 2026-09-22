//! Optional Linux USDT probe contract.
//!
//! Probe arguments are deliberately limited to scalar runtime metadata. They
//! never include terminal payloads, command arguments, or environment data.
//! `runtime-ready` marks role-signal installation; it does not mean a server is
//! listening, a client is identified, or a user service is ready.
//!
//! The retired `EventHost` runtime also owned the only `wait-*`, `dispatch-*`,
//! `fd-register` and `buffer-*` call sites. They are removed rather than kept as
//! never-firing locations, so a collector cannot mistake an unreachable probe
//! for an idle one. `scripts/perf/README.md` records the resulting contract
//! change for the collector owner.

#[usdt::provider(provider = "soma")]
pub(crate) mod probes {
    fn runtime__start(role: u8) {}
    fn runtime__ready(role: u8) {}
    fn runtime__stop() {}
    fn runtime__stopped() {}

    fn spawn__start(kind: u8) {}
    fn spawn__parent(kind: u8, pid: i32, error: i32) {}
}

pub(crate) const ROLE_CLIENT: u8 = 1;
pub(crate) const ROLE_SERVER: u8 = 2;

pub(crate) const SPAWN_PANE: u8 = 1;
pub(crate) const SPAWN_JOB: u8 = 2;
pub(crate) const SPAWN_PIPE_PANE: u8 = 3;

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{SPAWN_JOB, probes};

    #[test]
    fn disabled_probe_arguments_stay_lazy() {
        let evaluations = Cell::new(0);
        probes::runtime__start!(|| {
            evaluations.set(evaluations.get() + 1);
            1_u8
        });
        probes::spawn__parent!(|| {
            evaluations.set(evaluations.get() + 1);
            (SPAWN_JOB, -1_i32, 5_i32)
        });
        assert_eq!(evaluations.get(), 0);
    }
}
