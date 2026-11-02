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
//! The crate-private join-debt witness is the one exception, and for the same reason: an exit is owed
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

use std::fmt;
use std::ops::Deref;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};

use super::descriptor_witness::DescriptorWitness;

/// A descriptor-owning value that carries its own census witnesses.
///
/// The witnesses live inside the value, so the descriptor stays counted while
/// it moves from an unregistered resource into a root, out to a handoff
/// endpoint, or into an `Rc` a task leases -- and it stops being counted only
/// when the value is really dropped, which is when the descriptor is really
/// closed.
///
/// # Examples
///
/// ```
/// use std::os::fd::AsRawFd;
/// use std::rc::Rc;
///
/// use soma_runtime::witness::descriptor::Descriptor;
///
/// let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// let original = socket.as_raw_fd();
/// let owner = Rc::new(Descriptor::owned(socket));
/// let lease = Rc::clone(&owner);
/// drop(owner);
/// assert_eq!(lease.as_raw_fd(), original);
/// assert!(
///     lease
///         .peer_addr()
///         .is_ok()
/// );
/// ```
pub struct Descriptor<T> {
    value: T,
    _witness: DescriptorWitness,
}

impl<T> Descriptor<T> {
    /// A descriptor with no reactor registration of its own.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::witness::descriptor::Descriptor;
    ///
    /// let file = std::fs::File::open("/dev/null").unwrap();
    /// let original = file.as_raw_fd();
    /// let descriptor = Descriptor::owned(file);
    /// assert_eq!(descriptor.as_raw_fd(), original);
    /// ```
    pub fn owned(value: T) -> Self {
        Self {
            value,
            _witness: DescriptorWitness::owned(),
        }
    }

    /// A descriptor whose type keeps a reactor registration for its whole life.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::os::fd::AsRawFd;
    ///
    /// use soma_runtime::witness::descriptor::Descriptor;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
    /// let original = socket.as_raw_fd();
    /// let descriptor = Descriptor::registered(socket);
    /// assert_eq!(descriptor.as_raw_fd(), original);
    /// assert!(
    ///     descriptor
    ///         .peer_addr()
    ///         .is_ok()
    /// );
    /// ```
    pub fn registered(value: T) -> Self {
        Self {
            value,
            _witness: DescriptorWitness::registered(),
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
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::{Read, Write};
    ///
    /// use soma_runtime::witness::descriptor::Descriptor;
    ///
    /// # let (socket, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// # peer.set_read_timeout(Some(std::time::Duration::from_secs(1))).unwrap();
    /// let descriptor = Descriptor::owned(socket);
    /// let mut socket = descriptor.release_ownership();
    /// socket
    ///     .write_all(b"open")
    ///     .unwrap();
    /// let mut received = [0; 4];
    /// peer.read_exact(&mut received)
    ///     .unwrap();
    /// assert_eq!(&received, b"open");
    /// ```
    pub fn release_ownership(self) -> T {
        self.value
    }
}

impl<T> Deref for Descriptor<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: AsFd> AsFd for Descriptor<T> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.value
            .as_fd()
    }
}

impl<T: AsRawFd> AsRawFd for Descriptor<T> {
    fn as_raw_fd(&self) -> RawFd {
        self.value
            .as_raw_fd()
    }
}

impl<T: fmt::Debug> fmt::Debug for Descriptor<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value
            .fmt(formatter)
    }
}

/// No test can run in this configuration, so the compiler checks the claim
/// instead of prose: a carrier is laid out exactly like the value it carries.
#[cfg(not(soma_internal_resource_probe))]
const _: () = {
    use std::os::fd::OwnedFd;
    assert!(size_of::<Descriptor<OwnedFd>>() == size_of::<OwnedFd>());
};

// Every test here reads the ledger back, and only the probe build counts.
#[cfg(test)]
#[cfg(soma_internal_resource_probe)]
mod tests {
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use crate::witness::ledger::{LiveCounts, live_counts};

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
}
