//! Lifetime witnesses for the native resource census.
//!
//! Walking the owner tables answers "what is still reachable". The resource
//! gate asks a different question -- "what is still alive" -- and the two
//! answers differ exactly where the leaks hide: a descriptor whose resource
//! entry is gone while a task still holds a lease, a descriptor moved into a
//! handoff endpoint, a future that finished but has not been reaped, a payload
//! that left its producer. A table walk reports all of those as zero.
//!
//! So the counts follow the values instead of the tables. Every tracked
//! resource carries a witness taken where the role acquires ownership and
//! released by the value's own destructor, which means a count can only fall
//! when the resource genuinely goes away. A witness is a counter entry and
//! nothing else: it never holds a descriptor, a sender or a payload, so
//! observing can never extend a lifetime.
//!
//! [`JoinDebt`] is the one exception, and for the same reason: an exit is owed
//! to whoever observes it, not to whoever happened to be holding the
//! bookkeeping, so its destructor releases nothing and only an observation
//! settles it.
//!
//! Each role runs on one thread and every tracked value is created and
//! destroyed on that thread, so a per-thread ledger is exact rather than
//! approximate. A release with no matching hold means that invariant broke; it
//! is recorded as an imbalance instead of being saturated away, and an
//! imbalance fails the gate.
//!
//! The ledger is diagnostic-only. The internal resource probe compiles it in;
//! every other build compiles it out entirely, which leaves every witness
//! zero-sized, every `begin`, `hold` and `settle` an empty body, and every
//! live count zero. Nothing the census needs is therefore carried by the build
//! that ships: no thread-local, no counter update, no field inside a shipped
//! value.

use std::future::Future;
use std::ops::Deref;

#[cfg(soma_internal_resource_probe)]
pub(crate) use ledger::live_counts;
pub(crate) use ledger::{JoinDebt, Lifetime, Payload};

/// What the ledger currently holds.
///
/// `imbalances` is nonzero only when a witness was released without a matching
/// hold, or a count overflowed. Either way the remaining numbers can no longer
/// be trusted, so the census turns it into a fault.
#[cfg(soma_internal_resource_probe)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LiveCounts {
    pub(crate) tasks: usize,
    pub(crate) join_debt: usize,
    pub(crate) roots: usize,
    pub(crate) leases: usize,
    pub(crate) descriptors: usize,
    pub(crate) registrations: usize,
    pub(crate) payload_bytes: usize,
    pub(crate) payload_storage: usize,
    pub(crate) imbalances: usize,
}

/// A resource whose real lifetime the census follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Tracked {
    /// A spawned future, alive until its own destructor runs. Completing is
    /// not dying: a finished but unreaped task no longer owns a future, while
    /// a task whose abort has only been requested still does.
    Task,
    /// One owned descriptor, alive until it is really closed. Moving it does
    /// not change the count; duplicating it adds one.
    #[cfg(soma_internal_resource_probe)]
    Descriptor,
    /// One reactor registration, alive until the registration itself drops.
    /// Descriptors and registrations are independent: an immediate descriptor
    /// and a restore lease never register.
    Registration,
    /// One resource root. The witness belongs to the allocation the root
    /// shares with its leases, not to the table entry that points at it, so a
    /// table dropped while a lease is outstanding still reports the root it
    /// failed to release.
    Root,
    /// One lease handed to a borrower, witnessed on the borrower itself. A
    /// lease that outlived every table that knew about it is still a lease.
    Lease,
}

impl Payload {
    /// A witness for an allocation whose bytes another owner already counts.
    ///
    /// A TTY owner knows how many submitted bytes are still unwritten but not
    /// which buffer they sit in, so it reports them as unbacked payload. The
    /// task holding that buffer supplies the missing half. Counting the bytes
    /// here as well would report one chunk twice.
    pub(crate) fn hold_storage(storage: usize) -> Self {
        Self::hold(0, storage)
    }
}

/// A descriptor-owning value that carries its own census witnesses.
///
/// The witnesses live inside the value, so the descriptor stays counted while
/// it moves from an unregistered resource into a root, out to a handoff
/// endpoint, or into an `Rc` a task leases -- and it stops being counted only
/// when the value is really dropped, which is when the descriptor is really
/// closed.
pub(crate) struct Descriptor<T> {
    value: T,
    _witness: ledger::DescriptorWitness,
}

impl<T> Descriptor<T> {
    /// A descriptor with no reactor registration of its own.
    pub(crate) fn owned(value: T) -> Self {
        Self {
            value,
            _witness: ledger::DescriptorWitness::owned(),
        }
    }

    /// A descriptor whose type keeps a reactor registration for its whole life.
    pub(crate) fn registered(value: T) -> Self {
        Self {
            value,
            _witness: ledger::DescriptorWitness::registered(),
        }
    }

    /// The carried value, for the call sites where deref coercion does not
    /// apply -- most often behind an `Rc`.
    pub(crate) const fn get(&self) -> &T {
        &self.value
    }

    /// Give the bare value back to a caller that becomes its owner.
    ///
    /// This drops the witnesses while the descriptor is still open, so it is
    /// only correct where ownership leaves the native resource system for good
    /// -- handing the descriptor to another process, or back to code that
    /// closes it itself.
    pub(crate) fn release_ownership(self) -> T {
        self.value
    }
}

impl<T> Deref for Descriptor<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Descriptor<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.value
            .fmt(formatter)
    }
}

/// A spawned future that holds a task witness for exactly as long as the
/// future exists.
///
/// Tokio drops a task's future the moment it completes and keeps only the
/// output until the task is reaped. Counting witnesses therefore counts live
/// futures, not unreaped slots, which is the difference between "still
/// running" and "not yet joined".
pub(crate) fn watch<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let witness = Lifetime::begin(Tracked::Task);
    async move {
        let _witness = witness;
        future.await
    }
}

/// The counting ledger, compiled into the internal resource probe.
#[cfg(soma_internal_resource_probe)]
mod ledger {
    use std::cell::Cell;

    use super::{LiveCounts, Tracked};

    pub(crate) fn live_counts() -> LiveCounts {
        LEDGER.with(|ledger| LiveCounts {
            tasks: ledger
                .tasks
                .get(),
            join_debt: ledger
                .join_debt
                .get(),
            roots: ledger
                .roots
                .get(),
            leases: ledger
                .leases
                .get(),
            descriptors: ledger
                .descriptors
                .get(),
            registrations: ledger
                .registrations
                .get(),
            payload_bytes: ledger
                .payload_bytes
                .get(),
            payload_storage: ledger
                .payload_storage
                .get(),
            imbalances: ledger
                .imbalances
                .get(),
        })
    }

    /// A witness that one `Tracked` resource exists.
    ///
    /// Dropping the witness is the only way to stop counting, so a witness placed
    /// inside the resource it describes makes the count follow the resource
    /// through every move, clone of its owner and change of owner.
    pub(crate) struct Lifetime {
        tracked: Tracked,
    }

    impl Lifetime {
        pub(crate) fn begin(tracked: Tracked) -> Self {
            LEDGER.with(|ledger| ledger.hold(ledger.counter(tracked), 1));
            Self {
                tracked,
            }
        }
    }

    impl Drop for Lifetime {
        fn drop(&mut self) {
            LEDGER.with(|ledger| ledger.release(ledger.counter(self.tracked), 1));
        }
    }

    /// A witness for a tracked task whose exit nobody has observed yet.
    ///
    /// This is the one witness a destructor does not release. Throwing away the
    /// table that tracks a task is not the same as joining it, and a role that
    /// abandoned its tasks owes exactly the debt this has to keep showing. Only
    /// [`JoinDebt::settle`], reached where a real exit is observed, clears it.
    pub(crate) struct JoinDebt(());

    impl JoinDebt {
        pub(crate) fn incur() -> Self {
            LEDGER.with(|ledger| ledger.hold(&ledger.join_debt, 1));
            Self(())
        }

        pub(crate) fn settle(self) {
            LEDGER.with(|ledger| ledger.release(&ledger.join_debt, 1));
        }
    }

    /// A witness for bytes an owner still holds, together with the storage backing
    /// them.
    ///
    /// The two are separate because committing a short read shortens the payload
    /// without returning the allocation, and the gate has to see both.
    #[derive(Debug)]
    pub(crate) struct Payload {
        bytes: usize,
        storage: usize,
    }

    impl Payload {
        pub(crate) fn hold(bytes: usize, storage: usize) -> Self {
            LEDGER.with(|ledger| {
                ledger.hold(&ledger.payload_bytes, bytes);
                ledger.hold(&ledger.payload_storage, storage);
            });
            Self {
                bytes,
                storage,
            }
        }

        /// Restate what the witness covers after the payload changed shape, such
        /// as a commit that truncates the bytes but keeps the allocation.
        pub(crate) fn reshape(&mut self, bytes: usize, storage: usize) {
            LEDGER.with(|ledger| {
                ledger.restate(&ledger.payload_bytes, self.bytes, bytes);
                ledger.restate(&ledger.payload_storage, self.storage, storage);
            });
            self.bytes = bytes;
            self.storage = storage;
        }
    }

    impl Drop for Payload {
        fn drop(&mut self) {
            LEDGER.with(|ledger| {
                ledger.release(&ledger.payload_bytes, self.bytes);
                ledger.release(&ledger.payload_storage, self.storage);
            });
        }
    }

    /// The witnesses a [`super::Descriptor`] carries.
    pub(super) struct DescriptorWitness {
        _descriptor: Lifetime,
        /// A Tokio socket registers with the reactor when it is built and stays
        /// registered for as long as it exists. A raw descriptor does not, so this
        /// is `None` rather than a fabricated registration.
        _registration: Option<Lifetime>,
    }

    impl DescriptorWitness {
        pub(super) fn owned() -> Self {
            Self {
                _descriptor: Lifetime::begin(Tracked::Descriptor),
                _registration: None,
            }
        }

        pub(super) fn registered() -> Self {
            Self {
                _descriptor: Lifetime::begin(Tracked::Descriptor),
                _registration: Some(Lifetime::begin(Tracked::Registration)),
            }
        }
    }

    thread_local! {
        static LEDGER: Ledger = const { Ledger::EMPTY };
    }

    struct Ledger {
        tasks: Cell<usize>,
        join_debt: Cell<usize>,
        roots: Cell<usize>,
        leases: Cell<usize>,
        descriptors: Cell<usize>,
        registrations: Cell<usize>,
        payload_bytes: Cell<usize>,
        payload_storage: Cell<usize>,
        imbalances: Cell<usize>,
    }

    impl Ledger {
        const EMPTY: Self = Self {
            tasks: Cell::new(0),
            join_debt: Cell::new(0),
            roots: Cell::new(0),
            leases: Cell::new(0),
            descriptors: Cell::new(0),
            registrations: Cell::new(0),
            payload_bytes: Cell::new(0),
            payload_storage: Cell::new(0),
            imbalances: Cell::new(0),
        };

        const fn counter(&self, tracked: Tracked) -> &Cell<usize> {
            match tracked {
                Tracked::Task => &self.tasks,
                Tracked::Descriptor => &self.descriptors,
                Tracked::Registration => &self.registrations,
                Tracked::Root => &self.roots,
                Tracked::Lease => &self.leases,
            }
        }

        fn hold(&self, counter: &Cell<usize>, amount: usize) {
            match counter
                .get()
                .checked_add(amount)
            {
                Some(held) => counter.set(held),
                None => self.record_imbalance(),
            }
        }

        fn release(&self, counter: &Cell<usize>, amount: usize) {
            match counter
                .get()
                .checked_sub(amount)
            {
                Some(remaining) => counter.set(remaining),
                None => {
                    counter.set(0);
                    self.record_imbalance();
                }
            }
        }

        fn restate(&self, counter: &Cell<usize>, from: usize, to: usize) {
            self.release(counter, from);
            self.hold(counter, to);
        }

        fn record_imbalance(&self) {
            self.imbalances
                .set(
                    self.imbalances
                        .get()
                        .saturating_add(1),
                );
        }
    }
}

/// Builds without the probe carry no ledger: every witness is zero-sized, every
/// operation on one is empty, and nothing is ever counted.
#[cfg(not(soma_internal_resource_probe))]
mod ledger {
    use super::Tracked;

    pub(crate) struct Lifetime(());

    impl Lifetime {
        pub(crate) fn begin(_tracked: Tracked) -> Self {
            Self(())
        }
    }

    pub(crate) struct JoinDebt(());

    impl JoinDebt {
        pub(crate) fn incur() -> Self {
            Self(())
        }

        pub(crate) fn settle(self) {}
    }

    #[derive(Debug)]
    pub(crate) struct Payload(());

    impl Payload {
        pub(crate) fn hold(_bytes: usize, _storage: usize) -> Self {
            Self(())
        }

        pub(crate) fn reshape(&mut self, _bytes: usize, _storage: usize) {}
    }

    pub(super) struct DescriptorWitness;

    impl DescriptorWitness {
        pub(super) fn owned() -> Self {
            Self
        }

        pub(super) fn registered() -> Self {
            Self
        }
    }

    /// No test can run in this configuration, so the compiler checks the claim
    /// instead of prose: a carrier is laid out exactly like the value it carries.
    const _: () = {
        assert!(size_of::<Lifetime>() == 0);
        assert!(size_of::<Payload>() == 0);
        assert!(size_of::<JoinDebt>() == 0);
        assert!(size_of::<super::Descriptor<std::os::fd::OwnedFd>>() == size_of::<std::os::fd::OwnedFd>());
    };
}

#[cfg(test)]
mod tests {
    //! Every test here reads the ledger back, and only the probe build counts.
    #![cfg(soma_internal_resource_probe)]

    use std::future::pending;
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::rc::Rc;
    use std::time::Duration;

    use tokio::task::{JoinSet, LocalSet};

    use super::*;
    use crate::runtime::build_current_thread;

    /// Counts relative to whatever this thread already holds, so a test never
    /// depends on being the first thing to run on it.
    fn delta(baseline: LiveCounts) -> (usize, usize, usize, usize) {
        let now = live_counts();
        (
            now.tasks - baseline.tasks,
            now.descriptors - baseline.descriptors,
            now.registrations - baseline.registrations,
            now.payload_bytes - baseline.payload_bytes,
        )
    }

    #[test]
    fn a_descriptor_stays_counted_while_a_lease_outlives_its_owner() {
        let (socket, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let baseline = live_counts();
        let root = Rc::new(Descriptor::owned(OwnedFd::from(socket)));
        let lease = Rc::clone(&root);
        assert_eq!(delta(baseline).1, 1);

        // The owner is gone but the descriptor is not: the lease still holds
        // the allocation, so the real descriptor is still open.
        drop(root);
        assert_eq!(delta(baseline).1, 1, "a leased descriptor is still owned");
        assert_descriptor_open(&mut peer);

        drop(lease);
        assert_eq!(delta(baseline).1, 0);
        assert_descriptor_closed(&mut peer);
    }

    /// Handing a descriptor to a new owner has to stop the count without
    /// closing anything, so the released value is checked by using the socket
    /// rather than by trusting the carrier's own bookkeeping.
    #[test]
    fn releasing_ownership_stops_counting_a_descriptor_that_is_still_open() {
        let (socket, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let baseline = live_counts();
        let carrier = Descriptor::registered(OwnedFd::from(socket));
        let (_, descriptors, registrations, _) = delta(baseline);
        assert_eq!((descriptors, registrations), (1, 1));

        let released = carrier.release_ownership();
        assert_eq!(delta(baseline), (0, 0, 0, 0));

        let mut socket = StdUnixStream::from(released);
        socket
            .write_all(b"open")
            .expect("the handed-off descriptor was closed instead of handed over");
        let mut received = [0; 4];
        peer.read_exact(&mut received)
            .expect("the handed-off descriptor carried no data");
        assert_eq!(&received, b"open");

        drop(socket);
        assert_descriptor_closed(&mut peer);
    }

    fn assert_descriptor_open(peer: &mut StdUnixStream) {
        peer.set_nonblocking(true)
            .expect("failed to make the witness test peer nonblocking");
        let mut byte = [0_u8; 1];
        let error = peer
            .read(&mut byte)
            .expect_err("the retained descriptor was unexpectedly closed");
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
    }

    /// Cross-check a count the ledger claims to have released. The wait is
    /// bounded because a child forked by a parallel test can briefly inherit a
    /// copy; only a real close can eventually make this read return zero.
    fn assert_descriptor_closed(peer: &mut StdUnixStream) {
        peer.set_nonblocking(false)
            .expect("failed to make the witness test peer blocking");
        peer.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound the witness descriptor close observation");
        let mut byte = [0_u8; 1];
        assert_eq!(
            peer.read(&mut byte)
                .expect("witness descriptor peer read failed"),
            0,
            "the descriptor was reported closed but the peer saw no EOF"
        );
    }

    #[test]
    fn a_completed_task_stops_being_live_before_it_is_reaped() {
        let runtime = build_current_thread().expect("failed to build the witness test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let baseline = live_counts();
            let mut tasks = JoinSet::new();
            let blocked = tasks.spawn_local(watch(pending::<()>()));
            tasks.spawn_local(watch(async {}));
            assert_eq!(delta(baseline).0, 2);

            // Yielding lets the second task finish. Its output is still
            // unreaped, but its future is destroyed, so it is no longer live.
            tokio::task::yield_now().await;
            assert_eq!(tasks.len(), 2, "the finished task is still unreaped");
            assert_eq!(delta(baseline).0, 1);

            blocked.abort();
            while tasks
                .join_next()
                .await
                .is_some()
            {}
            assert_eq!(delta(baseline).0, 0);
        }));
    }

    #[test]
    fn payload_follows_its_carrier_and_a_commit_keeps_the_storage() {
        let baseline = live_counts();
        let mut witness = Payload::hold(64, 64);
        assert_eq!(delta(baseline).3, 64);

        witness.reshape(8, 64);
        let held = live_counts();
        assert_eq!(held.payload_bytes - baseline.payload_bytes, 8);
        assert_eq!(held.payload_storage - baseline.payload_storage, 64);

        drop(witness);
        let released = live_counts();
        assert_eq!(released.payload_bytes, baseline.payload_bytes);
        assert_eq!(released.payload_storage, baseline.payload_storage);
        assert_eq!(released.imbalances, baseline.imbalances);
    }

    /// A buffer whose bytes another owner already reports must add its
    /// allocation and nothing else, or one chunk would be counted twice.
    #[test]
    fn a_storage_only_witness_never_recounts_bytes_someone_else_reports() {
        let baseline = live_counts();
        let witness = Payload::hold_storage(4096);
        let held = live_counts();
        assert_eq!(held.payload_bytes, baseline.payload_bytes);
        assert_eq!(held.payload_storage - baseline.payload_storage, 4096);

        drop(witness);
        let released = live_counts();
        assert_eq!(released.payload_storage, baseline.payload_storage);
        assert_eq!(released.imbalances, baseline.imbalances);
    }
}
