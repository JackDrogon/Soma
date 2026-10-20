use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::sync::Arc;

use bstr::BString;
use smallvec::SmallVec;

use crate::kernel::error::{CommandError, Error, Result};
use crate::kernel::model_key::EventSinkKey;
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::queue_item::QueueItemId;
use crate::platform::log::LogBytes;

/// Named wait/lock state corresponding to `struct wait_channel` in `cmd-wait-for.c`.
/// Ordinary waiters and contending lockers are independent FIFOs; `woken` retains a pending signal
/// and `locked` stays set while lock ownership passes to the next queued locker.
#[derive(Default)]
pub struct WaitChannel {
    locked: bool,
    woken: bool,
    waiters: VecDeque<QueueItemId>,
    lockers: VecDeque<QueueItemId>,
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
    pub fn into_waiting_items(self) -> impl Iterator<Item = QueueItemId> {
        self.waiters
            .into_iter()
            .chain(self.lockers)
    }
}

/// Registered event wait corresponding to `struct wait_event_item` in `cmd-wait-for.c`.
/// Owns waiter name/filter metadata and the sink registration released only after the item is detached
/// from wait state and its queue is continued.
pub struct WaitEventItem {
    item: QueueItemId,
    sink: EventSinkKey,
    name: BString,
    filter: Option<Arc<[u8]>>,
    verbose: bool,
}

impl WaitEventItem {
    /// Returns the detached wait's identities; the caller continues the item before removing its sink.
    pub fn into_release(self) -> (QueueItemId, EventSinkKey) {
        (self.item, self.sink)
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
    ) -> SmallVec<[QueueItemId; 4]> {
        let mut removed = SmallVec::new();
        self.channels
            .retain(|name, channel| {
                for waiting in [&mut channel.waiters, &mut channel.lockers] {
                    waiting.retain(|item| {
                        if matches(*item) {
                            removed.push(*item);
                            return false;
                        }
                        true
                    });
                }
                if channel.is_empty() {
                    crate::log_debug!("remove empty wait channel {}", LogBytes::new(name));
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
    /// The caller creates the sink and is responsible for waiting the corresponding queue item.
    pub fn push_event_waiter(
        &mut self,
        item: QueueItemId,
        sink: EventSinkKey,
        name: BString,
        filter: Option<Arc<[u8]>>,
        verbose: bool,
    ) {
        self.event_items
            .push(WaitEventItem {
                item,
                sink,
                name,
                filter,
                verbose,
            });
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
            .copied()
            .collect()
    }

    /// Removes an item previously listed in this channel's waiter/locker queues, pruning empty state.
    /// The caller resumes the detached queue item outside this borrow; it must still belong to the channel.
    pub fn wake(&mut self, name: &[u8], item: QueueItemId) {
        let channel = self
            .channels
            .get_mut::<[u8]>(name)
            .expect("listed wait channel exists");
        if let Some(position) = channel
            .waiters
            .iter()
            .position(|waiting| *waiting == item)
        {
            channel
                .waiters
                .remove(position);
        } else {
            let position = channel
                .lockers
                .iter()
                .position(|waiting| *waiting == item)
                .expect("listed locker exists");
            channel
                .lockers
                .remove(position);
        }
        self.remove_empty_channel(name);
    }

    /// Ports channel mutation for `cmd_wait_for_signal()` in `cmd-wait-for.c`.
    /// Records a signal when no ordinary waiter exists, otherwise drains waiters FIFO for the caller
    /// to continue outside this borrow. Lockers are not signalled; eligible woken channels are pruned.
    pub fn signal(&mut self, name: &[u8]) -> SmallVec<[QueueItemId; 4]> {
        let waiting_items = self.with_channel(name, |channel| {
            if channel
                .waiters
                .is_empty()
                && !channel.woken
            {
                crate::log_debug!("signal wait channel {}, no waiters", LogBytes::new(name));
                channel.woken = true;
                return None;
            }
            crate::log_debug!("signal wait channel {}, with waiters", LogBytes::new(name));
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
    /// Returns `Normal` for a remembered signal, otherwise queues the item FIFO and returns `Wait`;
    /// callers arrange queue suspension, and this method performs no queue effects.
    pub fn wait(&mut self, name: &[u8], item: QueueItemId) -> QueueFlow {
        let flow = self.with_channel(name, |channel| {
            if channel.woken {
                return QueueFlow::Normal;
            }
            channel
                .waiters
                .push_back(item);
            QueueFlow::Wait
        });
        if flow == QueueFlow::Normal {
            self.remove_woken_channel(name);
        }
        flow
    }

    /// Ports channel mutation for `cmd_wait_for_lock()` in `cmd-wait-for.c`.
    /// Claims an unlocked channel immediately (`Normal`), or queues a contending item FIFO (`Wait`).
    pub fn lock(&mut self, name: &[u8], item: QueueItemId) -> QueueFlow {
        self.with_channel(name, |channel| {
            if !channel.locked {
                channel.locked = true;
                return QueueFlow::Normal;
            }
            channel
                .lockers
                .push_back(item);
            QueueFlow::Wait
        })
    }

    /// Ports channel mutation for `cmd_wait_for_unlock()` in `cmd-wait-for.c`.
    /// Transfers the still-held lock to the oldest locker, or clears it and returns `None`; missing
    /// or unlocked channels fail. The caller continues a returned item after ending the state borrow.
    pub fn unlock(&mut self, name: &[u8]) -> Result<Option<QueueItemId>> {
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
        crate::log_debug!("add wait channel {}", LogBytes::new(name));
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
        crate::log_debug!("remove wait channel {}", LogBytes::new(name));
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
        crate::log_debug!("remove empty wait channel {}", LogBytes::new(name));
        self.channels
            .remove::<[u8]>(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::command::test_support::{completed_item, completed_items};
    use crate::command::wait::WaitChannels;
    use crate::events::{Events, probe};
    use crate::kernel::error::Message;

    mod flushing {
        use super::*;
        use crate::command::queue::cmdq_next;

        /// Given channel waiters or lockers, when flushed, then their queues resume and channel state is gone.
        #[test]
        fn flush_resumes_channel_waiters_and_lockers() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let server = core.server_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for locked in [false, true] {
                    // Given
                    let item = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    server
                        .wait()
                        .with_records_mut(|state| {
                            if locked {
                                assert_eq!(state.lock(b"channel-\xff", item), QueueFlow::Normal);
                                assert_eq!(state.lock(b"channel-\xff", item), QueueFlow::Wait);
                            } else {
                                assert_eq!(state.wait(b"channel-\xff", item), QueueFlow::Wait);
                            }
                        });

                    // When
                    crate::server::wait_release::flush(server);

                    // Then
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Global),
                        Some(item),
                        "queue was not continued"
                    );
                    assert!(
                        server
                            .wait()
                            .with_records_mut(|state| state
                                .channels
                                .is_empty()),
                        "flush retained a channel"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        0,
                        "continued callback ran twice"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// A witness held by a real event sink until its registration is released.
        struct SinkDrop(std::rc::Rc<std::cell::Cell<bool>>);

        impl Drop for SinkDrop {
            fn drop(&mut self) {
                self.0
                    .set(true);
            }
        }

        /// Given a waiting event queue and a live sink, when woken or flushed, then both are released once.
        #[test]
        fn wake_and_flush_resume_event_waiters_and_release_their_sinks() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let clients = core.client_borrow();
                let server = core.server_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for flush in [false, true] {
                    // Given
                    let item = clients
                        .admission()
                        .append(None, crate::command::test_support::waiting_command(core));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    let dropped = std::rc::Rc::new(std::cell::Cell::new(false));
                    let witness = SinkDrop(std::rc::Rc::clone(&dropped));
                    let sink = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        b"event-\xff",
                        probe::sink(move |_| {
                            let _ = &witness;
                        }),
                    );
                    server
                        .wait()
                        .with_records_mut(|state| {
                            state
                                .event_items
                                .push(WaitEventItem {
                                    item,
                                    sink,
                                    name: BString::from(b"event-\xff".as_slice()),
                                    filter: None,
                                    verbose: false,
                                })
                        });

                    // When
                    if flush {
                        crate::server::wait_release::flush(server);
                    } else {
                        crate::server::wait_release::wake_event_waiter(server, item);
                    }
                    crate::server::wait_release::wake_event_waiter(server, item);
                    crate::server::wait_release::flush(server);

                    // Then
                    assert!(dropped.get(), "event sink outlived its waiter");
                    assert!(
                        server
                            .wait()
                            .with_records_mut(|state| state
                                .event_items
                                .is_empty()),
                        "event waiter remained"
                    );
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Global),
                        Some(item),
                        "event queue was not continued"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        0,
                        "continued callback ran twice"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod channels {
        use super::*;

        #[test]
        fn lost_waits_preserve_live_fifo_locks_and_pending_signals() {
            let mut state = WaitForState::default();
            let [first, lost, last] = completed_items();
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

            assert_eq!(removed.as_slice(), [lost, lost, lost, lost]);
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
                    .unwrap(),
                Some(first)
            );
            assert_eq!(
                state
                    .unlock(b"mixed")
                    .unwrap(),
                Some(last)
            );
        }

        /// Given a signal before any waiter, when a raw-byte channel is waited on twice, then only one passes.
        #[test]
        fn pending_signal_is_consumed_once_for_a_raw_byte_name() {
            // Given
            let mut state = WaitForState::default();
            let name = b"channel-\xff";
            let item = completed_item();
            state.signal(name);

            // When / Then
            assert_eq!(state.wait(name, item), QueueFlow::Normal, "pending signal was lost");
            assert_eq!(state.wait(name, item), QueueFlow::Wait, "signal must not be reused");
        }

        /// Given a held lock and two lockers, when unlocked repeatedly, then ownership transfers in FIFO order.
        #[test]
        fn lockers_take_fifo_ownership() {
            // Given
            let mut state = WaitForState::default();
            let [first, second, owner] = completed_items();
            assert_eq!(state.lock(b"lock", owner), QueueFlow::Normal);
            assert_eq!(state.lock(b"lock", first), QueueFlow::Wait);
            assert_eq!(state.lock(b"lock", second), QueueFlow::Wait);

            // When / Then
            assert_eq!(
                state
                    .unlock(b"lock")
                    .unwrap(),
                Some(first),
                "first locker must run first"
            );
            assert_eq!(
                state
                    .unlock(b"lock")
                    .unwrap(),
                Some(second),
                "second locker must run second"
            );
            assert_eq!(
                state
                    .unlock(b"lock")
                    .unwrap(),
                None,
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
            let [waiter, locker, owner] = completed_items();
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
            assert_eq!(items, [waiter, locker]);
            assert!(
                state
                    .take_channels()
                    .is_empty()
            );
        }
    }

    fn event_item(core: &CoreState, item: QueueItemId, name: &[u8]) -> WaitEventItem {
        WaitEventItem {
            item,
            sink: Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(name, probe::sink(|_| {})),
            name: BString::from(name),
            filter: None,
            verbose: false,
        }
    }

    #[test]
    fn channel_waiters_and_lockers_are_fifo_queues() {
        let [first, second, third] = completed_items();
        let mut channel = WaitChannel::default();

        channel
            .waiters
            .push_back(first);
        channel
            .waiters
            .push_back(second);
        channel
            .lockers
            .push_back(third);

        assert_eq!(
            channel
                .waiters
                .pop_front(),
            Some(first)
        );
        assert_eq!(
            channel
                .waiters
                .pop_front(),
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
                .pop_front(),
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
        let core = crate::app::core::test_support::test_core();
        let items: [QueueItemId; 31] = completed_items();
        let mut state = WaitForState {
            event_items: vec![
                event_item(&core, items[0], b"first"),
                event_item(&core, items[1], b"second"),
                event_item(&core, items[2], b"third"),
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
                .push(event_item(&core, item, b"later"));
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
        let unknown = completed_item();

        assert!(
            state
                .take_event_waiter(unknown)
                .is_none()
        );
    }

    #[test]
    fn signal_wakes_fifo_waiters_and_reuses_the_channel_buffer() {
        let mut state = WaitForState::default();
        let [first, second] = completed_items();
        assert_eq!(state.wait(b"channel", first), QueueFlow::Wait);
        assert_eq!(state.wait(b"channel", second), QueueFlow::Wait);
        let capacity = state
            .channels
            .get::<[u8]>(b"channel")
            .unwrap()
            .waiters
            .capacity();
        assert_eq!(
            state
                .signal(b"channel")
                .as_slice(),
            [first, second]
        );
        assert_eq!(
            state
                .channels
                .get::<[u8]>(b"channel")
                .unwrap()
                .waiters
                .capacity(),
            capacity
        );
        assert_eq!(state.wait(b"channel", first), QueueFlow::Wait);
    }

    #[test]
    fn signal_before_wait_is_consumed_once_unless_the_channel_is_locked() {
        let mut state = WaitForState::default();
        let item = completed_item();
        assert!(
            state
                .signal(b"channel")
                .is_empty()
        );
        assert_eq!(state.wait(b"channel", item), QueueFlow::Normal);
        assert!(
            !state
                .channels
                .contains_key::<[u8]>(b"channel")
        );
        assert_eq!(state.wait(b"channel", item), QueueFlow::Wait);
        state.signal(b"channel");
        assert_eq!(state.lock(b"channel", item), QueueFlow::Normal);
        state.signal(b"channel");
        assert_eq!(state.wait(b"channel", item), QueueFlow::Normal);
        assert_eq!(state.wait(b"channel", item), QueueFlow::Normal);
        assert_eq!(
            state
                .unlock(b"channel")
                .unwrap(),
            None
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
        let [first, second, third] = completed_items();
        assert!(
            state
                .unlock(b"channel")
                .is_err()
        );
        assert_eq!(state.lock(b"channel", first), QueueFlow::Normal);
        assert_eq!(state.lock(b"channel", second), QueueFlow::Wait);
        assert_eq!(state.lock(b"channel", third), QueueFlow::Wait);
        assert_eq!(
            state
                .unlock(b"channel")
                .unwrap(),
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
                .unwrap(),
            Some(third)
        );
        assert_eq!(
            state
                .unlock(b"channel")
                .unwrap(),
            None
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
        let [waiter, locker, owner] = completed_items();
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

    mod unlocking {
        use super::*;
        use crate::kernel::error::Message;

        /// Given no wait channel, when unlocked through the root view, then its raw name is reported.
        #[test]
        fn missing_channel_is_not_locked() {
            // Given
            let core = crate::app::core::test_support::test_core();

            // When
            let result = WaitChannels::new(core.command_borrow()).unlock(b"missing-\xff");

            // Then
            assert_eq!(
                result
                    .unwrap_err()
                    .message(),
                b"channel missing-\xff not locked",
                "unlock diagnostic changed"
            );
        }
    }
}
