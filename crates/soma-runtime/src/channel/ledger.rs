#[cfg(soma_internal_resource_probe)]
use std::cell::RefCell;
#[cfg(soma_internal_resource_probe)]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(soma_internal_resource_probe)]
use std::sync::{Arc, Weak};

#[cfg(soma_internal_resource_probe)]
use crate::census::resource_census::OwnerFamily;
#[cfg(soma_internal_resource_probe)]
use crate::census::resource_census::ResourceCensus;

/// Shared ledger ownership held by channel halves, queued messages, and reservations.
#[cfg(soma_internal_resource_probe)]
pub(super) type Handle = Arc<Ledger>;

/// Zero-sized counterpart of shared ledger ownership in builds without resource accounting.
#[cfg(not(soma_internal_resource_probe))]
#[derive(Clone)]
pub(super) struct Handle;

/// What one channel currently holds.
#[cfg(soma_internal_resource_probe)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ChannelAccounting {
    pub capacity: usize,
    pub queued: usize,
    pub reserved: usize,
    pub bytes: usize,
    pub storage: usize,
}

/// Diagnostic counts for one channel, retained independently of either half's owner.
/// Queued messages and held reservations account for distinct uses of its fixed capacity.
#[cfg(soma_internal_resource_probe)]
pub(super) struct Ledger {
    capacity: usize,
    queued: AtomicUsize,
    reserved: AtomicUsize,
    bytes: AtomicUsize,
    storage: AtomicUsize,
}

#[cfg(soma_internal_resource_probe)]
impl Ledger {
    /// Initialize an empty ledger for the channel's fixed slot capacity.
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            queued: AtomicUsize::new(0),
            reserved: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
            storage: AtomicUsize::new(0),
        }
    }

    /// Read the individual counters for a census without changing channel ownership.
    /// These loads are not a transactional snapshot of concurrent channel operations.
    pub(super) fn accounting(&self) -> ChannelAccounting {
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

    /// Counts one outstanding permit that has taken a slot without a message.
    pub(super) fn hold_reservation(&self) {
        self.reserved
            .fetch_add(1, Ordering::SeqCst);
    }

    /// Returns one permit's slot, whether it was consumed by a send or dropped.
    pub(super) fn release_reservation(&self) {
        self.reserved
            .fetch_sub(1, Ordering::SeqCst);
    }

    /// Counts one queued message with the payload its type reports as not counted elsewhere.
    pub(super) fn occupy(&self, bytes: usize, storage: usize) {
        self.queued
            .fetch_add(1, Ordering::SeqCst);
        self.bytes
            .fetch_add(bytes, Ordering::SeqCst);
        self.storage
            .fetch_add(storage, Ordering::SeqCst);
    }

    /// Undoes exactly one `occupy` with the same payload; it cannot go below zero.
    pub(super) fn vacate(&self, bytes: usize, storage: usize) {
        self.queued
            .fetch_sub(1, Ordering::SeqCst);
        self.bytes
            .fetch_sub(bytes, Ordering::SeqCst);
        self.storage
            .fetch_sub(storage, Ordering::SeqCst);
    }

    /// Available is what is left once the queue and the outstanding permits
    /// have taken their slots. A negative remainder would mean the ledger and
    /// the channel disagree, so it is recorded as a fault rather than clamped.
    fn report(&self, census: &mut ResourceCensus) {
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

#[cfg(soma_internal_resource_probe)]
thread_local! {
    /// Weak on purpose: the registry is an observer, so a channel both of whose
    /// halves are gone must disappear from the census rather than be kept alive
    /// by having been looked at.
    static CHANNELS: RefCell<Vec<Weak<Ledger>>> = const { RefCell::new(Vec::new()) };
}

/// Create a channel ledger and weakly register it on the current role thread.
/// Expired registry entries are pruned without retaining their channels.
#[cfg(soma_internal_resource_probe)]
pub(super) fn register(capacity: usize) -> Handle {
    let ledger = Arc::new(Ledger::new(capacity));
    CHANNELS.with(|channels| {
        let mut channels = channels.borrow_mut();
        channels.retain(|entry| entry.strong_count() != 0);
        channels.push(Arc::downgrade(&ledger));
    });
    ledger
}

/// Supplies the ordinary build's empty ledger handle without registering diagnostic state.
#[cfg(not(soma_internal_resource_probe))]
pub(super) fn register(_capacity: usize) -> Handle {
    Handle
}

/// Prune dead entries and temporarily retain the current thread's live ledgers for observation.
#[cfg(soma_internal_resource_probe)]
pub(super) fn live_ledgers() -> Vec<Arc<Ledger>> {
    CHANNELS.with(|channels| {
        let mut channels = channels.borrow_mut();
        channels.retain(|entry| entry.strong_count() != 0);
        channels
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    })
}

/// Report every owner channel this role thread still has.
///
/// # Examples
///
/// ```
/// use soma_runtime::census::resource_census::{OwnerFamily, ResourceCensus};
/// use soma_runtime::channel::ledger::census;
/// use soma_runtime::channel::sender::bounded;
///
/// let (sender, mut receiver) = bounded::<Vec<u8>>(3);
/// let mut message = Vec::with_capacity(16);
/// message.extend_from_slice(b"raw");
/// let storage = message.capacity();
/// sender
///     .try_send(message)
///     .unwrap();
/// let _permit = sender
///     .try_reserve()
///     .unwrap();
/// let mut report = ResourceCensus::new(&[OwnerFamily::OWNER_CHANNELS]);
/// census(&mut report);
/// let snapshot = report.finish();
/// assert_eq!(snapshot.msg_capacity, 3);
/// assert_eq!(snapshot.msg_available, 1);
/// assert_eq!(snapshot.msg_queued, 1);
/// assert_eq!(snapshot.msg_reserved, 1);
/// assert_eq!(snapshot.payload_bytes, 3);
/// assert_eq!(snapshot.payload_storage, storage);
/// assert_eq!(snapshot.reported, 1);
/// assert_eq!(snapshot.faults, 0);
/// assert_eq!(
///     receiver
///         .try_recv()
///         .unwrap(),
///     b"raw"
/// );
/// ```
#[cfg(soma_internal_resource_probe)]
pub fn census(census: &mut ResourceCensus) {
    for ledger in live_ledgers() {
        ledger.report(census);
    }
    census.cover(OwnerFamily::OWNER_CHANNELS);
}
