use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::sync::Arc;

use bstr::BString;
use smallvec::SmallVec;
use soma_error::error::{CommandError, Error, Result};
use soma_id::model_key::EventSinkKey;
use soma_id::queue_item::QueueItemId;
use soma_log::log_bytes::LogBytes;
use soma_turn::completion::{self, Completer, Completion};

/// Named wait/lock state corresponding to `struct wait_channel` in `cmd-wait-for.c`.
/// Ordinary waiters and contending lockers are independent FIFOs; `woken` retains a pending signal
/// and `locked` stays set while lock ownership passes to the next queued locker.
#[derive(Default)]
pub struct WaitChannel {
    locked: bool,
    woken: bool,
    waiters: VecDeque<WaitItem>,
    lockers: VecDeque<WaitItem>,
}

impl WaitChannel {
    /// A held lock or pending signal survives even when no queued client remains.
    fn is_empty(&self) -> bool {
        !self.locked
            && !self.woken
            && self
                .waiters
                .is_empty()
            && self
                .lockers
                .is_empty()
    }

    /// Consumes a detached channel in flush order: ordinary waiters, then pending lockers, both FIFO.
    pub fn into_waiting_items(self) -> impl Iterator<Item = WaitItem> {
        self.waiters
            .into_iter()
            .chain(self.lockers)
    }
}

/// A channel completion sender; the item identifies its client for list and wake commands only.
#[derive(Debug)]
pub struct WaitItem {
    item: QueueItemId,
    completed: Completer<()>,
}

impl WaitItem {
    /// Creates the domain's sender together with the command's one-time receiver.
    fn new(item: QueueItemId) -> (Self, Completion<()>) {
        let (completed, receiver) = completion::completion();
        (
            Self {
                item,
                completed,
            },
            receiver,
        )
    }

    /// Makes the source ready outside its state borrow; removed commands need no further action.
    pub fn complete(self) {
        self.completed
            .complete(());
    }
}

/// Registered event wait corresponding to `struct wait_event_item` in `cmd-wait-for.c`.
/// Owns waiter name/filter metadata and the sink registration released only after the item is detached
/// from wait state and completion is sent.
pub struct WaitEventItem {
    item: QueueItemId,
    sink: EventSinkKey,
    name: BString,
    filter: Option<Arc<[u8]>>,
    verbose: bool,
    completed: Completer<()>,
}

impl WaitEventItem {
    /// Returns the completion sender and sink; the caller sends before removing the sink.
    pub fn into_release(self) -> (Completer<()>, EventSinkKey) {
        (self.completed, self.sink)
    }
}

/// Role-owned wait-for registrations: event sinks plus raw-byte named signal/lock channels.
/// Corresponds to `cmd-wait-for.c`'s event/channel collections; queue and sink effects must occur
/// outside its mutable borrow because their cleanup may re-enter wait state.
#[derive(Default)]
pub struct WaitForState {
    event_items: Vec<WaitEventItem>,
    channels: BTreeMap<BString, WaitChannel>,
}

impl WaitForState {
    /// Takes the event flush phase out of the state borrow before sinks are released.
    pub fn take_event_waiters(&mut self) -> Vec<WaitEventItem> {
        mem::take(&mut self.event_items)
    }

    /// Takes channels only after event cleanup, which may have re-entered the wait state.
    pub fn take_channels(&mut self) -> BTreeMap<BString, WaitChannel> {
        mem::take(&mut self.channels)
    }

    /// Detaches matching event owners in registration order, without queue or sink effects.
    pub fn take_matching_events(&mut self, mut matches: impl FnMut(QueueItemId) -> bool) -> Vec<WaitEventItem> {
        self.event_items
            .extract_if(.., |waiter| matches(waiter.item))
            .collect()
    }

    /// Detaches matching channel waits while preserving each surviving FIFO and lock/signal state.
    pub fn take_matching_channel_items(
        &mut self,
        mut matches: impl FnMut(QueueItemId) -> bool,
    ) -> SmallVec<[WaitItem; 4]> {
        let mut removed = SmallVec::new();
        // Visit the original FIFO once, retaining its allocation and the order of surviving waits.
        let mut detach_matching = |waiting: &mut VecDeque<WaitItem>| {
            for _ in 0..waiting.len() {
                let waiter = waiting
                    .pop_front()
                    .expect("the original FIFO has an unvisited waiter");
                if matches(waiter.item) {
                    removed.push(waiter);
                } else {
                    waiting.push_back(waiter);
                }
            }
        };
        self.channels
            .retain(|name, channel| {
                detach_matching(&mut channel.waiters);
                detach_matching(&mut channel.lockers);

                if channel.is_empty() {
                    soma_log::log_debug!("remove empty wait channel {}", LogBytes::new(name));
                    return false;
                }
                true
            });
        removed
    }

    /// Locates an event registration by queue item, returning `None` after it has been taken or woken.
    fn event_waiter(&self, item: QueueItemId) -> Option<&WaitEventItem> {
        self.event_items
            .iter()
            .find(|waiter| waiter.item == item)
    }

    /// Snapshots verbosity and a shared filter for event handling outside the wait-state borrow.
    /// Returns `None` for an item with no event registration.
    pub fn event_waiter_options(&self, item: QueueItemId) -> Option<(bool, Option<Arc<[u8]>>)> {
        let waiter = self.event_waiter(item)?;
        Some((
            waiter.verbose,
            waiter
                .filter
                .clone(),
        ))
    }

    /// Registers an existing queue item and sink with owned name/filter metadata in insertion order.
    /// The caller creates the sink and awaits the returned receiver in the command.
    pub fn push_event_waiter(
        &mut self,
        item: QueueItemId,
        sink: EventSinkKey,
        name: BString,
        filter: Option<Arc<[u8]>>,
        verbose: bool,
    ) -> Completion<()> {
        let (completed, receiver) = completion::completion();
        self.event_items
            .push(WaitEventItem {
                item,
                sink,
                name,
                filter,
                verbose,
                completed,
            });
        receiver
    }

    /// Detaches an event waiter for later queue/sink cleanup; `None` means no registration remains.
    pub fn take_event_waiter(&mut self, item: QueueItemId) -> Option<WaitEventItem> {
        let position = self
            .event_items
            .iter()
            .position(|waiter| waiter.item == item)?;
        Some(
            self.event_items
                .remove(position),
        )
    }

    /// Snapshots event items whose raw waiter name matches, preserving registration order.
    pub fn event_waiters(&self, name: &[u8]) -> SmallVec<[QueueItemId; 4]> {
        let matching_waiters = self
            .event_items
            .iter()
            .filter(|waiter| {
                waiter
                    .name
                    .as_slice()
                    == name
            });
        matching_waiters
            .map(|waiter| waiter.item)
            .collect()
    }

    /// Snapshots a channel's ordinary waiters then contending lockers, both FIFO; missing channels yield none.
    pub fn waiting_items(&self, name: &[u8]) -> SmallVec<[QueueItemId; 4]> {
        let Some(channel) = self
            .channels
            .get::<[u8]>(name)
        else {
            return SmallVec::new();
        };
        let waiting_items = channel
            .waiters
            .iter()
            .chain(&channel.lockers);
        waiting_items
            .map(|waiter| waiter.item)
            .collect()
    }

    /// Removes an item previously listed in this channel's waiter/locker queues, pruning empty state.
    /// The caller completes the detached wait outside this borrow; it must still belong to the channel.
    pub fn wake(&mut self, name: &[u8], item: QueueItemId) -> WaitItem {
        let channel = self
            .channels
            .get_mut::<[u8]>(name)
            .expect("listed wait channel exists");
        let waiter = if let Some(position) = channel
            .waiters
            .iter()
            .position(|waiting| waiting.item == item)
        {
            channel
                .waiters
                .remove(position)
                .expect("listed waiter exists")
        } else {
            let position = channel
                .lockers
                .iter()
                .position(|waiting| waiting.item == item)
                .expect("listed locker exists");
            channel
                .lockers
                .remove(position)
                .expect("listed locker exists")
        };
        self.remove_empty_channel(name);
        waiter
    }

    /// Ports channel mutation for `cmd_wait_for_signal()` in `cmd-wait-for.c`.
    /// Records a signal when no ordinary waiter exists, otherwise drains waiters FIFO for the caller
    /// to complete outside this borrow. Lockers are not signalled; eligible woken channels are pruned.
    pub fn signal(&mut self, name: &[u8]) -> SmallVec<[WaitItem; 4]> {
        let waiting_items = self.with_channel(name, |channel| {
            if channel
                .waiters
                .is_empty()
                && !channel.woken
            {
                soma_log::log_debug!("signal wait channel {}, no waiters", LogBytes::new(name));
                channel.woken = true;
                return None;
            }
            soma_log::log_debug!("signal wait channel {}, with waiters", LogBytes::new(name));
            // Keep the channel's FIFO allocation for its next set of waiters.
            Some(
                channel
                    .waiters
                    .drain(..)
                    .collect(),
            )
        });
        let Some(waiting_items) = waiting_items else {
            return SmallVec::new();
        };
        self.remove_woken_channel(name);
        waiting_items
    }

    /// Ports channel mutation for `cmd_wait_for_wait()` in `cmd-wait-for.c`.
    /// Returns `None` for a remembered signal, otherwise queues a sender FIFO and returns its receiver.
    pub fn wait(&mut self, name: &[u8], item: QueueItemId) -> Option<Completion<()>> {
        let receiver = self.with_channel(name, |channel| {
            if channel.woken {
                return None;
            }

            let (waiter, receiver) = WaitItem::new(item);
            channel
                .waiters
                .push_back(waiter);
            Some(receiver)
        });
        if receiver.is_none() {
            self.remove_woken_channel(name);
        }
        receiver
    }

    /// Ports channel mutation for `cmd_wait_for_lock()` in `cmd-wait-for.c`.
    /// Claims a free lock (`None`), or queues a sender FIFO and returns its receiver.
    pub fn lock(&mut self, name: &[u8], item: QueueItemId) -> Option<Completion<()>> {
        self.with_channel(name, |channel| {
            if !channel.locked {
                channel.locked = true;
                return None;
            }

            let (waiter, receiver) = WaitItem::new(item);
            channel
                .lockers
                .push_back(waiter);
            Some(receiver)
        })
    }

    /// Ports channel mutation for `cmd_wait_for_unlock()` in `cmd-wait-for.c`.
    /// Transfers the still-held lock to the oldest locker, or clears it and returns `None`; missing
    /// or unlocked channels fail. The caller completes a returned wait after ending the state borrow.
    pub fn unlock(&mut self, name: &[u8]) -> Result<Option<WaitItem>> {
        let Some(channel) = self
            .channels
            .get_mut::<[u8]>(name)
            .filter(|channel| channel.locked)
        else {
            let error = Error::from(CommandError::WaitChannelNotLocked {
                name: BString::from(name),
            });
            return Err(error);
        };
        if let Some(item) = channel
            .lockers
            .pop_front()
        {
            return Ok(Some(item));
        }
        channel.locked = false;
        self.remove_woken_channel(name);
        Ok(None)
    }

    /// Mutates an existing channel or creates default state with an owned name only on first use.
    fn with_channel<R>(&mut self, name: &[u8], update: impl FnOnce(&mut WaitChannel) -> R) -> R {
        // A borrowed lookup avoids allocating a temporary name on every wait or signal.
        if let Some(channel) = self
            .channels
            .get_mut::<[u8]>(name)
        {
            return update(channel);
        }
        soma_log::log_debug!("add wait channel {}", LogBytes::new(name));
        update(
            self.channels
                .entry(BString::from(name))
                .or_default(),
        )
    }

    /// Ports `cmd_wait_for_remove()`'s eligibility rule: removes only unlocked, woken channels with
    /// no ordinary waiters, leaving pending-signal or locked state intact when the rule does not match.
    fn remove_woken_channel(&mut self, name: &[u8]) {
        let Some(channel) = self
            .channels
            .get::<[u8]>(name)
        else {
            return;
        };
        if channel.locked
            || !channel
                .waiters
                .is_empty()
            || !channel.woken
        {
            return;
        }
        soma_log::log_debug!("remove wait channel {}", LogBytes::new(name));
        self.channels
            .remove::<[u8]>(name);
    }

    /// Ports `cmd_wait_for_remove_empty()` from `cmd-wait-for.c`.
    /// Prunes a channel only when neither lock/signal state nor either waiting FIFO remains.
    fn remove_empty_channel(&mut self, name: &[u8]) {
        let Some(channel) = self
            .channels
            .get::<[u8]>(name)
        else {
            return;
        };
        if !channel.is_empty() {
            return;
        }
        soma_log::log_debug!("remove empty wait channel {}", LogBytes::new(name));
        self.channels
            .remove::<[u8]>(name);
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use soma_error::error::Message;

    use super::*;
    use crate::test_fixtures::item_ids;

    /// Observes readiness without an executor or consuming a pending registration.
    fn poll(wait: &mut Completion<()>) -> Poll<Option<()>> {
        Pin::new(wait).poll(&mut Context::from_waker(Waker::noop()))
    }

    /// Observes FIFO context without requiring completion senders to support equality.
    fn waiting_ids(waiters: impl IntoIterator<Item = WaitItem>) -> Vec<QueueItemId> {
        waiters
            .into_iter()
            .map(|waiter| waiter.item)
            .collect()
    }

    mod channels {
        use super::*;

        #[test]
        fn lost_waits_preserve_live_fifo_locks_and_pending_signals() {
            let mut state = WaitForState::default();
            let [first, lost, last] = item_ids();
            for item in [first, lost, last] {
                state.wait(b"mixed", item);
            }
            state.lock(b"mixed", first);
            for item in [first, lost, last] {
                state.lock(b"mixed", item);
            }
            state.wait(b"empty", lost);
            state.lock(b"held", lost);
            state.lock(b"held", lost);
            state.signal(b"pending");

            let removed = state.take_matching_channel_items(|item| item == lost);

            assert_eq!(waiting_ids(removed), [lost, lost, lost, lost]);
            assert_eq!(
                state
                    .waiting_items(b"mixed")
                    .as_slice(),
                [first, last, first, last]
            );
            assert!(
                !state
                    .channels
                    .contains_key::<[u8]>(b"empty")
            );
            assert!(
                state
                    .channels
                    .get::<[u8]>(b"held")
                    .unwrap()
                    .locked
            );
            assert!(
                state
                    .channels
                    .get::<[u8]>(b"pending")
                    .unwrap()
                    .woken
            );
            assert_eq!(
                state
                    .unlock(b"mixed")
                    .unwrap()
                    .map(|waiter| waiter.item),
                Some(first)
            );
            assert_eq!(
                state
                    .unlock(b"mixed")
                    .unwrap()
                    .map(|waiter| waiter.item),
                Some(last)
            );
        }

        /// Given a signal before any waiter, when a raw-byte channel is waited on twice, then only one passes.
        #[test]
        fn pending_signal_is_consumed_once_for_a_raw_byte_name() {
            // Given
            let mut state = WaitForState::default();
            let name = b"channel-\xff";
            let [item] = item_ids();
            state.signal(name);

            // When / Then
            assert!(
                state
                    .wait(name, item)
                    .is_none(),
                "pending signal was lost"
            );
            assert!(
                state
                    .wait(name, item)
                    .is_some(),
                "signal must not be reused"
            );
        }

        /// Given a held lock and two lockers, when unlocked repeatedly, then ownership transfers in FIFO order.
        #[test]
        fn lockers_take_fifo_ownership() {
            // Given
            let mut state = WaitForState::default();
            let [first, second, owner] = item_ids();
            assert!(
                state
                    .lock(b"lock", owner)
                    .is_none()
            );
            let mut first_ready = state
                .lock(b"lock", first)
                .unwrap();
            let mut second_ready = state
                .lock(b"lock", second)
                .unwrap();

            // When / Then
            let first_waiter = state
                .unlock(b"lock")
                .unwrap()
                .unwrap();
            assert_eq!(first_waiter.item, first, "first locker must run first");
            first_waiter.complete();
            assert_eq!(poll(&mut first_ready), Poll::Ready(Some(())));
            assert_eq!(poll(&mut second_ready), Poll::Pending);

            let second_waiter = state
                .unlock(b"lock")
                .unwrap()
                .unwrap();
            assert_eq!(second_waiter.item, second, "second locker must run second");
            second_waiter.complete();
            assert_eq!(poll(&mut second_ready), Poll::Ready(Some(())));
            assert!(
                state
                    .unlock(b"lock")
                    .unwrap()
                    .is_none(),
                "last unlock releases ownership"
            );
            assert_eq!(
                state
                    .unlock(b"lock")
                    .unwrap_err()
                    .message(),
                b"channel lock not locked"
            );
        }
    }

    mod channel_flush {
        use super::*;

        /// Given waiters and lockers, when channels are taken for flush, then both queues survive outside the state.
        #[test]
        fn taking_channels_keeps_waiters_before_lockers() {
            // Given
            let mut state = WaitForState::default();
            let [waiter, locker, owner] = item_ids();
            state.wait(b"channel-\xff", waiter);
            state.lock(b"channel-\xff", owner);
            state.lock(b"channel-\xff", locker);

            // When
            let channels = state.take_channels();
            let channel = channels
                .into_values()
                .next()
                .unwrap();
            let items: Vec<_> = channel
                .waiters
                .into_iter()
                .chain(channel.lockers)
                .collect();

            // Then
            assert_eq!(waiting_ids(items), [waiter, locker]);
            assert!(
                state
                    .take_channels()
                    .is_empty()
            );
        }
    }

    fn event_item(item: QueueItemId, name: &[u8]) -> WaitEventItem {
        let (completed, _) = completion::completion();
        WaitEventItem {
            item,
            sink: EventSinkKey::new(1),
            name: BString::from(name),
            filter: None,
            verbose: false,
            completed,
        }
    }

    #[test]
    fn channel_waiters_and_lockers_are_fifo_queues() {
        let [first, second, third] = item_ids();
        let mut channel = WaitChannel::default();

        channel
            .waiters
            .push_back(WaitItem::new(first).0);
        channel
            .waiters
            .push_back(WaitItem::new(second).0);
        channel
            .lockers
            .push_back(WaitItem::new(third).0);

        assert_eq!(
            channel
                .waiters
                .pop_front()
                .map(|waiter| waiter.item),
            Some(first)
        );
        assert_eq!(
            channel
                .waiters
                .pop_front()
                .map(|waiter| waiter.item),
            Some(second)
        );
        assert!(
            channel
                .waiters
                .is_empty()
        );
        assert_eq!(
            channel
                .lockers
                .pop_front()
                .map(|waiter| waiter.item),
            Some(third)
        );
        assert!(
            channel
                .lockers
                .is_empty()
        );
    }

    #[test]
    fn event_callback_identity_survives_growth_and_removal_during_a_walk() {
        let items: [QueueItemId; 31] = item_ids();
        let mut state = WaitForState {
            event_items: vec![
                event_item(items[0], b"first"),
                event_item(items[1], b"second"),
                event_item(items[2], b"third"),
            ],
            ..Default::default()
        };
        let callback_order: Vec<QueueItemId> = state
            .event_items
            .iter_mut()
            .map(|event_item| event_item.item)
            .collect();

        for &item in &items[3..] {
            state
                .event_items
                .push(event_item(item, b"later"));
        }

        let mut visited = Vec::new();
        for &item in &callback_order {
            visited.push(item);
            if state
                .event_waiter(item)
                .unwrap()
                .name
                .as_slice()
                == b"second"
            {
                let removed = state
                    .take_event_waiter(item)
                    .expect("the callback item is still registered");
                assert_eq!(removed.item, callback_order[1]);
            }
        }

        assert_eq!(visited, callback_order);
        let first_remaining = state
            .event_items
            .iter()
            .take(2);
        let remaining: Vec<QueueItemId> = first_remaining
            .map(|event_item| event_item.item)
            .collect();
        assert_eq!(remaining, [callback_order[0], callback_order[2]]);
    }

    #[test]
    fn removing_an_unknown_event_from_an_empty_collection_is_a_noop() {
        let mut state = WaitForState::default();
        let [unknown] = item_ids();

        assert!(
            state
                .take_event_waiter(unknown)
                .is_none()
        );
    }

    #[test]
    fn signal_wakes_fifo_waiters_and_reuses_the_channel_buffer() {
        let mut state = WaitForState::default();
        let [first, second] = item_ids();
        let mut first_ready = state
            .wait(b"channel", first)
            .unwrap();
        let mut second_ready = state
            .wait(b"channel", second)
            .unwrap();
        let capacity = state
            .channels
            .get::<[u8]>(b"channel")
            .unwrap()
            .waiters
            .capacity();
        let signalled = state.signal(b"channel");
        let mut completed = Vec::new();
        for waiter in signalled {
            completed.push(waiter.item);
            waiter.complete();
        }

        assert_eq!(completed, [first, second]);
        assert_eq!(poll(&mut first_ready), Poll::Ready(Some(())));
        assert_eq!(poll(&mut second_ready), Poll::Ready(Some(())));
        assert_eq!(
            state
                .channels
                .get::<[u8]>(b"channel")
                .unwrap()
                .waiters
                .capacity(),
            capacity
        );
        assert!(
            state
                .wait(b"channel", first)
                .is_some()
        );
    }

    #[test]
    fn signal_before_wait_is_consumed_once_unless_the_channel_is_locked() {
        let mut state = WaitForState::default();
        let [item] = item_ids();
        assert!(
            state
                .signal(b"channel")
                .is_empty()
        );
        assert!(
            state
                .wait(b"channel", item)
                .is_none()
        );
        assert!(
            !state
                .channels
                .contains_key::<[u8]>(b"channel")
        );
        assert!(
            state
                .wait(b"channel", item)
                .is_some()
        );
        state.signal(b"channel");
        assert!(
            state
                .lock(b"channel", item)
                .is_none()
        );
        state.signal(b"channel");
        assert!(
            state
                .wait(b"channel", item)
                .is_none()
        );
        assert!(
            state
                .wait(b"channel", item)
                .is_none()
        );
        assert!(
            state
                .unlock(b"channel")
                .unwrap()
                .is_none()
        );
        assert!(
            !state
                .channels
                .contains_key::<[u8]>(b"channel")
        );
    }

    #[test]
    fn unlock_hands_the_lock_to_fifo_lockers_and_reports_an_unlocked_channel() {
        let mut state = WaitForState::default();
        let [first, second, third] = item_ids();
        assert!(
            state
                .unlock(b"channel")
                .is_err()
        );
        assert!(
            state
                .lock(b"channel", first)
                .is_none()
        );
        assert!(
            state
                .lock(b"channel", second)
                .is_some()
        );
        assert!(
            state
                .lock(b"channel", third)
                .is_some()
        );
        assert_eq!(
            state
                .unlock(b"channel")
                .unwrap()
                .map(|waiter| waiter.item),
            Some(second)
        );
        assert!(
            state
                .channels
                .get::<[u8]>(b"channel")
                .unwrap()
                .locked
        );
        assert_eq!(
            state
                .unlock(b"channel")
                .unwrap()
                .map(|waiter| waiter.item),
            Some(third)
        );
        assert!(
            state
                .unlock(b"channel")
                .unwrap()
                .is_none()
        );
        assert!(
            state
                .unlock(b"channel")
                .is_err()
        );
    }

    #[test]
    fn waiter_snapshot_keeps_waiters_before_lockers_and_wake_removes_only_one() {
        let mut state = WaitForState::default();
        let [waiter, locker, owner] = item_ids();
        state.lock(b"channel", owner);
        state.lock(b"channel", locker);
        state.wait(b"channel", waiter);
        assert_eq!(
            state
                .waiting_items(b"channel")
                .as_slice(),
            [waiter, locker]
        );
        state.wake(b"channel", waiter);
        assert_eq!(
            state
                .waiting_items(b"channel")
                .as_slice(),
            [locker]
        );
    }
}
