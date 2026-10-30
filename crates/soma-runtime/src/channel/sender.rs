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
//! ([`Queued`](crate::channel::Queued)), because only it knows whether its bytes are already witnessed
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
use tokio::sync::mpsc::error::{SendError, TrySendError};

use super::ledger;
use super::ledger::Handle;
use super::reservation::Reservation;
use super::slot::{Carried, Slot};
use super::{OwnedPermit, Queued, Receiver};

/// Create an owner-to-task channel bounded by message slots, not by payload bytes.
///
/// Capacity must be nonzero. Both halves retain the diagnostic ledger when enabled;
/// queued payload and held permits release their own accounting as they leave or drop.
///
/// # Examples
///
/// ```
/// use soma_runtime::channel::bounded;
/// use tokio::sync::mpsc::error::TrySendError;
///
/// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
/// sender
///     .try_send(vec![1, 2, 3])
///     .unwrap();
/// assert!(matches!(sender.try_send(vec![4]), Err(TrySendError::Full(_))));
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap(),
///     vec![1, 2, 3]
/// );
/// ```
pub fn bounded<T: Queued>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    assert!(capacity > 0, "an owner channel must have a message slot");
    let (sender, receiver) = mpsc::channel(capacity);
    let ledger = ledger::register(capacity);
    (
        Sender {
            inner: sender,
            ledger: ledger.clone(),
        },
        // The receiving half keeps the ledger reachable, so a channel an
        // owner has let go of still reports what its task is holding.
        Receiver::new(receiver, ledger),
    )
}

// ---------------------------------------------------------------------------
// The two halves, and the permit between them.
// ---------------------------------------------------------------------------

/// Cloneable producer half of a bounded owner channel.
/// Clones share capacity and the optional ledger; this handle does not own the receiver's task.
///
/// # Examples
///
/// ```
/// use soma_runtime::channel::{Sender, bounded};
///
/// let (sender, mut receiver): (Sender<Vec<u8>>, _) = bounded(2);
/// let other = sender.clone();
/// sender
///     .try_send(vec![1])
///     .unwrap();
/// other
///     .try_send(vec![2])
///     .unwrap();
/// drop(sender);
/// assert!(!receiver.is_closed());
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap(),
///     vec![1]
/// );
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap(),
///     vec![2]
/// );
/// ```
pub struct Sender<T: Queued> {
    inner: mpsc::Sender<Carried<T>>,
    ledger: Handle,
}

/// A slot reserved ahead of the message that will fill it, borrowed from the
/// sender that claimed it.
///
/// # Examples
///
/// ```
/// use soma_runtime::channel::bounded;
/// use tokio::sync::mpsc::error::TrySendError;
///
/// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
/// let permit = sender
///     .try_reserve()
///     .unwrap();
/// assert!(matches!(sender.try_send(vec![1]), Err(TrySendError::Full(_))));
/// drop(permit);
/// sender
///     .try_send(vec![2])
///     .unwrap();
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap(),
///     vec![2]
/// );
/// ```
pub struct Permit<'a, T: Queued> {
    inner: mpsc::Permit<'a, Carried<T>>,
    reservation: Reservation,
}

impl<T: Queued> Permit<'_, T> {
    /// Move a message into this reserved slot, replacing reservation accounting with payload accounting.
    /// Consuming the permit releases the reservation; no capacity wait occurs here.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::bounded;
    /// use tokio::sync::mpsc::error::TrySendError;
    ///
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// let permit = sender
    ///     .try_reserve()
    ///     .unwrap();
    /// permit.send(vec![1, 2]);
    /// assert!(matches!(sender.try_send(vec![3]), Err(TrySendError::Full(_))));
    /// assert_eq!(
    ///     receiver
    ///         .try_recv()
    ///         .unwrap(),
    ///     vec![1, 2]
    /// );
    /// ```
    pub fn send(self, message: T) {
        // The message takes over the slot the reservation was holding; the
        // reservation itself is released when it drops at the end of the call.
        let slot = Slot::occupy(
            self.reservation
                .ledger(),
            &message,
        );
        self.inner
            .send(Carried::new(message, slot));
    }
}

impl<T: Queued> Clone for Sender<T> {
    /// Share the same queue and ledger without reserving another message slot.
    fn clone(&self) -> Self {
        Self {
            inner: self
                .inner
                .clone(),
            ledger: self
                .ledger
                .clone(),
        }
    }
}

impl<T: Queued> Sender<T> {
    /// Attempt immediate admission, returning the original owned message on full or closed.
    /// Failed admission releases the temporary slot witness and leaves no queued payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::bounded;
    /// use tokio::sync::mpsc::error::TrySendError;
    ///
    /// let (sender, receiver) = bounded::<Vec<u8>>(1);
    /// sender.try_send(vec![1]).unwrap();
    /// assert!(matches!(
    ///     sender.try_send(vec![2]),
    ///     Err(TrySendError::Full(message)) if message == vec![2]
    /// ));
    /// drop(receiver);
    /// assert!(matches!(
    ///     sender.try_send(vec![3]),
    ///     Err(TrySendError::Closed(message)) if message == vec![3]
    /// ));
    /// ```
    pub fn try_send(&self, message: T) -> std::result::Result<(), TrySendError<T>> {
        self.inner
            .try_send(self.carry(message))
            .map_err(|error| match error {
                TrySendError::Full(carried) => TrySendError::Full(carried.take()),
                TrySendError::Closed(carried) => TrySendError::Closed(carried.take()),
            })
    }

    /// Wait for a slot before transferring the message into the queue.
    /// A closed receiver returns the original message; cancelling this future drops its
    /// still-owned message, so callers needing to retain it must reserve before moving it.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::bounded;
    ///
    /// # let runtime = soma_runtime::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// sender
    ///     .send(vec![1, 2])
    ///     .await
    ///     .unwrap();
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     Some(vec![1, 2])
    /// );
    /// drop(receiver);
    /// let refused = sender
    ///     .send(vec![3])
    ///     .await
    ///     .unwrap_err();
    /// assert_eq!(refused.0, vec![3]);
    /// # });
    /// ```
    pub async fn send(&self, message: T) -> std::result::Result<(), SendError<T>> {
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
    /// Full or closed channels return the corresponding error without claiming a slot.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::bounded;
    /// use tokio::sync::mpsc::error::TrySendError;
    ///
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// let permit = sender
    ///     .try_reserve()
    ///     .unwrap();
    /// assert!(matches!(sender.try_reserve(), Err(TrySendError::Full(()))));
    /// permit.send(vec![1]);
    /// assert_eq!(
    ///     receiver
    ///         .try_recv()
    ///         .unwrap(),
    ///     vec![1]
    /// );
    /// drop(receiver);
    /// assert!(matches!(sender.try_reserve(), Err(TrySendError::Closed(()))));
    /// ```
    pub fn try_reserve(&self) -> std::result::Result<Permit<'_, T>, TrySendError<()>> {
        let inner = self
            .inner
            .try_reserve()?;
        Ok(Permit {
            inner,
            reservation: Reservation::hold(&self.ledger),
        })
    }

    /// Hold a slot open before there is a message to put in it. The slot stays
    /// spoken for until the permit is used or dropped, which is what makes a
    /// task parked on a reservation visible.
    /// Consumes this sender handle and returns an error if the receiver has closed.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::bounded;
    /// use tokio::sync::mpsc::error::TrySendError;
    ///
    /// # let runtime = soma_runtime::build_current_thread().unwrap();
    /// # runtime.block_on(async {
    /// let (sender, mut receiver) = bounded::<Vec<u8>>(1);
    /// let permit = sender
    ///     .clone()
    ///     .reserve_owned()
    ///     .await
    ///     .unwrap();
    /// assert!(matches!(sender.try_send(vec![1]), Err(TrySendError::Full(_))));
    /// permit.send(vec![2]);
    /// assert_eq!(
    ///     receiver
    ///         .recv()
    ///         .await,
    ///     Some(vec![2])
    /// );
    /// drop(receiver);
    /// assert!(
    ///     sender
    ///         .reserve_owned()
    ///         .await
    ///         .is_err()
    /// );
    /// # });
    /// ```
    pub async fn reserve_owned(self) -> std::result::Result<OwnedPermit<T>, SendError<()>> {
        let Self {
            inner,
            ledger,
        } = self;
        let inner = inner
            .reserve_owned()
            .await?;
        Ok(OwnedPermit::new(inner, Reservation::hold(&ledger)))
    }

    /// Attach queue accounting to a moved message so refusal or receiver drop releases it.
    fn carry(&self, message: T) -> Carried<T> {
        let slot = Slot::occupy(&self.ledger, &message);
        Carried::new(message, slot)
    }
}

#[cfg(all(soma_internal_resource_probe, any(test, feature = "test-support")))]
pub(crate) mod fixture {
    use super::{Queued, Sender};

    /// One sender's queued bytes and storage, read from its ledger for other crates' tests.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::channel::bounded;
    /// use soma_runtime::test_support::queued_payload;
    ///
    /// let (sender, mut receiver) = bounded(2);
    /// let mut message = Vec::with_capacity(16);
    /// message.extend_from_slice(b"raw");
    /// assert!(
    ///     sender
    ///         .try_send(message)
    ///         .is_ok()
    /// );
    /// assert_eq!(queued_payload(&sender), (3, 16));
    /// receiver
    ///     .try_recv()
    ///     .unwrap();
    /// assert_eq!(queued_payload(&sender), (0, 0));
    /// ```
    pub fn queued_payload<T: Queued>(sender: &Sender<T>) -> (usize, usize) {
        let accounting = sender
            .ledger
            .accounting();
        (accounting.bytes, accounting.storage)
    }
}

#[cfg(test)]
#[cfg(soma_internal_resource_probe)]
mod tests {
    // Negative controls for owner-channel accounting.
    //
    // Every assertion here drives a real bounded channel and then reads the
    // ledger back. Nothing edits a count: a slot may only be released by a
    // message really leaving the channel, by a reservation really being let go,
    // or by the channel itself discarding what it was holding. Only the probe
    // build counts, so the whole module needs it.
    //
    // The registry is per-thread and cumulative, so aggregate assertions are made
    // against a baseline taken at the start of the test rather than an absolute
    // zero.

    use std::future::Future;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tokio::task::LocalSet;

    use super::ledger::live_ledgers;
    use super::*;
    use crate::build_current_thread;
    use crate::census::collect_after_owners;
    use crate::channel::ledger::ChannelAccounting;

    const CAPACITY: usize = 4;

    /// The ledger's own numbers, for assertions about a real slot moving.
    fn accounting<T: Queued>(sender: &Sender<T>) -> ChannelAccounting {
        sender
            .ledger
            .accounting()
    }

    /// Everything the role's owner channels hold together, which is what the
    /// census adds up, so a test can compare exact totals without a census.
    fn totals() -> ChannelAccounting {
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

        let held = accounting(&sender);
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
        let full = accounting(&sender);

        let Err(TrySendError::Full(refused)) = sender.try_send(chunk(9, 64)) else {
            panic!("a full channel accepted one more message");
        };

        assert_eq!(refused.len(), 9, "the refused message was not given back");
        assert_eq!(accounting(&sender), full, "a refused send must leave the channel exactly as it found it");
    }

    #[test]
    fn a_held_reservation_keeps_its_slot_spoken_for_until_it_is_let_go() {
        let runtime = build_current_thread().expect("failed to build the channel test runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let start = collect_after_owners(&crate::test_support::OWNER_FAMILIES);
            assert_eq!(start.faults, 0);
            let (sender, _receiver) = bounded::<Vec<u8>>(CAPACITY);
            let permit = sender
                .clone()
                .reserve_owned()
                .await
                .expect("an open channel refused a reservation");

            let reserved = accounting(&sender);
            assert_eq!(reserved.reserved, 1);
            assert_eq!(reserved.queued, 0, "an empty slot is not a queued message");
            assert_eq!(reserved.bytes, 0);
            // The census sees the held slot as reserved, not queued, and nothing faults.
            let retained = collect_after_owners(&crate::test_support::OWNER_FAMILIES);
            assert_eq!(retained.msg_reserved, start.msg_reserved + 1);
            assert_eq!(retained.msg_queued, start.msg_queued);
            assert_eq!(retained.faults, 0);

            drop(permit);
            // Letting go returns the slot; the channel's own capacity is not a leak.
            let released = collect_after_owners(&crate::test_support::OWNER_FAMILIES);
            assert_eq!(released.msg_reserved, start.msg_reserved);
            assert_eq!(released.faults, 0);
            assert_eq!(accounting(&sender), empty());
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
                accounting(&sender),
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
                accounting(&sender),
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
            assert_eq!(accounting(&sender), empty());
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
            accounting(&sender),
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
    async fn park_send(send: impl Future<Output = std::result::Result<(), SendError<Waiting>>>) {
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
            let full = accounting(&sender);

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
                    accounting(&sender),
                    full,
                    "a pending send must not consume a queued or reserved slot before a permit"
                );
            }
            assert!(!live.load(Ordering::SeqCst), "cancelling the wait must drop the caller's message");
            assert_eq!(
                accounting(&sender),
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
                accounting(&sender),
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
            assert_eq!(accounting(&sender), empty());
        }));
    }
}
