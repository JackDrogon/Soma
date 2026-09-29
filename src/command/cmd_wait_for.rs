pub use crate::app::server_client::Client;
use std::collections::{BTreeMap, VecDeque, btree_map::Entry};
use std::mem;
use std::ptr;

use bstr::BString;

use crate::app::core::CoreState;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
use crate::command::cmd_queue::{CmdCtx, QueueItemId};
use crate::format::{FormatTree, format_true};

pub use crate::events::EventSink;
use crate::events::hooks::hooks_valid_event_name;
use crate::events::{EventContext, events_add_sink, events_remove_sink};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::platform::bytes::build_c_string_or_fatal;
#[derive(Default)]
pub struct WaitChannel {
    pub locked: bool,
    pub woken: bool,
    pub waiters: VecDeque<QueueItemId>,
    pub lockers: VecDeque<QueueItemId>,
}

struct WaitEventItem {
    item: QueueItemId,
    sink: *mut EventSink,
    name: BString,
    filter: Option<BString>,
    verbose: bool,
}

#[derive(Default)]
pub(crate) struct WaitForState {
    event_items: Vec<Box<WaitEventItem>>,
    channels: BTreeMap<BString, WaitChannel>,
}

impl WaitForState {
    fn channel(&mut self, name: &[u8]) -> &mut WaitChannel {
        let entry = self
            .channels
            .entry(BString::from(name));
        match entry {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                crate::log_debug!("add wait channel {}", crate::app::log::LogBytes::new(name));
                entry.insert(WaitChannel::default())
            }
        }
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

pub const FORMAT_NOJOBS: i32 = 0x4 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_wait_for_entry: CommandEntry = CommandEntry {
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
unsafe fn cmd_wait_for_item_client_name(core: &CoreState, item: QueueItemId) -> BString {
    let client_pointer: *mut Client = core
        .queue_item(item)
        .client();
    if client_pointer.is_null() {
        return BString::default();
    }
    BString::from((*client_pointer).name())
}
unsafe fn cmd_wait_for_client_name(core: &CoreState, event_item: &WaitEventItem) -> BString {
    cmd_wait_for_item_client_name(core, event_item.item)
}
unsafe fn cmd_wait_for_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let arguments = &*args;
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
unsafe fn cmd_wait_for_event_print(context: &EventContext<'_>, item: QueueItemId) {
    context
        .data()
        .visit_public(|key, value| {
            context
                .core()
                .queue_item(item)
                .print_fmt(|message| {
                    message.bytes(key);
                    message.bytes(b"=");
                    message.bytes(value);
                });
        });
}

fn remove_wait_event_item(
    event_items: &mut Vec<Box<WaitEventItem>>,
    event_pointer: *mut WaitEventItem,
) -> Option<Box<WaitEventItem>> {
    let index = event_items
        .iter()
        .position(|event_item| {
            let stored_pointer: *const WaitEventItem = event_item.as_ref();
            ptr::eq(stored_pointer, event_pointer)
        })?;
    Some(event_items.remove(index))
}

fn wait_event_item_at(core: &CoreState, index: usize) -> Option<*mut WaitEventItem> {
    core.with_wait_for(|state| {
        let event_item = state
            .event_items
            .get_mut(index)?;
        Some(&raw mut *event_item.as_mut())
    })
}

fn take_wait_event_items(core: &CoreState) -> Vec<Box<WaitEventItem>> {
    core.with_wait_for(|state| mem::take(&mut state.event_items))
}

unsafe fn cmd_wait_for_event_cb(context: &EventContext<'_>, event_pointer: *mut WaitEventItem) {
    let core = context.core();
    let event_item = &*event_pointer;
    if event_item.verbose {
        cmd_wait_for_event_print(context, event_item.item);
    }
    if let Some(filter) = &event_item.filter {
        let mut format_tree = FormatTree::new(
            core.handle(),
            core.queue_item(event_item.item)
                .client(),
            event_item.item,
            FORMAT_NONE,
            FORMAT_NOJOBS,
        );
        context
            .data()
            .add_formats(ptr::from_mut(&mut *format_tree), b"");
        let expanded = format_tree.expand(filter);
        let flag = format_true(&expanded);
        if !flag {
            return;
        }
    }
    let event_item = core.with_wait_for(|state| {
        remove_wait_event_item(&mut state.event_items, event_pointer)
            .expect("an active event callback must still own its wait item")
    });
    core.continue_item(event_item.item);
    cmd_wait_for_event_free(event_item);
}

unsafe fn cmd_wait_for_event_free(event_item: Box<WaitEventItem>) {
    events_remove_sink(event_item.sink);
    drop(event_item);
}

unsafe fn cmd_wait_for_event(ctx: &CmdCtx<'_, '_>, name: &[u8], arguments: &Args) -> CmdResult {
    let filter = arguments.get(b'F');
    if hooks_valid_event_name(build_c_string_or_fatal(|output| output.bytes(name)).as_ptr()) == 0 {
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
    if ptr::eq(ctx.client(), ptr::null_mut()) {
        ctx.error_fmt(|message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    ctx.core()
        .with_wait_for(|state| {
            if state
                .event_items
                .try_reserve(1)
                .is_err()
            {
                crate::fatalx!("out of memory");
            }
        });
    let mut event_item = Box::new(WaitEventItem {
        item: ctx.item_id(),
        sink: ptr::null_mut(),
        name: BString::from(name),
        filter: filter.map(BString::from),
        verbose: arguments.flag_count(b'v') != 0,
    });
    let event_pointer = &raw mut *event_item;
    event_item.sink =
        events_add_sink(build_c_string_or_fatal(|output| output.bytes(name)).as_ptr(), move |context| {
            cmd_wait_for_event_cb(context, event_pointer)
        });
    ctx.core()
        .with_wait_for(|state| {
            state
                .event_items
                .push(event_item)
        });
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_wait_for_event_list(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let mut index = 0;
    while let Some(event_pointer) = wait_event_item_at(ctx.core(), index) {
        let event_item = &*event_pointer;
        if event_item
            .name
            .as_slice()
            == name
        {
            let client_name = cmd_wait_for_client_name(ctx.core(), event_item);
            ctx.print_fmt(|message| message.bytes(&client_name));
        }
        index += 1;
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_wait_for_event_wake(ctx: &CmdCtx<'_, '_>, name: &[u8], arguments: &Args) -> CmdResult {
    let client_name = arguments
        .get(b'w')
        .expect("-w has a value");
    let mut index = 0;
    while let Some(event_pointer) = wait_event_item_at(ctx.core(), index) {
        let event_item = &*event_pointer;
        let waiting_client_name = cmd_wait_for_client_name(ctx.core(), event_item);
        if event_item
            .name
            .as_slice()
            == name
            && waiting_client_name.as_slice() == client_name
        {
            let event_item = ctx
                .core()
                .with_wait_for(|state| {
                    remove_wait_event_item(&mut state.event_items, event_pointer)
                        .expect("a listed event wait item must still be registered")
                });
            ctx.core()
                .continue_item(event_item.item);
            cmd_wait_for_event_free(event_item);
            return Ok(CmdFlow::Normal);
        }
        index += 1;
    }
    ctx.error_fmt(|message| {
        message.bytes(b"waiter ");
        message.bytes(client_name);
        message.bytes(b" not found");
    });
    Err(CmdError)
}
unsafe fn cmd_wait_for_list(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let mut index = 0;
    loop {
        let waiting_item = ctx
            .core()
            .with_wait_for(|state| {
                let channel = state
                    .channels
                    .get::<[u8]>(name)?;
                let waiting_items = channel
                    .waiters
                    .iter()
                    .chain(&channel.lockers);
                waiting_items
                    .copied()
                    .nth(index)
            });
        let Some(waiting_item) = waiting_item else {
            break;
        };
        let client_name = cmd_wait_for_item_client_name(ctx.core(), waiting_item);
        ctx.print_fmt(|message| message.bytes(&client_name));
        index += 1;
    }
    Ok(CmdFlow::Normal)
}

fn take_waiting_client(
    core: &CoreState,
    waiting_items: &mut VecDeque<QueueItemId>,
    client_name: &[u8],
) -> Option<QueueItemId> {
    for index in 0..waiting_items.len() {
        let waiting_item = waiting_items[index];
        let waiting_client_name = unsafe { cmd_wait_for_item_client_name(core, waiting_item) };
        if waiting_client_name.as_slice() == client_name {
            return waiting_items.remove(index);
        }
    }
    None
}

unsafe fn cmd_wait_for_wake(ctx: &CmdCtx<'_, '_>, name: &[u8], arguments: &Args) -> CmdResult {
    let core = ctx.core();
    let client_name = arguments
        .get(b'w')
        .expect("-w has a value");
    let waiting_item = core.with_wait_for(|state| {
        let waiting_item = {
            let channel = state
                .channels
                .get_mut::<[u8]>(name)?;
            match take_waiting_client(core, &mut channel.waiters, client_name) {
                Some(waiting_item) => Some(waiting_item),
                None => take_waiting_client(core, &mut channel.lockers, client_name),
            }
        };
        if waiting_item.is_some() {
            state.remove_empty_channel(name);
        }
        waiting_item
    });
    if let Some(waiting_item) = waiting_item {
        core.continue_item(waiting_item);
    }
    Ok(CmdFlow::Normal)
}

unsafe fn cmd_wait_for_signal(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let core = ctx.core();
    let waiting_items = core.with_wait_for(|state| {
        let waiting_items = {
            let channel = state.channel(name);
            if channel
                .waiters
                .is_empty()
                && !channel.woken
            {
                crate::log_debug!("signal wait channel {}, no waiters", crate::app::log::LogBytes::new(name));
                channel.woken = true;
                return VecDeque::new();
            }
            crate::log_debug!("signal wait channel {}, with waiters", crate::app::log::LogBytes::new(name));
            mem::take(&mut channel.waiters)
        };
        state.remove_woken_channel(name);
        waiting_items
    });
    for waiting_item in waiting_items {
        core.continue_item(waiting_item);
    }
    Ok(CmdFlow::Normal)
}

unsafe fn cmd_wait_for_wait(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let client_pointer: *mut Client = ctx.client();
    if client_pointer.is_null() {
        ctx.error_fmt(|message| message.bytes(b"not able to wait"));
        return Err(CmdError);
    }
    let already_woken = ctx
        .core()
        .with_wait_for(|state| {
            let already_woken = {
                let channel = state.channel(name);
                if channel.woken {
                    crate::log_debug!(
                        "wait channel {} already woken ({client_pointer:p})",
                        crate::app::log::LogBytes::new(name)
                    );
                    true
                } else {
                    crate::log_debug!(
                        "wait channel {} not woken ({client_pointer:p})",
                        crate::app::log::LogBytes::new(name)
                    );
                    if channel
                        .waiters
                        .try_reserve(1)
                        .is_err()
                    {
                        crate::fatalx!("out of memory");
                    }
                    channel
                        .waiters
                        .push_back(ctx.item_id());
                    false
                }
            };
            if already_woken {
                state.remove_woken_channel(name);
            }
            already_woken
        });
    if already_woken {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}

unsafe fn cmd_wait_for_lock(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    if ptr::eq(ctx.client(), ptr::null_mut()) {
        ctx.error_fmt(|message| message.bytes(b"not able to lock"));
        return Err(CmdError);
    }
    let waits = ctx
        .core()
        .with_wait_for(|state| {
            let channel = state.channel(name);
            if channel.locked {
                if channel
                    .lockers
                    .try_reserve(1)
                    .is_err()
                {
                    crate::fatalx!("out of memory");
                }
                channel
                    .lockers
                    .push_back(ctx.item_id());
                true
            } else {
                channel.locked = true;
                false
            }
        });
    if waits { Ok(CmdFlow::Wait) } else { Ok(CmdFlow::Normal) }
}

unsafe fn cmd_wait_for_unlock(ctx: &CmdCtx<'_, '_>, name: &[u8]) -> CmdResult {
    let unlocked = ctx
        .core()
        .with_wait_for(|state| {
            let waiting_item = {
                let channel = state
                    .channels
                    .get_mut::<[u8]>(name)?;
                if !channel.locked {
                    return None;
                }
                match channel
                    .lockers
                    .pop_front()
                {
                    Some(waiting_item) => Some(waiting_item),
                    None => {
                        channel.locked = false;
                        None
                    }
                }
            };
            if waiting_item.is_none() {
                state.remove_woken_channel(name);
            }
            Some(waiting_item)
        });
    let Some(waiting_item) = unlocked else {
        ctx.error_fmt(|message| {
            message.bytes(b"channel ");
            message.bytes(name);
            message.bytes(b" not locked");
        });
        return Err(CmdError);
    };
    if let Some(waiting_item) = waiting_item {
        ctx.core()
            .continue_item(waiting_item);
    }
    Ok(CmdFlow::Normal)
}

pub unsafe fn cmd_wait_for_flush(core: &CoreState) {
    let event_items = take_wait_event_items(core);
    for event_item in event_items {
        core.continue_item(event_item.item);
        cmd_wait_for_event_free(event_item);
    }
    let channels = core.with_wait_for(|state| mem::take(&mut state.channels));
    for (name, mut channel) in channels {
        while let Some(waiting_item) = channel
            .waiters
            .pop_front()
        {
            core.continue_item(waiting_item);
        }
        while let Some(waiting_item) = channel
            .lockers
            .pop_front()
        {
            core.continue_item(waiting_item);
        }
        crate::log_debug!("remove wait channel {}", crate::app::log::LogBytes::new(&name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command_item(address: usize) -> QueueItemId {
        QueueItemId::from_raw(address as u64)
    }

    fn event_item(address: usize, name: &[u8]) -> Box<WaitEventItem> {
        Box::new(WaitEventItem {
            item: command_item(address),
            sink: ptr::null_mut(),
            name: BString::from(name),
            filter: None,
            verbose: false,
        })
    }

    #[test]
    fn channel_waiters_and_lockers_are_fifo_queues() {
        let first = command_item(1);
        let second = command_item(2);
        let third = command_item(3);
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
    fn event_callback_pointer_survives_growth_and_removal_during_a_walk() {
        let mut event_items = Vec::new();
        event_items.push(event_item(1, b"first"));
        event_items.push(event_item(2, b"second"));
        event_items.push(event_item(3, b"third"));
        let callback_order: Vec<*mut WaitEventItem> = event_items
            .iter_mut()
            .map(|event_item| &raw mut *event_item.as_mut())
            .collect();

        for address in 4..32 {
            event_items.push(event_item(address, b"later"));
        }

        let mut visited = Vec::new();
        for event_pointer in callback_order {
            visited.push(unsafe { (*event_pointer).item });
            if unsafe {
                (*event_pointer)
                    .name
                    .as_slice()
            } == b"second"
            {
                let removed = remove_wait_event_item(&mut event_items, event_pointer)
                    .expect("the callback item is still registered");
                assert_eq!(removed.item, command_item(2));
            }
        }

        assert_eq!(visited, [command_item(1), command_item(2), command_item(3)]);
        let first_remaining = event_items
            .iter()
            .take(2);
        let remaining: Vec<QueueItemId> = first_remaining
            .map(|event_item| event_item.item)
            .collect();
        assert_eq!(remaining, [command_item(1), command_item(3)]);
    }

    #[test]
    fn removing_an_unknown_event_from_an_empty_collection_is_a_noop() {
        let mut event_items = Vec::new();
        let unknown = ptr::without_provenance_mut(1);

        assert!(remove_wait_event_item(&mut event_items, unknown).is_none());
    }
}
