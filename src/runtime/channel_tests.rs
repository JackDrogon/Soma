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
    assert_eq!(
        sender.accounting(),
        full,
        "a refused send must leave the channel exactly as it found it"
    );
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

        let received = receiver.recv().await.expect("the sent message vanished");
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
            task.await.is_err(),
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
    assert_eq!(
        totals(),
        baseline,
        "a channel nobody holds must leave the census entirely"
    );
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
        .try_send(TtyOutputChunk { sequence, bytes })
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
        self.live.store(false, Ordering::SeqCst);
    }
}

impl Queued for Waiting {
    fn queued_payload(&self) -> (usize, usize) {
        (self.bytes.len(), self.bytes.capacity())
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
        assert!(
            !live.load(Ordering::SeqCst),
            "cancelling the wait must drop the caller's message"
        );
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
        assert_eq!(released.bytes.len(), 3);

        pending
            .await
            .expect("the waiting send was refused after a slot freed");
        assert!(
            live.load(Ordering::SeqCst),
            "admitting the send dropped the payload instead of queuing it"
        );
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

        let Err(refused) = sender.send(chunk(9, 64)).await else {
            panic!("a closed channel accepted a message");
        };
        assert_eq!(refused.0.len(), 9, "the refused message was not given back");
        assert_eq!(sender.accounting(), empty());
    }));
}
