use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::sync::Arc;

use bstr::BString;
use smallvec::SmallVec;

use crate::app::core::CoreState;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{CmdCtx, QueueItemId};
use crate::command::command_queues::CommandQueues;
use crate::command::wait_channels::WaitChannels;
use crate::format::{FormatFlags, FormatTag, FormatTree, format_true};

use crate::events::hooks::hooks_valid_event_name;
use crate::events::{EventContext, EventSinkKey};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

#[derive(Default)]
pub(super) struct WaitChannel {
    locked: bool,
    woken: bool,
    waiters: VecDeque<QueueItemId>,
    lockers: VecDeque<QueueItemId>,
}

impl WaitChannel {
    /// Consumes a detached channel in flush order: ordinary waiters, then pending lockers, both FIFO.
    pub(super) fn into_waiting_items(self) -> impl Iterator<Item = QueueItemId> {
        self.waiters
            .into_iter()
            .chain(self.lockers)
    }
}

pub(super) struct WaitEventItem {
    item: QueueItemId,
    sink: EventSinkKey,
    name: BString,
    filter: Option<Arc<[u8]>>,
    verbose: bool,
}

impl WaitEventItem {
    /// Resumes the queue before releasing its sink; the waiter has already left the wait state.
    pub(super) fn wake(self, core: &CoreState) {
        CommandQueues::new(core).continue_item(self.item);
        core.events()
            .remove_sink(self.sink);
    }
}

#[derive(Default)]
pub(crate) struct WaitForState {
    event_items: Vec<WaitEventItem>,
    channels: BTreeMap<BString, WaitChannel>,
}

impl WaitForState {
    /// Takes the event flush phase out of the state borrow before sinks are released.
    pub(super) fn take_event_waiters(&mut self) -> Vec<WaitEventItem> {
        mem::take(&mut self.event_items)
    }

    /// Takes channels only after event cleanup, which may have re-entered the wait state.
    pub(super) fn take_channels(&mut self) -> BTreeMap<BString, WaitChannel> {
        mem::take(&mut self.channels)
    }

    fn event_waiter(&self, item: QueueItemId) -> Option<&WaitEventItem> {
        self.event_items
            .iter()
            .find(|waiter| waiter.item == item)
    }

    pub(super) fn take_event_waiter(&mut self, item: QueueItemId) -> Option<WaitEventItem> {
        let position = self
            .event_items
            .iter()
            .position(|waiter| waiter.item == item)?;
        Some(
            self.event_items
                .remove(position),
        )
    }

    fn event_waiters(&self, name: &[u8]) -> SmallVec<[QueueItemId; 4]> {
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

    fn waiting_items(&self, name: &[u8]) -> SmallVec<[QueueItemId; 4]> {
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

    fn wake(&mut self, name: &[u8], item: QueueItemId) {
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

    pub(super) fn signal(&mut self, name: &[u8]) -> SmallVec<[QueueItemId; 4]> {
        let waiting_items = self.with_channel(name, |channel| {
            if channel
                .waiters
                .is_empty()
                && !channel.woken
            {
                crate::log_debug!("signal wait channel {}, no waiters", crate::app::log::LogBytes::new(name));
                channel.woken = true;
                return None;
            }
            crate::log_debug!("signal wait channel {}, with waiters", crate::app::log::LogBytes::new(name));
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

    fn wait(&mut self, name: &[u8], item: QueueItemId) -> CmdFlow {
        let flow = self.with_channel(name, |channel| {
            if channel.woken {
                return CmdFlow::Normal;
            }
            channel
                .waiters
                .push_back(item);
            CmdFlow::Wait
        });
        if flow == CmdFlow::Normal {
            self.remove_woken_channel(name);
        }
        flow
    }

    fn lock(&mut self, name: &[u8], item: QueueItemId) -> CmdFlow {
        self.with_channel(name, |channel| {
            if !channel.locked {
                channel.locked = true;
                return CmdFlow::Normal;
            }
            channel
                .lockers
                .push_back(item);
            CmdFlow::Wait
        })
    }

    pub(super) fn unlock(&mut self, name: &[u8]) -> Result<Option<QueueItemId>, ChannelNotLocked> {
        let Some(channel) = self
            .channels
            .get_mut::<[u8]>(name)
        else {
            return Err(ChannelNotLocked);
        };
        if !channel.locked {
            return Err(ChannelNotLocked);
        }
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

    fn with_channel<R>(&mut self, name: &[u8], update: impl FnOnce(&mut WaitChannel) -> R) -> R {
        // A borrowed lookup avoids allocating a temporary name on every wait or signal.
        if let Some(channel) = self
            .channels
            .get_mut::<[u8]>(name)
        {
            return update(channel);
        }
        crate::log_debug!("add wait channel {}", crate::app::log::LogBytes::new(name));
        update(
            self.channels
                .entry(BString::from(name))
                .or_default(),
        )
    }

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
        crate::log_debug!("remove wait channel {}", crate::app::log::LogBytes::new(name));
        self.channels
            .remove::<[u8]>(name);
    }

    fn remove_empty_channel(&mut self, name: &[u8]) {
        let Some(channel) = self
            .channels
            .get::<[u8]>(name)
        else {
            return;
        };
        if channel.locked
            || channel.woken
            || !channel
                .waiters
                .is_empty()
            || !channel
                .lockers
                .is_empty()
        {
            return;
        }
        crate::log_debug!("remove empty wait channel {}", crate::app::log::LogBytes::new(name));
        self.channels
            .remove::<[u8]>(name);
    }
}

#[derive(Debug)]
pub(crate) struct ChannelNotLocked;

impl std::fmt::Display for ChannelNotLocked {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("channel not locked")
    }
}

impl std::error::Error for ChannelNotLocked {}

use crate::command::cmd::CmdEntryFlags;
pub static CMD_WAIT_FOR_ENTRY: CommandEntry = CommandEntry {
    name: c"wait-for",
    alias: Some(c"wait"),
    args: ArgumentParseSpec {
        template: c"EF:LSUlvw:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-ELSUlv] [-F format] [-w waiter] name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::empty(),
    exec: cmd_wait_for_exec,
};
fn cmd_wait_for_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let name = arguments
        .string(0)
        .expect("wait-for requires one name");
    if arguments.flag_count(b'E') != 0 {
        return cmd_wait_for_event(ctx, name, arguments);
    }
    if arguments.flag_count(b'l') != 0 {
        return cmd_wait_for_list(ctx, name);
    }
    if arguments.flag_count(b'w') != 0 {
        return cmd_wait_for_wake(ctx, name, arguments);
    }
    if arguments.flag_count(b'S') != 0 {
        return cmd_wait_for_signal(ctx, name);
    }
    if arguments.flag_count(b'L') != 0 {
        return cmd_wait_for_lock(ctx, name);
    }
    if arguments.flag_count(b'U') != 0 {
        return cmd_wait_for_unlock(ctx, name);
    }
    cmd_wait_for_wait(ctx, name)
}
fn cmd_wait_for_event_print(context: &EventContext<'_>, item: QueueItemId) {
    context
        .data()
        .visit_public(context.core(), |key, value| {
            CommandQueues::new(context.core())
                .item(item)
                .print_fmt(|message| {
                    message.bytes(key);
                    message.bytes(b"=");
                    message.bytes(value);
                });
        });
}

fn cmd_wait_for_event_cb(context: &EventContext<'_>, item: QueueItemId) {
    let core = context.core();
    let Some((verbose, filter)) = core.with_wait_for(|state| {
        let waiter = state.event_waiter(item)?;
        Some((
            waiter.verbose,
            waiter
                .filter
                .clone(),
        ))
    }) else {
        return;
    };
    if verbose {
        cmd_wait_for_event_print(context, item);
    }
    if let Some(filter) = filter {
        let mut format_tree = FormatTree::new_for_keys(
            core,
            crate::format::FormatContext::Jobs,
            CommandQueues::new(core)
                .item(item)
                .client_key(),
            item,
            FormatTag::None,
            FormatFlags::NO_JOBS,
        );
        context
            .data()
            .add_formats(&mut format_tree, b"");
        let expanded = format_tree.expand(&filter);
        if !format_true(&expanded) {
            return;
        }
    }
    WaitChannels::new(core).wake_event_waiter(item);
}

fn cmd_wait_for_event(ctx: &CmdCtx<'_, '_>, name: &[u8], arguments: &Args) -> CmdResult {
    let filter = arguments.get(b'F');
    if !hooks_valid_event_name(name) {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid event: ");
            message.bytes(name);
        });
        return Err(CmdError);
    }
    if arguments.flag_count(b'l') != 0 {
        return cmd_wait_for_event_list(ctx, name);
    }
    if arguments.flag_count(b'w') != 0 {
        return cmd_wait_for_event_wake(ctx, name, arguments);
    }
    if ctx
        .client_key()
        .is_none()
    {
        ctx.error_fmt(|message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    let owned_name = BString::from(name);
    let filter = filter.map(|filter| {
        let bytes: &[u8] = filter.as_ref();
        Arc::from(bytes)
    });
    let item = ctx.item_id();
    let sink = ctx
        .core()
        .events()
        .add_sink(name, move |context| cmd_wait_for_event_cb(context, item));
    let event_item = WaitEventItem {
        item,
        sink,
        name: owned_name,
        filter,
        verbose: arguments.flag_count(b'v') != 0,
    };
    ctx.core()
        .with_wait_for(|state| {
            state
                .event_items
                .push(event_item)
        });
    Ok(CmdFlow::Wait)
}
fn cmd_wait_for_event_list(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let items = ctx
        .core()
        .with_wait_for(|state| state.event_waiters(name));
    for item in items {
        let client_name = CommandQueues::new(ctx.core())
            .item(item)
            .client_name();
        ctx.print_fmt(|message| message.bytes(&client_name));
    }
    Ok(CmdFlow::Normal)
}
fn cmd_wait_for_event_wake(ctx: &CmdCtx<'_, '_>, name: &[u8], arguments: &Args) -> CmdResult {
    let client_name = arguments
        .get(b'w')
        .expect("-w has a value");
    let items = ctx
        .core()
        .with_wait_for(|state| state.event_waiters(name));
    for item in items {
        let waiting_client_name = CommandQueues::new(ctx.core())
            .item(item)
            .client_name();
        if waiting_client_name.as_slice() == client_name {
            WaitChannels::new(ctx.core()).wake_event_waiter(item);
            return Ok(CmdFlow::Normal);
        }
    }
    ctx.error_fmt(|message| {
        message.bytes(b"waiter ");
        message.bytes(client_name);
        message.bytes(b" not found");
    });
    Err(CmdError)
}
fn cmd_wait_for_list(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let items = ctx
        .core()
        .with_wait_for(|state| state.waiting_items(name));
    for item in items {
        let client_name = CommandQueues::new(ctx.core())
            .item(item)
            .client_name();
        ctx.print_fmt(|message| message.bytes(&client_name));
    }
    Ok(CmdFlow::Normal)
}

fn cmd_wait_for_wake(ctx: &CmdCtx<'_, '_>, name: &[u8], arguments: &Args) -> CmdResult {
    let core = ctx.core();
    let client_name = arguments
        .get(b'w')
        .expect("-w has a value");
    let items = core.with_wait_for(|state| state.waiting_items(name));
    for item in items {
        let waiting_client_name = CommandQueues::new(core)
            .item(item)
            .client_name();
        if waiting_client_name.as_slice() == client_name {
            core.with_wait_for(|state| state.wake(name, item));
            CommandQueues::new(core).continue_item(item);
            break;
        }
    }
    Ok(CmdFlow::Normal)
}

fn cmd_wait_for_signal(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    WaitChannels::new(ctx.core()).signal(name);
    Ok(CmdFlow::Normal)
}

fn cmd_wait_for_wait(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    if ctx
        .client_key()
        .is_none()
    {
        ctx.error_fmt(|message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    Ok(ctx
        .core()
        .with_wait_for(|state| state.wait(name, ctx.item_id())))
}

fn cmd_wait_for_lock(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    if ctx
        .client_key()
        .is_none()
    {
        ctx.error_fmt(|message| message.bytes(b"not able to lock"));
        return Err(CmdError);
    }
    Ok(ctx
        .core()
        .with_wait_for(|state| state.lock(name, ctx.item_id())))
}

fn cmd_wait_for_unlock(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    if WaitChannels::new(ctx.core())
        .unlock(name)
        .is_err()
    {
        ctx.error_fmt(|message| {
            message.bytes(b"channel ");
            message.bytes(name);
            message.bytes(b" not locked");
        });
        return Err(CmdError);
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::cmd_queue::test_support::{completed_item, completed_items};

    mod waiter_names {
        use super::*;
        use crate::app::server_client::test_support::register_test_client;
        use crate::command::cmd_queue::QueueItemBatch;

        /// Given named and clientless waiters, when listed by identity, then raw names and empty names survive.
        #[test]
        fn names_come_from_the_invoking_client() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let client = register_test_client(core, b"waiter-\xff");
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for (client, expected) in [(Some(client), b"waiter-\xff".as_slice()), (None, b"")] {
                    let item = CommandQueues::new(core)
                        .append(client, QueueItemBatch::callback(b"waiter-name", |_, _| Ok(CmdFlow::Normal)));
                    // When / Then
                    let name = CommandQueues::new(core)
                        .item(item)
                        .client_name();
                    assert_eq!(name.as_slice(), expected);
                    crate::command::cmd_queue::cmdq_next(client, &mut driver.io_context());
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod flushing {
        use super::*;
        use crate::command::cmd_queue::{QueueItemBatch, cmdq_next};

        /// Given channel waiters or lockers, when flushed, then their queues resume and channel state is gone.
        #[test]
        fn flush_resumes_channel_waiters_and_lockers() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for locked in [false, true] {
                    // Given
                    let item = CommandQueues::new(core)
                        .append(None, QueueItemBatch::callback(b"flush", |_, _| Ok(CmdFlow::Wait)));
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 0);
                    core.with_wait_for(|state| {
                        if locked {
                            assert_eq!(state.lock(b"channel-\xff", item), CmdFlow::Normal);
                            assert_eq!(state.lock(b"channel-\xff", item), CmdFlow::Wait);
                        } else {
                            assert_eq!(state.wait(b"channel-\xff", item), CmdFlow::Wait);
                        }
                    });

                    // When
                    WaitChannels::new(core).flush();

                    // Then
                    assert_eq!(CommandQueues::new(core).running(None), Some(item), "queue was not continued");
                    assert!(
                        core.with_wait_for(|state| state
                            .channels
                            .is_empty()),
                        "flush retained a channel"
                    );
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 0, "continued callback ran twice");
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
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for flush in [false, true] {
                    // Given
                    let item = CommandQueues::new(core)
                        .append(None, QueueItemBatch::callback(b"event", |_, _| Ok(CmdFlow::Wait)));
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 0);
                    let dropped = std::rc::Rc::new(std::cell::Cell::new(false));
                    let witness = SinkDrop(std::rc::Rc::clone(&dropped));
                    let sink = core
                        .events()
                        .add_sink(b"event-\xff", move |_| {
                            let _ = &witness;
                        });
                    core.with_wait_for(|state| {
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
                    let channels = WaitChannels::new(core);
                    if flush {
                        channels.flush();
                    } else {
                        channels.wake_event_waiter(item);
                    }
                    channels.wake_event_waiter(item);
                    channels.flush();

                    // Then
                    assert!(dropped.get(), "event sink outlived its waiter");
                    assert!(
                        core.with_wait_for(|state| state
                            .event_items
                            .is_empty()),
                        "event waiter remained"
                    );
                    assert_eq!(
                        CommandQueues::new(core).running(None),
                        Some(item),
                        "event queue was not continued"
                    );
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 0, "continued callback ran twice");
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

        /// Given a signal before any waiter, when a raw-byte channel is waited on twice, then only one passes.
        #[test]
        fn pending_signal_is_consumed_once_for_a_raw_byte_name() {
            // Given
            let mut state = WaitForState::default();
            let name = b"channel-\xff";
            let item = completed_item();
            state.signal(name);

            // When / Then
            assert_eq!(state.wait(name, item), CmdFlow::Normal, "pending signal was lost");
            assert_eq!(state.wait(name, item), CmdFlow::Wait, "signal must not be reused");
        }

        /// Given a held lock and two lockers, when unlocked repeatedly, then ownership transfers in FIFO order.
        #[test]
        fn unlock_transfers_ownership_without_releasing_the_lock() {
            // Given
            let mut state = WaitForState::default();
            let [first, second, owner] = completed_items();
            assert_eq!(state.lock(b"lock", owner), CmdFlow::Normal);
            assert_eq!(state.lock(b"lock", first), CmdFlow::Wait);
            assert_eq!(state.lock(b"lock", second), CmdFlow::Wait);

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
                    .to_string(),
                "channel not locked"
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
            sink: core
                .events()
                .add_sink(name, |_| {}),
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
        assert_eq!(state.wait(b"channel", first), CmdFlow::Wait);
        assert_eq!(state.wait(b"channel", second), CmdFlow::Wait);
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
        assert_eq!(state.wait(b"channel", first), CmdFlow::Wait);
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
        assert_eq!(state.wait(b"channel", item), CmdFlow::Normal);
        assert!(
            !state
                .channels
                .contains_key::<[u8]>(b"channel")
        );
        assert_eq!(state.wait(b"channel", item), CmdFlow::Wait);
        state.signal(b"channel");
        assert_eq!(state.lock(b"channel", item), CmdFlow::Normal);
        state.signal(b"channel");
        assert_eq!(state.wait(b"channel", item), CmdFlow::Normal);
        assert_eq!(state.wait(b"channel", item), CmdFlow::Normal);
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
        assert_eq!(state.lock(b"channel", first), CmdFlow::Normal);
        assert_eq!(state.lock(b"channel", second), CmdFlow::Wait);
        assert_eq!(state.lock(b"channel", third), CmdFlow::Wait);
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
}
