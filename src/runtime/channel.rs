//! Bounded owner channels that can answer for themselves.
//!
//! An owner hands work to its transport task over a bounded channel, and three
//! separate things about that channel matter to the resource gate: how many of
//! its message slots are spoken for, how many messages are really waiting, and
//! how many bytes those messages carry. None of the three can be read back
//! from a Tokio channel after the fact. `Receiver::len` needs the receiving
//! half, which lives inside the task; a permit a producer is holding is
//! invisible from either half; and nothing at all can look inside a queued
//! message.
//!
//! So a channel keeps a ledger of its own, shared by both halves and moved
//! only where a message really moves: when a send succeeds, when a receive
//! takes one back out, and in the destructor of any message the channel drops
//! by itself. A receiver thrown away with messages still queued therefore
//! returns them to the ledger without anyone having to remember to say so, and
//! a permit a task still holds keeps its slot spoken for until the task really
//! lets go.
//!
//! What a queued message contributes is the message type's own answer
//! ([`Queued`]), because only it knows whether its bytes are already witnessed
//! somewhere else -- payload in transit carries a witness of its own, and a TTY
//! chunk's bytes are reported by the owner's write progress. Reporting those
//! bytes here as well would count one buffer twice.
//!
//! The ledgers are registered weakly for the role thread, so the census reaches
//! every channel whether or not an owner still holds the sending half, and
//! observing one can never keep it alive.
//!
//! An ordinary build compiles all of this away: there is no ledger and no
//! registry, and a carried message is laid out exactly like the message.

use tokio::sync::mpsc;
use tokio::sync::mpsc::error::{SendError, TryRecvError, TrySendError};

#[cfg(any(test, soma_internal_resource_probe))]
use std::cell::RefCell;
#[cfg(any(test, soma_internal_resource_probe))]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(any(test, soma_internal_resource_probe))]
use std::sync::{Arc, Weak};

/// What a message adds to the payload census while it waits in a channel.
///
/// A message whose bytes are already counted elsewhere -- by a witness the
/// payload carries, or by an owner that tracks its own submitted bytes --
/// reports only what that other counter cannot see, which is usually nothing
/// at all.
pub(crate) trait Queued {
    /// Bytes this message owns that nothing else reports, and the storage
    /// behind them.
    fn queued_payload(&self) -> (usize, usize);
}

/// Output an owner has handed over as a bare buffer. Nothing else can reach it
/// while it waits, so the channel answers for all of it.
impl Queued for Vec<u8> {
    fn queued_payload(&self) -> (usize, usize) {
        (self.len(), self.capacity())
    }
}

pub(crate) fn bounded<T: Queued>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    assert!(capacity > 0, "an owner channel must have a message slot");
    let (sender, receiver) = mpsc::channel(capacity);
    #[cfg(any(test, soma_internal_resource_probe))]
    let ledger = register(capacity);
    (
        Sender {
            inner: sender,
            #[cfg(any(test, soma_internal_resource_probe))]
            ledger: Arc::clone(&ledger),
        },
        Receiver {
            inner: receiver,
            // The receiving half keeps the ledger reachable, so a channel an
            // owner has let go of still reports what its task is holding.
            #[cfg(any(test, soma_internal_resource_probe))]
            _ledger: ledger,
        },
    )
}

/// Report every owner channel this role thread still has.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) fn census(census: &mut super::census::ResourceCensus) {
    for ledger in live_ledgers() {
        ledger.report(census);
    }
    census.cover(super::census::OwnerFamily::OwnerChannels);
}

// ---------------------------------------------------------------------------
// The two halves, and the permit between them.
// ---------------------------------------------------------------------------

pub(crate) struct Sender<T: Queued> {
    inner: mpsc::Sender<Carried<T>>,
    #[cfg(any(test, soma_internal_resource_probe))]
    ledger: Arc<Ledger>,
}

impl<T: Queued> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self
                .inner
                .clone(),
            #[cfg(any(test, soma_internal_resource_probe))]
            ledger: Arc::clone(&self.ledger),
        }
    }
}

impl<T: Queued> Sender<T> {
    pub(crate) fn try_send(&self, message: T) -> Result<(), TrySendError<T>> {
        self.inner
            .try_send(self.carry(message))
            .map_err(|error| match error {
                TrySendError::Full(carried) => TrySendError::Full(carried.take()),
                TrySendError::Closed(carried) => TrySendError::Closed(carried.take()),
            })
    }

    pub(crate) async fn send(&self, message: T) -> Result<(), SendError<T>> {
        // A waiting send still belongs to the caller. Occupying a slot before
        // Tokio admits it makes a full channel report more queued messages
        // than it has room for, and dropping the payload to hide that overflow
        // would make the waiting message disappear.
        let permit = match self
            .inner
            .reserve()
            .await
        {
            Ok(permit) => permit,
            Err(_) => return Err(SendError(message)),
        };
        permit.send(self.carry(message));
        Ok(())
    }

    /// Claim a slot without waiting, for an owner that only wants to move a
    /// chunk when the channel can already take it.
    pub(crate) fn try_reserve(&self) -> Result<Permit<'_, T>, TrySendError<()>> {
        let inner = self
            .inner
            .try_reserve()?;
        Ok(Permit {
            inner,
            #[cfg(any(test, soma_internal_resource_probe))]
            reservation: Reservation::hold(Arc::clone(&self.ledger)),
        })
    }

    /// Hold a slot open before there is a message to put in it. The slot stays
    /// spoken for until the permit is used or dropped, which is what makes a
    /// task parked on a reservation visible.
    pub(crate) async fn reserve_owned(self) -> Result<OwnedPermit<T>, SendError<()>> {
        #[cfg(any(test, soma_internal_resource_probe))]
        let ledger = Arc::clone(&self.ledger);
        let inner = self
            .inner
            .reserve_owned()
            .await?;
        Ok(OwnedPermit {
            inner,
            #[cfg(any(test, soma_internal_resource_probe))]
            reservation: Reservation::hold(ledger),
        })
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.inner
            .is_closed()
    }

    fn carry(&self, message: T) -> Carried<T> {
        Carried {
            #[cfg(any(test, soma_internal_resource_probe))]
            slot: Slot::occupy(Arc::clone(&self.ledger), &message),
            message,
        }
    }

    /// The ledger's own numbers, for the tests that have to see a slot move.
    #[cfg(test)]
    pub(crate) fn accounting(&self) -> ChannelAccounting {
        self.ledger
            .accounting()
    }
}

pub(crate) struct Receiver<T: Queued> {
    inner: mpsc::Receiver<Carried<T>>,
    #[cfg(any(test, soma_internal_resource_probe))]
    _ledger: Arc<Ledger>,
}

impl<T: Queued> Receiver<T> {
    pub(crate) async fn recv(&mut self) -> Option<T> {
        self.inner
            .recv()
            .await
            .map(Carried::take)
    }

    pub(crate) fn try_recv(&mut self) -> Result<T, TryRecvError> {
        self.inner
            .try_recv()
            .map(Carried::take)
    }

    pub(crate) fn poll_recv(&mut self, context: &mut std::task::Context<'_>) -> std::task::Poll<Option<T>> {
        self.inner
            .poll_recv(context)
            .map(|got| got.map(Carried::take))
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.inner
            .is_closed()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.inner
            .is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.inner
            .len()
    }
}

/// A slot reserved ahead of the message that will fill it, borrowed from the
/// sender that claimed it.
pub(crate) struct Permit<'a, T: Queued> {
    inner: mpsc::Permit<'a, Carried<T>>,
    #[cfg(any(test, soma_internal_resource_probe))]
    reservation: Reservation,
}

impl<T: Queued> Permit<'_, T> {
    pub(crate) fn send(self, message: T) {
        // The message takes over the slot the reservation was holding; the
        // reservation itself is released when it drops at the end of the call.
        #[cfg(any(test, soma_internal_resource_probe))]
        let slot = Slot::occupy(
            Arc::clone(
                &self
                    .reservation
                    .ledger,
            ),
            &message,
        );
        self.inner
            .send(Carried {
                #[cfg(any(test, soma_internal_resource_probe))]
                slot,
                message,
            });
    }
}

/// A slot reserved ahead of the message that will fill it.
pub(crate) struct OwnedPermit<T: Queued> {
    inner: mpsc::OwnedPermit<Carried<T>>,
    #[cfg(any(test, soma_internal_resource_probe))]
    reservation: Reservation,
}

impl<T: Queued> OwnedPermit<T> {
    /// Fill the reserved slot. The sender Tokio returns is dropped here, as
    /// every caller of this channel family already did with the plain permit.
    pub(crate) fn send(self, message: T) {
        // The message takes over the slot the reservation was holding; the
        // reservation itself is released when it drops at the end of the call.
        #[cfg(any(test, soma_internal_resource_probe))]
        let slot = Slot::occupy(
            Arc::clone(
                &self
                    .reservation
                    .ledger,
            ),
            &message,
        );
        let _sender = self
            .inner
            .send(Carried {
                #[cfg(any(test, soma_internal_resource_probe))]
                slot,
                message,
            });
    }
}

/// A message together with the channel slot it occupies.
struct Carried<T> {
    message: T,
    #[cfg(any(test, soma_internal_resource_probe))]
    #[expect(dead_code, reason = "the slot is the point; it is never read")]
    slot: Slot,
}

impl<T> Carried<T> {
    /// Hand the message to whoever takes it out of the channel, releasing the
    /// slot and the payload the channel was answering for.
    fn take(self) -> T {
        self.message
    }
}

// ---------------------------------------------------------------------------
// The ledger, and the registry the census walks.
// ---------------------------------------------------------------------------

/// What one channel currently holds.
#[cfg(any(test, soma_internal_resource_probe))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ChannelAccounting {
    pub(crate) capacity: usize,
    pub(crate) queued: usize,
    pub(crate) reserved: usize,
    pub(crate) bytes: usize,
    pub(crate) storage: usize,
}

#[cfg(any(test, soma_internal_resource_probe))]
struct Ledger {
    capacity: usize,
    queued: AtomicUsize,
    reserved: AtomicUsize,
    bytes: AtomicUsize,
    storage: AtomicUsize,
}

#[cfg(any(test, soma_internal_resource_probe))]
impl Ledger {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            queued: AtomicUsize::new(0),
            reserved: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
            storage: AtomicUsize::new(0),
        }
    }

    fn accounting(&self) -> ChannelAccounting {
        ChannelAccounting {
            capacity: self.capacity,
            queued: self
                .queued
                .load(Ordering::SeqCst),
            reserved: self
                .reserved
                .load(Ordering::SeqCst),
            bytes: self
                .bytes
                .load(Ordering::SeqCst),
            storage: self
                .storage
                .load(Ordering::SeqCst),
        }
    }

    /// Available is what is left once the queue and the outstanding permits
    /// have taken their slots. A negative remainder would mean the ledger and
    /// the channel disagree, so it is recorded as a fault rather than clamped.
    fn report(&self, census: &mut super::census::ResourceCensus) {
        let held = self.accounting();
        let available = census.checked_difference(
            held.capacity,
            held.queued
                .saturating_add(held.reserved),
            "owner channel slots exceed the channel capacity",
        );
        census.add_message_slots(held.capacity, available, held.queued);
        census.add_payload(held.bytes, held.storage);
    }
}

/// One occupied message slot, released by its own destructor so that a message
/// the channel discards on its own -- with a dropped receiver, or a send that
/// was refused -- cannot stay counted.
#[cfg(any(test, soma_internal_resource_probe))]
struct Slot {
    ledger: Arc<Ledger>,
    bytes: usize,
    storage: usize,
}

#[cfg(any(test, soma_internal_resource_probe))]
impl Slot {
    fn occupy<T: Queued>(ledger: Arc<Ledger>, message: &T) -> Self {
        let (bytes, storage) = message.queued_payload();
        ledger
            .queued
            .fetch_add(1, Ordering::SeqCst);
        ledger
            .bytes
            .fetch_add(bytes, Ordering::SeqCst);
        ledger
            .storage
            .fetch_add(storage, Ordering::SeqCst);
        Self {
            ledger,
            bytes,
            storage,
        }
    }
}

#[cfg(any(test, soma_internal_resource_probe))]
impl Drop for Slot {
    fn drop(&mut self) {
        // Every subtraction undoes an addition this same slot made, so none of
        // them can go below zero.
        self.ledger
            .queued
            .fetch_sub(1, Ordering::SeqCst);
        self.ledger
            .bytes
            .fetch_sub(self.bytes, Ordering::SeqCst);
        self.ledger
            .storage
            .fetch_sub(self.storage, Ordering::SeqCst);
    }
}

/// An empty slot a producer is holding open.
#[cfg(any(test, soma_internal_resource_probe))]
struct Reservation {
    ledger: Arc<Ledger>,
}

#[cfg(any(test, soma_internal_resource_probe))]
impl Reservation {
    fn hold(ledger: Arc<Ledger>) -> Self {
        ledger
            .reserved
            .fetch_add(1, Ordering::SeqCst);
        Self {
            ledger,
        }
    }
}

#[cfg(any(test, soma_internal_resource_probe))]
impl Drop for Reservation {
    fn drop(&mut self) {
        self.ledger
            .reserved
            .fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(any(test, soma_internal_resource_probe))]
thread_local! {
    /// Weak on purpose: the registry is an observer, so a channel both of whose
    /// halves are gone must disappear from the census rather than be kept alive
    /// by having been looked at.
    static CHANNELS: RefCell<Vec<Weak<Ledger>>> = const { RefCell::new(Vec::new()) };
}

#[cfg(any(test, soma_internal_resource_probe))]
fn register(capacity: usize) -> Arc<Ledger> {
    let ledger = Arc::new(Ledger::new(capacity));
    CHANNELS.with(|channels| {
        let mut channels = channels.borrow_mut();
        channels.retain(|entry| entry.strong_count() != 0);
        channels.push(Arc::downgrade(&ledger));
    });
    ledger
}

#[cfg(any(test, soma_internal_resource_probe))]
fn live_ledgers() -> Vec<Arc<Ledger>> {
    CHANNELS.with(|channels| {
        let mut channels = channels.borrow_mut();
        channels.retain(|entry| entry.strong_count() != 0);
        channels
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    })
}

/// Everything the role's owner channels hold together, which is what the
/// census adds up. Tests read it here so that they can compare exact totals
/// without a census of their own.
#[cfg(test)]
pub(crate) fn totals() -> ChannelAccounting {
    live_ledgers()
        .into_iter()
        .fold(
            ChannelAccounting {
                capacity: 0,
                queued: 0,
                reserved: 0,
                bytes: 0,
                storage: 0,
            },
            |mut total, ledger| {
                let held = ledger.accounting();
                total.capacity += held.capacity;
                total.queued += held.queued;
                total.reserved += held.reserved;
                total.bytes += held.bytes;
                total.storage += held.storage;
                total
            },
        )
}

/// What an ordinary build owes the census: nothing. No test can run in that
/// configuration, so the compiler checks the claim instead of prose.
#[cfg(not(any(test, soma_internal_resource_probe)))]
const _: () = {
    assert!(size_of::<Carried<Vec<u8>>>() == size_of::<Vec<u8>>());
    assert!(size_of::<Sender<Vec<u8>>>() == size_of::<mpsc::Sender<Vec<u8>>>());
};

#[cfg(test)]
mod tests {
    //! Negative controls for owner-channel accounting.
    //!
    //! Every assertion here drives a real bounded channel and then reads the
    //! ledger back. Nothing edits a count: a slot may only be released by a
    //! message really leaving the channel, by a reservation really being let go,
    //! or by the channel itself discarding what it was holding.
    //!
    //! The registry is per-thread and cumulative, so aggregate assertions are made
    //! against a baseline taken at the start of the test rather than an absolute
    //! zero.

    use std::future::Future;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tokio::task::LocalSet;

    use super::*;
    use crate::runtime::build_current_thread;
    use crate::runtime::census::{collect_after_owners, emit_native_resource_proof};

    const CAPACITY: usize = 4;

    /// A chunk whose bytes and storage are deliberately different, so a report
    /// that confuses one for the other cannot pass.
    fn chunk(length: usize, storage: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(storage);
        bytes.resize(length, b'c');
        bytes
    }

    fn empty() -> ChannelAccounting {
        ChannelAccounting {
            capacity: CAPACITY,
            queued: 0,
            reserved: 0,
            bytes: 0,
            storage: 0,
        }
    }

    #[test]
    fn a_full_channel_reports_its_capacity_and_everything_queued_in_it() {
        let (sender, _receiver) = bounded::<Vec<u8>>(CAPACITY);
        for _ in 0..CAPACITY {
            sender
                .try_send(chunk(3, 16))
                .expect("the channel refused a message it had room for");
        }

        let held = sender.accounting();
        assert_eq!(
            held,
            ChannelAccounting {
                capacity: CAPACITY,
                queued: CAPACITY,
                reserved: 0,
                bytes: 3 * CAPACITY,
                storage: 16 * CAPACITY,
            },
            "a full channel must report its own capacity, not its length"
        );
    }

    #[test]
    fn a_refused_send_returns_the_message_and_the_slot_it_could_not_take() {
        let (sender, _receiver) = bounded::<Vec<u8>>(CAPACITY);
        for _ in 0..CAPACITY {
            sender
                .try_send(chunk(3, 16))
                .expect("the channel refused a message it had room for");
        }
        let full = sender.accounting();

        let Err(TrySendError::Full(refused)) = sender.try_send(chunk(9, 64)) else {
            panic!("a full channel accepted one more message");
        };

        assert_eq!(refused.len(), 9, "the refused message was not given back");
        assert_eq!(sender.accounting(), full, "a refused send must leave the channel exactly as it found it");
    }

    #[test]
    fn a_held_reservation_keeps_its_slot_spoken_for_until_it_is_let_go() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let start = collect_after_owners();
            emit_native_resource_proof(
                "a_held_reservation_keeps_its_slot_spoken_for_until_it_is_let_go",
                "baseline",
                start,
            );
            let (sender, _receiver) = bounded::<Vec<u8>>(CAPACITY);
            let permit = sender
                .clone()
                .reserve_owned()
                .await
                .expect("an open channel refused a reservation");

            let reserved = sender.accounting();
            assert_eq!(reserved.reserved, 1);
            assert_eq!(reserved.queued, 0, "an empty slot is not a queued message");
            assert_eq!(reserved.bytes, 0);
            let retained = collect_after_owners();
            emit_native_resource_proof(
                "a_held_reservation_keeps_its_slot_spoken_for_until_it_is_let_go",
                "retained",
                retained,
            );

            drop(permit);
            let released = collect_after_owners();
            emit_native_resource_proof(
                "a_held_reservation_keeps_its_slot_spoken_for_until_it_is_let_go",
                "released",
                released,
            );
            assert_eq!(sender.accounting(), empty());
        }));
    }

    #[test]
    fn a_used_reservation_becomes_the_queued_message_rather_than_a_second_slot() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (sender, mut receiver) = bounded::<Vec<u8>>(CAPACITY);
            sender
                .clone()
                .reserve_owned()
                .await
                .expect("an open channel refused a reservation")
                .send(chunk(5, 32));

            assert_eq!(
                sender.accounting(),
                ChannelAccounting {
                    capacity: CAPACITY,
                    queued: 1,
                    reserved: 0,
                    bytes: 5,
                    storage: 32,
                }
            );

            let received = receiver
                .recv()
                .await
                .expect("the sent message vanished");
            assert_eq!(received.len(), 5);
            assert_eq!(
                sender.accounting(),
                empty(),
                "a dequeued message belongs to its new owner, not to the channel"
            );
        }));
    }

    /// A task that dies holding a permit must not leave the slot behind it. The
    /// panic is the point: only the permit's own destructor can return the slot.
    #[test]
    fn a_reservation_a_cancelled_task_was_holding_comes_back() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (sender, _receiver) = bounded::<Vec<u8>>(CAPACITY);
            let reserving = sender.clone();
            let task = tokio::task::spawn_local(async move {
                let _permit = reserving
                    .reserve_owned()
                    .await
                    .expect("an open channel refused a reservation");
                panic!("channel reservation cancel control");
            });

            assert!(
                task.await
                    .is_err(),
                "the reserving task was expected to die holding its permit"
            );
            assert_eq!(sender.accounting(), empty());
        }));
    }

    /// The receiving half is the only thing that can discard queued messages once
    /// the owner has let go of the sender, and it has to answer for them.
    #[test]
    fn a_dropped_receiver_returns_everything_it_discards() {
        let baseline = totals();
        let (sender, receiver) = bounded::<Vec<u8>>(CAPACITY);
        sender
            .try_send(chunk(7, 128))
            .expect("the channel refused a message");
        sender
            .try_send(chunk(7, 128))
            .expect("the channel refused a message");

        let queued = totals();
        assert_eq!(queued.queued - baseline.queued, 2);
        assert_eq!(queued.bytes - baseline.bytes, 14);
        assert_eq!(queued.storage - baseline.storage, 256);

        drop(receiver);
        assert_eq!(
            sender.accounting(),
            empty(),
            "messages a closed channel threw away were still being reported"
        );
        assert_eq!(totals().bytes, baseline.bytes);
    }

    /// A channel whose owner is gone is still a channel: the task holding the
    /// receiving half is holding real messages, and the census has to keep seeing
    /// them.
    #[test]
    fn a_channel_survives_its_owner_and_leaves_the_census_when_both_halves_do() {
        let baseline = totals();
        let (sender, receiver) = bounded::<Vec<u8>>(CAPACITY);
        sender
            .try_send(chunk(11, 64))
            .expect("the channel refused a message");
        drop(sender);

        let orphaned = totals();
        assert_eq!(orphaned.capacity - baseline.capacity, CAPACITY);
        assert_eq!(orphaned.queued - baseline.queued, 1);
        assert_eq!(orphaned.bytes - baseline.bytes, 11);

        drop(receiver);
        assert_eq!(totals(), baseline, "a channel nobody holds must leave the census entirely");
    }

    /// A TTY chunk's bytes are the owner's to report, through the write progress
    /// it registered them with. Counting them here as well would report one buffer
    /// twice, so the channel may only add the allocation.
    #[test]
    fn a_chunk_whose_bytes_an_owner_already_reports_only_adds_its_storage() {
        use crate::runtime::flow::TransportProgress;
        use crate::terminal::tty_driver::TtyOutputChunk;

        let progress = TransportProgress::default();
        let bytes = chunk(24, 96);
        let sequence = progress
            .submit(bytes.len())
            .expect("failed to submit the chunk");

        let (sender, _receiver) = bounded::<TtyOutputChunk>(CAPACITY);
        sender
            .try_send(TtyOutputChunk {
                sequence,
                bytes,
            })
            .expect("the channel refused a chunk");

        let held = sender.accounting();
        assert_eq!(progress.outstanding(), 24);
        assert_eq!(held.bytes, 0, "the owner already reports these bytes");
        assert_eq!(held.storage, 96);
    }

    /// A waiting send still owns its payload. Dropping the message to keep the
    /// ledger at capacity would hide overflow by making the caller disappear.
    struct Waiting {
        bytes: Vec<u8>,
        live: Arc<AtomicBool>,
    }

    impl Drop for Waiting {
        fn drop(&mut self) {
            self.live
                .store(false, Ordering::SeqCst);
        }
    }

    impl Queued for Waiting {
        fn queued_payload(&self) -> (usize, usize) {
            (
                self.bytes
                    .len(),
                self.bytes
                    .capacity(),
            )
        }
    }

    fn waiting(length: usize, storage: usize) -> (Waiting, Arc<AtomicBool>) {
        let live = Arc::new(AtomicBool::new(true));
        (
            Waiting {
                bytes: chunk(length, storage),
                live: Arc::clone(&live),
            },
            live,
        )
    }

    fn fill_waiting(sender: &Sender<Waiting>) {
        for _ in 0..CAPACITY {
            sender
                .try_send(waiting(3, 16).0)
                .expect("the channel refused a message it had room for");
        }
    }

    /// Poll a send once so it parks on a full channel, without dropping it.
    async fn park_send(send: impl Future<Output = Result<(), SendError<Waiting>>>) {
        tokio::select! {
            biased;
            _ = send => {
                panic!("a full channel admitted a send that should have waited");
            }
            () = std::future::ready(()) => {}
        }
    }

    /// A blocked send is still the caller's message: it must not occupy a queued
    /// or reserved slot before Tokio admits it, and cancelling the wait must
    /// restore the channel exactly as it was, dropping only that waiting payload.
    #[test]
    fn a_pending_send_does_not_consume_a_slot_before_the_channel_admits_it() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (sender, _receiver) = bounded(CAPACITY);
            fill_waiting(&sender);
            let full = sender.accounting();

            let (message, live) = waiting(9, 64);
            let sending = sender.clone();
            {
                let mut pending = std::pin::pin!(sending.send(message));
                park_send(pending.as_mut()).await;

                assert!(
                    live.load(Ordering::SeqCst),
                    "a waiting send dropped its payload to hide a queue overflow"
                );
                assert_eq!(
                    sender.accounting(),
                    full,
                    "a pending send must not consume a queued or reserved slot before a permit"
                );
            }
            assert!(!live.load(Ordering::SeqCst), "cancelling the wait must drop the caller's message");
            assert_eq!(
                sender.accounting(),
                full,
                "cancelling a pending send must restore the channel exactly as it was"
            );
        }));
    }

    /// Once a slot really frees, the waiting payload is admitted rather than
    /// discarded, and it occupies that one slot instead of an extra one.
    #[test]
    fn a_pending_send_takes_the_slot_that_freed_and_keeps_its_payload() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (sender, mut receiver) = bounded(CAPACITY);
            fill_waiting(&sender);

            let (message, live) = waiting(9, 64);
            let sending = sender.clone();
            let mut pending = std::pin::pin!(sending.send(message));
            park_send(pending.as_mut()).await;
            assert!(live.load(Ordering::SeqCst));

            let released = receiver
                .try_recv()
                .expect("a full channel had nothing to release");
            assert_eq!(
                released
                    .bytes
                    .len(),
                3
            );

            pending
                .await
                .expect("the waiting send was refused after a slot freed");
            assert!(live.load(Ordering::SeqCst), "admitting the send dropped the payload instead of queuing it");
            assert_eq!(
                sender.accounting(),
                ChannelAccounting {
                    capacity: CAPACITY,
                    queued: CAPACITY,
                    reserved: 0,
                    bytes: 3 * (CAPACITY - 1) + 9,
                    storage: 16 * (CAPACITY - 1) + 64,
                }
            );
        }));
    }

    #[test]
    fn a_failed_send_returns_the_original_owned_message() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (sender, receiver) = bounded::<Vec<u8>>(CAPACITY);
            drop(receiver);

            let Err(refused) = sender
                .send(chunk(9, 64))
                .await
            else {
                panic!("a closed channel accepted a message");
            };
            assert_eq!(
                refused
                    .0
                    .len(),
                9,
                "the refused message was not given back"
            );
            assert_eq!(sender.accounting(), empty());
        }));
    }
}
