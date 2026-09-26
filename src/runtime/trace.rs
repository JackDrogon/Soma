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

    fn transport__poll__start(slot: u32, generation: u32, epoch: u64) {}
    fn transport__poll__done(slot: u32, generation: u32, epoch: u64, ready: u8) {}
    fn pane__output__consumed(slot: u32, generation: u32, epoch: u64) {}
}

use std::future::Future;

use crate::runtime::flow::ResourceEpoch;

pub(crate) async fn poll_transport<F: Future>(source: ResourceEpoch, future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(|context| {
        probes::transport__poll__start!(|| (
            source
                .resource()
                .slot(),
            source
                .resource()
                .generation(),
            source
                .epoch()
                .get(),
        ));
        let result = future
            .as_mut()
            .poll(context);
        probes::transport__poll__done!(|| (
            source
                .resource()
                .slot(),
            source
                .resource()
                .generation(),
            source
                .epoch()
                .get(),
            u8::from(result.is_ready()),
        ));
        result
    })
    .await
}

pub(crate) const ROLE_CLIENT: u8 = 1;
pub(crate) const ROLE_SERVER: u8 = 2;

pub(crate) const SPAWN_PANE: u8 = 1;
pub(crate) const SPAWN_JOB: u8 = 2;
pub(crate) const SPAWN_PIPE_PANE: u8 = 3;

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::{Future, poll_fn};
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};

    use super::{SPAWN_JOB, poll_transport, probes};
    use crate::runtime::flow::ResourceEpoch;
    use crate::runtime::identity::{IoEpoch, ResourceId};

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
        probes::transport__poll__start!(|| {
            evaluations.set(evaluations.get() + 1);
            (3_u32, 5_u32, 7_u64)
        });
        probes::transport__poll__done!(|| {
            evaluations.set(evaluations.get() + 1);
            (3_u32, 5_u32, 7_u64, 1_u8)
        });
        probes::pane__output__consumed!(|| {
            evaluations.set(evaluations.get() + 1);
            (3_u32, 5_u32, 7_u64)
        });
        assert_eq!(evaluations.get(), 0);
    }

    struct TestWake;

    impl Wake for TestWake {
        fn wake(self: Arc<Self>) {}
    }

    #[test]
    fn transport_poll_wrapper_forwards_waker_and_poll_result() {
        let source = ResourceEpoch::new(
            ResourceId::new(3, 5).expect("valid resource identity"),
            IoEpoch::new(7).expect("valid I/O epoch"),
        );
        let polls = Cell::new(0);
        let waker = Waker::from(Arc::new(TestWake));
        let expected_waker = waker.clone();
        let future = poll_fn(|context| {
            assert!(
                context
                    .waker()
                    .will_wake(&expected_waker)
            );
            polls.set(polls.get() + 1);
            match polls.get() {
                1 => Poll::Pending,
                2 => Poll::Ready(11_u8),
                _ => panic!("transport future received an extra poll"),
            }
        });
        let mut wrapped = std::pin::pin!(poll_transport(source, future));
        let mut context = Context::from_waker(&waker);

        assert_eq!(
            wrapped
                .as_mut()
                .poll(&mut context),
            Poll::Pending
        );
        assert_eq!(
            wrapped
                .as_mut()
                .poll(&mut context),
            Poll::Ready(11)
        );
        assert_eq!(polls.get(), 2);
    }
}
