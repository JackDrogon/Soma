use crate::app::core::{CoreHandle, CoreState};
use crate::app::driver::IoContext;
use crate::app::file::file_error_fmt;
use crate::app::server::{server_add_message, server_proc};
pub use crate::app::server_client::{Client, KeyEvent};
use crate::app::server_client::{server_client_print, server_client_unref};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{
    FindFlags, cmd_find_clear_state, cmd_find_client, cmd_find_copy_state, cmd_find_from_client,
    cmd_find_valid_state,
};
use crate::config::cfg::{ConfigState, cfg_add_cause};
use crate::config::key_string::Key;
use crate::control::ControlGuard;
use crate::events::{Notification, NotificationData, events_fire};
use bstr::{BStr, BString};
use nix::errno::Errno;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, CString};
use std::num::NonZeroU64;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::app::log::{LogBytes, log_get_level};
use crate::platform::bytes::{
    ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes, try_build_c_string,
};
use crate::platform::libc_bindings::{free, getpwuid, getuid, time, toupper};
use crate::process::proc::proc_get_peer_uid;
use crate::terminal::utf8::utf8_sanitize;

use crate::command::arguments::Args;
use crate::command::arguments::args_print;
use crate::command::cmd::{
    CmdEntryFlags, CmdError, CmdFlow, CmdList, CmdResult, Command, cmd_get_args, cmd_get_entry, cmd_get_group,
    cmd_print,
};
use crate::command::cmd_find::find_target;
pub use crate::format::FormatTree;
use crate::mux::model::ClientKey;
use crate::ui::status::status_message_set;

macro_rules! borrowed_c_str {
    ($pointer:expr $(,)?) => {
        CStr::from_ptr($pointer)
    };
}

pub use crate::command::cmd::CommandTargetSpec;

/// Process-local identity for a queue item, retained after its pointer expires.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub(crate) struct QueueItemId(NonZeroU64);

impl QueueItemId {
    fn allocate() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);

        let raw = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let Some(id) = NonZeroU64::new(raw) else {
            crate::fatalx!("queue item ID exhausted");
        };
        Self(id)
    }

    #[cfg(test)]
    pub(crate) fn from_raw(raw: u64) -> Self {
        Self(NonZeroU64::new(raw).expect("test queue item ID must be nonzero"))
    }
}

/// One entry of a command queue: a command from a parsed list, or a callback,
/// with the clients and target state it runs with.
///
/// A pending batch owns each item until it is queued. [`CommandState`] then
/// owns it until the queue has finished with it.
pub struct QueueItem {
    id: QueueItemId,
    /// `[<name>/<address>]`, as the log shows it.
    name: BString,
    queue_owner: Option<QueueOwner>,
    /// The client whose queue holds the item, counted while it is queued.
    client: *mut Client,
    target_client: *mut Client,
    kind: QueueItemKind,
    /// The command list group; 0 for callbacks, which belong to none.
    group: u32,
    number: u32,
    time: i64,
    lifecycle: ItemLifecycle,
    /// Set while a lifecycle operation finishes the command later (see
    /// [`CoreState::defer_completion`]).
    deferred_completion: Option<DeferredCompletion>,
    state: Rc<QueueState>,
    source: FindState,
    target: FindState,
}

/// The queue-owned state available while one command handler runs.
pub(crate) struct CmdCtx<'ctx, 'root> {
    io: &'ctx mut IoContext<'root>,
    item: QueueItemId,
    list: Rc<CmdList>,
    command_index: usize,
    client: Option<ClientKey>,
    target_client: Option<ClientKey>,
    state: Rc<QueueState>,
    source: FindState,
    target: FindState,
}

impl<'ctx, 'root> CmdCtx<'ctx, 'root> {
    /// Only the dispatcher builds a context, after snapshotting the live item
    /// and releasing the command-state borrow.
    fn new(item: QueueItemId, snapshot: CommandSnapshot, io: &'ctx mut IoContext<'root>) -> Self {
        Self {
            io,
            item,
            list: snapshot.list,
            command_index: snapshot.command_index,
            client: snapshot.client,
            target_client: snapshot.target_client,
            state: snapshot.state,
            source: snapshot.source,
            target: snapshot.target,
        }
    }

    pub(crate) fn io(&mut self) -> &mut IoContext<'root> {
        self.io
    }

    pub(crate) fn core(&self) -> &'root CoreState {
        self.io
            .core()
    }

    /// The role core handle, for the many handler calls that take it.
    pub(crate) fn core_handle(&self) -> CoreHandle {
        CoreState::handle(self.core())
    }

    pub(crate) fn item_id(&self) -> QueueItemId {
        self.item
    }

    /// Reports an error for this command (tmux `cmdq_error`).
    pub(crate) fn error_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        // SAFETY: the dispatcher snapshot keeps the command list alive and the
        // queued item keeps its counted client reference through the handler.
        unsafe { cmdq_error_fmt_for(self.core(), self.client(), Some(self.command()), build) }
    }

    /// Prints raw bytes to this command's client.
    pub(crate) fn print_data(&self, bytes: &[u8]) {
        unsafe { server_client_print(self.client(), true, bytes) }
    }

    /// Builds one message and prints it to this command's client.
    pub(crate) fn print_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        match try_build_bytes(build) {
            Ok(message) => self.print_data(c_string_bytes(&message)),
            Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
        }
    }

    pub(crate) fn command(&self) -> &Command {
        &self
            .list
            .commands()[self.command_index]
    }

    pub(crate) fn client(&self) -> *mut Client {
        resolve_client(self.core(), self.client)
    }

    pub(crate) fn client_key(&self) -> Option<ClientKey> {
        self.client
    }

    pub(crate) fn target_client(&self) -> *mut Client {
        resolve_client(self.core(), self.target_client)
    }

    pub(crate) fn state(&self) -> &QueueState {
        self.state
            .as_ref()
    }

    pub(crate) fn clone_state(&self) -> Rc<QueueState> {
        Rc::clone(&self.state)
    }

    pub(crate) fn target(&self) -> &FindState {
        &self.target
    }

    pub(crate) fn source(&self) -> &FindState {
        &self.source
    }

    pub(crate) fn event(&self) -> *mut KeyEvent {
        self.state
            .event
            .get()
    }

    pub(crate) fn current(&self) -> *mut FindState {
        self.state
            .current
            .get()
    }

    pub(crate) fn flags(&self) -> QueueStateFlags {
        self.state
            .flags
    }

    pub(crate) fn defer_completion(&self) -> bool {
        // SAFETY: the dispatcher keeps this item current while the handler runs.
        unsafe {
            self.core()
                .defer_completion(self.item)
        }
    }

    pub(crate) unsafe fn insert_hook(&self, current: Option<&FindState>, build: impl FnOnce(&mut ByteWriter)) {
        self.core()
            .queue_item(self.item)
            .insert_hook(current, build);
    }
}

struct CommandSnapshot {
    list: Rc<CmdList>,
    command_index: usize,
    client: Option<ClientKey>,
    target_client: Option<ClientKey>,
    state: Rc<QueueState>,
    source: FindState,
    target: FindState,
}

/// What an item runs.
enum QueueItemKind {
    /// Command `index` of `list`; the item's share keeps the command alive.
    Command {
        list: Rc<CmdList>,
        index: usize,
    },
    Callback(Option<Box<dyn for<'a> FnOnce(QueueItemId, &mut crate::app::driver::IoContext<'a>) -> CmdResult>>),
}

/// Items created together but not yet attached to a queue.
pub(crate) struct QueueItemBatch(VecDeque<Box<QueueItem>>);

#[cfg(test)]
impl QueueItemBatch {
    fn id(&self) -> QueueItemId {
        self.0
            .front()
            .expect("queue item batch is empty")
            .id
    }

    fn set_group(&mut self, group: u32) {
        self.0
            .front_mut()
            .expect("queue item batch is empty")
            .group = group;
    }
}

/// Where an item is in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemLifecycle {
    /// Not run yet.
    Pending,
    /// Run; the queue drops it when it next reaches it.
    Fired,
    /// Run and returned [`CmdFlow::Wait`]: it holds its queue until
    /// [`CoreState::continue_item`].
    Waiting,
}

/// A command whose lifecycle operation completes it later, and the client it
/// ran for, counted until then (null when it had none).
struct DeferredCompletion {
    client: *mut Client,
}

impl Drop for DeferredCompletion {
    fn drop(&mut self) {
        if !self
            .client
            .is_null()
        {
            // SAFETY: the reference taken in `cmdq_defer_completion` keeps
            // the client alive until this releases it.
            unsafe { server_client_unref(self.client) };
        }
    }
}

impl QueueItem {
    /// A new unqueued item, named for the log after `name` and its address.
    fn allocate(name: &[u8], kind: QueueItemKind, group: u32, state: Rc<QueueState>) -> Box<QueueItem> {
        let mut item = Box::new(QueueItem {
            id: QueueItemId::allocate(),
            name: BString::default(),
            queue_owner: None,
            client: ptr::null_mut(),
            target_client: ptr::null_mut(),
            kind,
            group,
            number: 0,
            time: 0,
            lifecycle: ItemLifecycle::Pending,
            deferred_completion: None,
            state,
            source: FindState::default(),
            target: FindState::default(),
        });
        let item_pointer = &raw mut *item;
        item.name = match try_build_bytes(|text| {
            text.bytes(b"[");
            text.bytes(name);
            write!(text, "/{item_pointer:p}]");
        }) {
            Ok(name) => BString::from(name),
            Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
        };
        item
    }

    /// The command the item runs; none for a callback.
    fn command(&self) -> Option<&Command> {
        match &self.kind {
            QueueItemKind::Command {
                list,
                index,
            } => Some(&list.commands()[*index]),
            QueueItemKind::Callback(_) => None,
        }
    }

    fn command_snapshot(&self, client: Option<ClientKey>, target_client: Option<ClientKey>) -> CommandSnapshot {
        let QueueItemKind::Command {
            list,
            index,
        } = &self.kind
        else {
            crate::fatalx!("queue callback has no command snapshot")
        };
        CommandSnapshot {
            list: Rc::clone(list),
            command_index: *index,
            client,
            target_client,
            state: Rc::clone(&self.state),
            source: self.source,
            target: self.target,
        }
    }

    fn can_defer(&self) -> bool {
        matches!(self.kind, QueueItemKind::Command { .. })
            && self.lifecycle == ItemLifecycle::Pending
            && self
                .deferred_completion
                .is_none()
    }

    fn take_deferred_completion(&mut self) -> Option<DeferredCompletion> {
        if !matches!(self.kind, QueueItemKind::Command { .. }) || self.lifecycle != ItemLifecycle::Waiting {
            return None;
        }
        self.deferred_completion
            .take()
    }

    /// tmux's `CMDQ_FIRED`/`CMDQ_WAITING`/`CMDQ_COMPLETION_PENDING` bits and
    /// item type number, which the `-v` log still prints.
    fn log_snapshot(&self) -> (i32, i32, ItemLifecycle, BString) {
        let lifecycle = match self.lifecycle {
            ItemLifecycle::Pending => 0,
            ItemLifecycle::Fired => 0x1,
            ItemLifecycle::Waiting => 0x1 | 0x2,
        };
        let completion = if self
            .deferred_completion
            .is_some()
        {
            0x4
        } else {
            0
        };
        let kind = i32::from(matches!(self.kind, QueueItemKind::Callback(_)));
        (
            kind,
            lifecycle | completion,
            self.lifecycle,
            self.name
                .clone(),
        )
    }
}

impl Drop for QueueItem {
    fn drop(&mut self) {
        // Released in C's order: the deferred completion's client, then the
        // queue's; the list and state shares go with the fields.
        self.deferred_completion = None;
        if self
            .client
            .is_null()
        {
            return;
        }
        // SAFETY: a queued item holds a counted reference to its client.
        unsafe { server_client_unref(self.client) };
    }
}

/// Identifies a command queue without borrowing its storage.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum QueueOwner {
    Global,
    Client(ClientKey),
}

/// A client's command queue, or the global one: items run front to back.
#[derive(Default)]
pub struct CommandQueue {
    /// The item `cmdq_next` is running or waiting on; none otherwise.
    current: Option<QueueItemId>,
    items: VecDeque<QueueItemId>,
}

impl CommandQueue {
    fn position(&self, item: QueueItemId) -> usize {
        self.items
            .iter()
            .position(|queued| *queued == item)
            .expect("queued item missing from its queue")
    }
}

impl Drop for CommandQueue {
    fn drop(&mut self) {
        if !self
            .items
            .is_empty()
        {
            crate::fatalx!("queue not empty");
        }
    }
}

/// Command-domain state owned by one role root.
pub(crate) struct CommandState {
    queues: RefCell<BTreeMap<QueueOwner, CommandQueue>>,
    items: RefCell<BTreeMap<QueueItemId, Box<QueueItem>>>,
    next_list_group: Cell<u32>,
    next_item_number: Cell<u32>,
    source_file_depth: Cell<usize>,
}

impl CommandState {
    pub(crate) fn new() -> Self {
        Self {
            queues: RefCell::new(BTreeMap::from([(QueueOwner::Global, CommandQueue::default())])),
            items: RefCell::new(BTreeMap::new()),
            next_list_group: Cell::new(1),
            next_item_number: Cell::new(1),
            source_file_depth: Cell::new(0),
        }
    }

    fn with_item<R>(&self, id: QueueItemId, use_item: impl FnOnce(&QueueItem) -> R) -> R {
        let items = self
            .items
            .borrow();
        use_item(
            items
                .get(&id)
                .expect("queue item is no longer owned"),
        )
    }

    fn with_item_mut<R>(&self, id: QueueItemId, use_item: impl FnOnce(&mut QueueItem) -> R) -> R {
        let mut items = self
            .items
            .borrow_mut();
        use_item(
            items
                .get_mut(&id)
                .expect("queue item is no longer owned"),
        )
    }

    fn insert_item(&self, item: Box<QueueItem>) {
        let id = item.id;
        let previous = self
            .items
            .borrow_mut()
            .insert(id, item);
        assert!(previous.is_none(), "queue item ID reused");
    }

    fn remove_item(&self, id: QueueItemId) -> Box<QueueItem> {
        self.items
            .borrow_mut()
            .remove(&id)
            .expect("queue item is no longer owned")
    }

    fn with_queue<R>(&self, owner: QueueOwner, use_queue: impl FnOnce(&mut CommandQueue) -> R) -> R {
        let mut queues = self
            .queues
            .borrow_mut();
        let queue = queues
            .entry(owner)
            .or_default();
        use_queue(queue)
    }

    fn remove_group(&self, id: QueueItemId) -> Vec<Box<QueueItem>> {
        let (group, owner) = self.with_item(id, |item| {
            (
                item.group,
                item.queue_owner
                    .expect("item is not queued"),
            )
        });
        if group == 0 {
            return Vec::new();
        }
        let removed = self.with_queue(owner, |queue| {
            let items = self
                .items
                .borrow();
            queue
                .items
                .iter()
                .skip(queue.position(id) + 1)
                .filter(|id| {
                    items
                        .get(id)
                        .expect("queued item is no longer owned")
                        .group
                        == group
                })
                .copied()
                .collect::<Vec<_>>()
        });
        self.with_queue(owner, |queue| {
            queue
                .items
                .retain(|id| !removed.contains(id))
        });
        let mut items = self
            .items
            .borrow_mut();
        removed
            .into_iter()
            .map(|id| {
                items
                    .remove(&id)
                    .expect("queue item is no longer owned")
            })
            .collect()
    }

    pub(crate) fn remove_client_queue(&self, client: ClientKey) {
        let queue = self
            .queues
            .borrow_mut()
            .remove(&QueueOwner::Client(client));
        drop(queue);
    }

    pub(crate) fn take_list_group(&self) -> u32 {
        let group = Cell::get(&self.next_list_group);
        // A long-lived server can exhaust the u32 list-group serial.
        Cell::set(&self.next_list_group, group.wrapping_add(1));
        group
    }

    pub(crate) fn take_item_number(&self) -> u32 {
        let number = Cell::get(&self.next_item_number);
        // A long-lived server can exhaust the u32 queue-item serial.
        Cell::set(&self.next_item_number, number.wrapping_add(1));
        number
    }

    /// Starts one clientless source-file chain and returns its active depth.
    pub(crate) fn begin_source_file(&self, limit: usize) -> Option<usize> {
        let depth = Cell::get(&self.source_file_depth);
        if depth >= limit {
            return None;
        }
        let depth = depth + 1;
        Cell::set(&self.source_file_depth, depth);
        Some(depth)
    }

    /// Finishes the clientless source-file chain begun before asynchronous I/O.
    pub(crate) fn finish_source_file(&self) -> usize {
        let depth = Cell::get(&self.source_file_depth) - 1;
        Cell::set(&self.source_file_depth, depth);
        depth
    }
}

/// A queue item identity paired with its role root. Each method borrows the
/// command state only for that call, so callbacks never retain a registry guard.
#[derive(Clone, Copy)]
pub(crate) struct QueueItemHandle<'root> {
    core: &'root CoreState,
    id: QueueItemId,
}

impl CoreState {
    pub(crate) fn queue_item(&self, id: QueueItemId) -> QueueItemHandle<'_> {
        QueueItemHandle {
            core: self,
            id,
        }
    }

    /// Finds an item only while it is current in the global or a live client's queue.
    pub(crate) fn find_waiting(&self, id: QueueItemId) -> Option<QueueItemHandle<'_>> {
        let item = self.queue_item(id);
        item.is_current()
            .then_some(item)
    }

    /// Reports an error without attributing it to a queue item or source command.
    pub(crate) fn report_queue_error(&self, build: impl FnOnce(&mut ByteWriter)) {
        // SAFETY: a missing item also means there is no client or command pointer to dereference.
        unsafe { cmdq_error_fmt_for(self, ptr::null_mut(), None, build) }
    }
}

impl QueueItemHandle<'_> {
    fn with_item<R>(self, use_item: impl FnOnce(&QueueItem) -> R) -> R {
        self.core
            .command_state()
            .with_item(self.id, use_item)
    }

    pub(crate) fn client(self) -> *mut Client {
        self.with_item(|item| item.client)
    }

    pub(crate) fn target_context(self) -> (*mut Client, FindState) {
        self.with_item(|item| (item.target_client, item.target))
    }

    pub(crate) fn state(self) -> Rc<QueueState> {
        self.with_item(|item| Rc::clone(&item.state))
    }

    pub(crate) fn event(self) -> *mut KeyEvent {
        self.state()
            .event
            .get()
    }

    pub(crate) fn flags(self) -> QueueStateFlags {
        self.state()
            .flags
    }

    pub(crate) fn target(self) -> FindState {
        self.with_item(|item| item.target)
    }

    pub(crate) fn source(self) -> FindState {
        self.with_item(|item| item.source)
    }

    /// Clones the command list so the command remains valid after the queue borrow ends.
    pub(crate) fn command(self) -> Option<(Rc<CmdList>, usize)> {
        self.with_item(|item| match &item.kind {
            QueueItemKind::Command {
                list,
                index,
            } => Some((Rc::clone(list), *index)),
            QueueItemKind::Callback(_) => None,
        })
    }

    pub(crate) fn is_current(self) -> bool {
        let commands = self
            .core
            .command_state();
        let owner = commands
            .items
            .borrow()
            .get(&self.id)
            .and_then(|item| item.queue_owner);
        let Some(owner) = owner else {
            return false;
        };
        if let QueueOwner::Client(client) = owner
            && !self
                .core
                .with_registry(|registry| {
                    registry
                        .active_client(client)
                        .is_some()
                })
        {
            return false;
        }
        commands.with_queue(owner, |queue| queue.current == Some(self.id))
    }

    /// Adds the item's command name and collected formats to `tree`.
    pub(crate) fn merge_formats(self, tree: &mut FormatTree) {
        let (command_name, state) = self.with_item(|item| {
            let name = item
                .command()
                .map(|command| {
                    BString::from(
                        command
                            .entry()
                            .name
                            .to_bytes(),
                    )
                });
            (name, Rc::clone(&item.state))
        });
        if let Some(name) = command_name {
            tree.add_owned(b"command", name);
        }
        let formats = state
            .formats
            .borrow();
        for (key, value) in formats.iter() {
            tree.add_owned(key.as_slice(), value.clone());
        }
    }

    pub(crate) fn print_data(self, bytes: &[u8]) {
        // SAFETY: the queued item keeps its counted client live.
        unsafe { server_client_print(self.client(), true, bytes) }
    }

    pub(crate) fn print_fmt(self, build: impl FnOnce(&mut ByteWriter)) {
        match try_build_bytes(build) {
            Ok(message) => self.print_data(c_string_bytes(&message)),
            Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
        }
    }

    pub(crate) fn error_fmt(self, build: impl FnOnce(&mut ByteWriter)) {
        let client = self.client();
        let command = self.command();
        let command = command
            .as_ref()
            .map(|(list, index)| &list.commands()[*index]);
        // SAFETY: the item owns its counted client, and the cloned list owns the command.
        unsafe { cmdq_error_fmt_for(self.core, client, command, build) }
    }

    pub(crate) fn guard(self, guard: ControlGuard, flags: i32) {
        let (client, time, number) = self.with_item(|item| (item.client, item.time, item.number));
        // SAFETY: a queued item holds a counted client reference.
        unsafe { cmdq_guard_values(self.core, client, time, number, guard, flags) }
    }

    /// Fires a command hook after copying every value needed from the queue item.
    pub(crate) unsafe fn insert_hook(self, current: Option<&FindState>, build: impl FnOnce(&mut ByteWriter)) {
        let (flags, list, command_index) = self.with_item(|item| {
            let QueueItemKind::Command {
                list,
                index,
            } = &item.kind
            else {
                crate::fatalx!("queue callback cannot fire a command hook")
            };
            (
                item.state
                    .flags,
                Rc::clone(list),
                *index,
            )
        });
        if flags.contains(QueueStateFlags::NO_HOOKS) {
            return;
        }
        let name = build_c_string_or_fatal(build);
        let command = &list.commands()[command_index];
        let args: *mut Args = cmd_get_args(ptr::from_ref(command).cast_mut());
        let mut payload = NotificationData::new();
        if let Some(current) = current {
            payload.set_target(current);
        }
        {
            let payload_ref = &mut *payload;
            payload_ref.set_queue_item(self.id);
            let printed_arguments = args_print(args);
            payload_ref.set(b"arguments", borrowed_c_str!(printed_arguments).to_bytes());
            free(printed_arguments.cast());
            let arguments = &*args;

            for index in 0..arguments.count() {
                let key = format!("argument_{index}");
                let value = arguments
                    .string(index)
                    .expect("argument index is in range");
                payload_ref.set(key.as_bytes(), value);
            }
            for flag in arguments.flags() {
                let flag_key = [b"flag_".as_slice(), &[flag]].concat();
                match arguments.get(flag) {
                    Some(value) => payload_ref.set(&flag_key, value),
                    None => payload_ref.set(&flag_key, b"1"),
                }
                for (index, flag_value) in arguments
                    .flag_values(flag)
                    .iter()
                    .enumerate()
                {
                    let mut key = flag_key.clone();
                    key.extend_from_slice(format!("_{index}").as_bytes());
                    let value = flag_value
                        .string()
                        .expect("flag values are strings");
                    payload_ref.set(&key, value);
                }
            }
        }
        events_fire(Notification::custom(name.to_bytes(), payload));
    }
}

/// What the items made from one command list share: the state flags, formats
/// added for them, the key event that queued them, and the current target,
/// which a command may move for the ones after it.
///
/// Items and callers that extend the state's lifetime hold an `Rc`. The
/// mutable parts use interior mutability.
pub struct QueueState {
    flags: QueueStateFlags,
    formats: RefCell<BTreeMap<BString, BString>>,
    event: UnsafeCell<KeyEvent>,
    current: UnsafeCell<FindState>,
}

impl QueueState {
    /// A copy of `event` (no key when omitted) and of `current` when it is a
    /// valid target; otherwise the current target is cleared.
    pub(crate) unsafe fn new(
        current: Option<&FindState>,
        event: Option<&KeyEvent>,
        flags: QueueStateFlags,
    ) -> Self {
        let event = match event {
            Some(event) => event.clone(),
            None => KeyEvent::default(),
        };
        let mut state = QueueState {
            flags,
            formats: RefCell::new(BTreeMap::new()),
            event: UnsafeCell::new(event),
            current: UnsafeCell::new(FindState::default()),
        };
        let own_current = UnsafeCell::get_mut(&mut state.current);
        match current {
            Some(current) if cmd_find_valid_state(current) != 0 => cmd_find_copy_state(own_current, current),
            _ => cmd_find_clear_state(own_current, FindFlags::empty()),
        }
        state
    }

    /// A new state with this state's event and flags, and `current`, or this
    /// state's current target when none is supplied.
    pub(crate) unsafe fn copy(&self, current: Option<&FindState>) -> Self {
        let current = match current {
            Some(current) => current,
            None => &*UnsafeCell::get(&self.current),
        };
        let event = &*UnsafeCell::get(&self.event);
        Self::new(Some(current), Some(event), self.flags)
    }
}

bitflags::bitflags! {
    /// How the items sharing a [`QueueState`] were queued (tmux `CMDQ_STATE_*`;
    /// the bit values are tmux's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct QueueStateFlags: u32 {
        /// Queued by a repeating key binding (`CMDQ_STATE_REPEAT`).
        const REPEAT = 0x1;
        /// Queued by a control client (`CMDQ_STATE_CONTROL`).
        const CONTROL = 0x2;
        /// Its commands fire no hooks (`CMDQ_STATE_NOHOOKS`).
        const NO_HOOKS = 0x4;
    }
}

pub const FORMAT_NONE: i32 = 0;
/// How the log names `client`'s queue: `<name>`, `<address>` for a client
/// without a name yet, or `<global>`.
fn cmdq_name(client: Option<&Client>) -> Vec<u8> {
    let Some(client) = client else {
        return b"<global>".to_vec();
    };
    let mut name = b"<".to_vec();
    if client
        .name
        .is_none()
    {
        name.extend_from_slice(format!("{client:p}").as_bytes());
    } else {
        name.extend_from_slice(client.name());
    }
    name.push(b'>');
    // C formatted this into a 256-byte buffer with `xsnprintf`, which ends
    // the server when the name does not fit.
    if name.len() >= 256 {
        crate::fatalx!("xsnprintf: overflow");
    }
    name
}

fn retain_queue_client(client: Option<&Client>, count: usize) {
    let Some(client) = client else {
        return;
    };
    for _ in 0..count {
        crate::app::server_client::server_client_add_ref(client);
    }
}

unsafe fn queue_owner(client: *mut Client) -> QueueOwner {
    if client.is_null() {
        return QueueOwner::Global;
    }
    QueueOwner::Client(
        (*client)
            .model_key
            .expect("queued client has no model key"),
    )
}

fn resolve_client(core: &CoreState, client: Option<ClientKey>) -> *mut Client {
    let Some(client) = client else {
        return ptr::null_mut();
    };
    core.with_registry(|registry| match registry.client(client) {
        Some(client) => ptr::from_ref(client).cast_mut(),
        None => ptr::null_mut(),
    })
}

/// Adds one format value to the command queue state.
///
/// The value is assembled in full before the state is borrowed, the way
/// `xvasprintf` produced it before `format_add`. A refused allocation is fatal
/// under that same diagnostic, and the abandoned value never reaches the state.
pub(crate) unsafe fn cmdq_add_format(
    state: &QueueState,
    key: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = match try_build_bytes(build) {
        Ok(value) => BString::from(c_string_bytes(&value)),
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    let key = BString::from(borrowed_c_str!(key).to_bytes());
    state
        .formats
        .borrow_mut()
        .insert(key, value);
}
pub fn cmdq_add_formats(state: &QueueState, tree: &FormatTree) {
    let entries = tree
        .resolved_entries()
        .map(|(key, value)| (key.clone(), value.clone()));
    state
        .formats
        .borrow_mut()
        .extend(entries);
}
impl CoreState {
    /// Queues a batch at the end of a client's queue, or the global queue for null.
    pub(crate) unsafe fn append(&self, client: *mut Client, mut batch: QueueItemBatch) -> QueueItemId {
        let owner = queue_owner(client);
        retain_queue_client(
            client.as_ref(),
            batch
                .0
                .len(),
        );
        let queue_name = cmdq_name(client.as_ref());
        let commands = self.command_state();
        let mut last = None;
        while let Some(mut owned) = batch
            .0
            .pop_front()
        {
            owned.client = client;
            owned.queue_owner = Some(owner);
            let id = owned.id;
            let name = owned
                .name
                .clone();
            commands.insert_item(owned);
            commands.with_queue(owner, |queue| {
                queue
                    .items
                    .push_back(id)
            });
            crate::log_debug!("cmdq_append {}: {}", LogBytes(&queue_name), LogBytes(name.as_slice()),);
            last = Some(id);
        }
        last.expect("queue item batch is empty")
    }

    /// Queues a batch after `after` and returns the batch's last item.
    pub(crate) unsafe fn insert_after(&self, after: QueueItemId, mut batch: QueueItemBatch) -> QueueItemId {
        let commands = self.command_state();
        let client = commands.with_item(after, |item| item.client);
        retain_queue_client(
            client.as_ref(),
            batch
                .0
                .len(),
        );
        let queue_name = cmdq_name(client.as_ref());
        let (owner, mut after_name) = commands.with_item(after, |item| {
            (
                item.queue_owner
                    .expect("item is not queued"),
                item.name
                    .clone(),
            )
        });
        let mut position = commands.with_queue(owner, |queue| queue.position(after));
        let mut last = after;
        while let Some(mut owned) = batch
            .0
            .pop_front()
        {
            owned.client = client;
            owned.queue_owner = Some(owner);
            let id = owned.id;
            let name = owned
                .name
                .clone();
            commands.insert_item(owned);
            position += 1;
            commands.with_queue(owner, |queue| {
                queue
                    .items
                    .insert(position, id)
            });
            crate::log_debug!(
                "cmdq_insert_after {}: {} after {}",
                LogBytes(&queue_name),
                LogBytes(name.as_slice()),
                LogBytes(after_name.as_slice()),
            );
            last = id;
            after_name = name;
        }
        last
    }

    /// Lets a waiting item's queue continue. Other lifecycle states are unchanged.
    pub(crate) fn continue_item(&self, id: QueueItemId) {
        self.command_state()
            .with_item_mut(id, |item| {
                if item.lifecycle == ItemLifecycle::Waiting {
                    item.lifecycle = ItemLifecycle::Fired;
                }
            });
    }

    pub(crate) unsafe fn defer_completion(&self, id: QueueItemId) -> bool {
        let commands = self.command_state();
        let Some((owner, client)) = commands.with_item(id, |item| {
            if !item.can_defer() {
                return None;
            }
            Some((
                item.queue_owner
                    .expect("item is not queued"),
                item.client,
            ))
        }) else {
            return false;
        };
        if !commands.with_queue(owner, |queue| queue.current == Some(id)) {
            return false;
        }

        if !client.is_null() {
            crate::app::server_client::server_client_add_ref(&*client);
        }
        commands.with_item_mut(id, |item| {
            item.deferred_completion = Some(DeferredCompletion {
                client,
            });
        });
        true
    }
}

fn cmdq_empty_command(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    Ok(CmdFlow::Normal)
}
/// An unqueued batch with one item per command, sharing `state` (a new one when
/// none); an empty list gives a single callback that does nothing.
pub(crate) unsafe fn cmdq_get_command(list: Rc<CmdList>, state: Option<Rc<QueueState>>) -> QueueItemBatch {
    if list
        .commands()
        .is_empty()
    {
        return cmdq_get_callback(c"cmdq_empty_command".as_ptr(), cmdq_empty_command);
    }
    let state = match state {
        Some(state) => state,
        None => Rc::new(QueueState::new(None, None, QueueStateFlags::empty())),
    };

    let mut batch = QueueItemBatch(VecDeque::new());
    for (index, command) in list
        .commands()
        .iter()
        .enumerate()
    {
        let command = ptr::from_ref(command).cast_mut();
        let item = QueueItem::allocate(
            (*cmd_get_entry(command))
                .name
                .to_bytes(),
            QueueItemKind::Command {
                list: Rc::clone(&list),
                index,
            },
            cmd_get_group(command),
            Rc::clone(&state),
        );
        crate::log_debug!(
            "cmdq_get_command: {} group {}",
            LogBytes(
                item.name
                    .as_slice()
            ),
            item.group,
        );
        batch
            .0
            .push_back(item);
    }
    batch
}
/// Resolves the target an entry's `-s`/`-t` flag names into `state`, or the
/// target client's current state for an entry without that flag.
unsafe fn cmdq_find_flag(
    core: &CoreState,
    item: QueueItemId,
    command: &Command,
    target_client: *mut Client,
    current: FindState,
    flag: &CommandTargetSpec,
) -> Result<FindState, CmdError> {
    let Some(letter) = flag.flag else {
        let mut state = FindState::default();
        cmd_find_from_client(&mut state, target_client, FindFlags::empty());
        return Ok(state);
    };
    let arguments = &*cmd_get_args(ptr::from_ref(command).cast_mut());
    match arguments.get(letter) {
        Some(value) => find_target(
            core,
            item,
            current,
            build_c_string_or_fatal(|output| output.bytes(value)).as_ptr(),
            flag.r#type,
            flag.flags,
        ),
        None => find_target(core, item, current, ptr::null(), flag.r#type, flag.flags),
    }
}
/// Adds the command an item runs to the server message log, with its client,
/// the user running that client when it is not ours, and the key that ran it.
unsafe fn cmdq_add_message(client: *mut Client, command: &Command, key: Key) {
    let printed = cmd_print(ptr::from_ref(command).cast_mut());
    if client.is_null() {
        server_add_message(|message| {
            message.bytes(b"command: ");
            message.bytes(borrowed_c_str!(printed).to_bytes());
        });
    } else {
        // Another user's client is marked `[<user>]`, or `[unknown]` when
        // that uid has no name; (uid_t)-1 is a peer whose uid is unknown.
        let peer_id = (*client)
            .peer_id()
            .expect("live client is missing its peer");
        let uid = proc_get_peer_uid(&*server_proc(), peer_id);
        let user = if uid == u32::MAX || uid == getuid() {
            CString::default()
        } else {
            let password_entry = getpwuid(uid);
            if password_entry.is_null() {
                c"[unknown]".to_owned()
            } else {
                build_c_string_or_fatal(|user| {
                    user.bytes(b"[");
                    user.bytes(borrowed_c_str!((*password_entry).pw_name).to_bytes());
                    user.bytes(b"]");
                })
            }
        };
        if !(*client)
            .session()
            .is_null()
            && key != Key::NONE
        {
            let key = key.name(false);
            server_add_message(|message| {
                message.bytes((*client).name());
                message.bytes(user.as_bytes());
                message.bytes(b" key ");
                message.bytes(&key);
                message.bytes(b": ");
                message.bytes(borrowed_c_str!(printed).to_bytes());
            });
        } else {
            server_add_message(|message| {
                message.bytes((*client).name());
                message.bytes(user.as_bytes());
                message.bytes(b" command: ");
                message.bytes(borrowed_c_str!(printed).to_bytes());
            });
        }
    }
    free(printed.cast());
}
unsafe fn cmdq_finish_command(
    core: &CoreState,
    item: QueueItemId,
    retval: CmdResult,
    completion_client: *mut Client,
    use_stored_find_state: bool,
) {
    let commands = core.command_state();
    let snapshot = commands.with_item(item, |item| {
        let client = item
            .client
            .as_ref()
            .and_then(|client| client.model_key);
        let target_client = item
            .target_client
            .as_ref()
            .and_then(|client| client.model_key);
        item.command_snapshot(client, target_client)
    });
    let command = &snapshot
        .list
        .commands()[snapshot.command_index];
    let entry = command.entry();
    let target = snapshot.target;
    let current = *snapshot
        .state
        .current
        .get();
    let flags = snapshot
        .state
        .flags
        .contains(QueueStateFlags::CONTROL) as i32;
    let mut from_client = FindState::default();

    if retval.is_err() {
        let client_pointer = resolve_client(core, snapshot.client);
        let client_has_session = client_pointer.is_null() || {
            let client = &*client_pointer;
            let session_pointer = client.session();
            !session_pointer.is_null()
        };
        let hook_target = if use_stored_find_state && cmd_find_valid_state(&target) != 0 {
            Some(&target)
        } else if use_stored_find_state && cmd_find_valid_state(&current) != 0 {
            Some(&current)
        } else if client_has_session
            && cmd_find_from_client(&mut from_client, client_pointer, FindFlags::empty()) == 0
        {
            Some(&from_client)
        } else {
            None
        };
        let queue_item = core.queue_item(item);
        queue_item.insert_hook(hook_target, |name| name.bytes(b"command-error"));
        queue_item.guard(ControlGuard::Error, flags);
        return;
    }

    if entry
        .flags
        .contains(CmdEntryFlags::AFTER_HOOK)
    {
        let saved = commands.with_item_mut(item, |item| std::mem::replace(&mut item.client, completion_client));
        let hook_target = if use_stored_find_state && cmd_find_valid_state(&target) != 0 {
            Some(&target)
        } else if use_stored_find_state && cmd_find_valid_state(&current) != 0 {
            Some(&current)
        } else if (completion_client.is_null()
            || !(*completion_client)
                .session()
                .is_null())
            && cmd_find_from_client(&mut from_client, completion_client, FindFlags::empty()) == 0
        {
            Some(&from_client)
        } else {
            None
        };
        if let Some(hook_target) = hook_target {
            core.queue_item(item)
                .insert_hook(Some(hook_target), |name| {
                    name.bytes(b"after-");
                    name.bytes(
                        entry
                            .name
                            .to_bytes(),
                    );
                });
        }
        commands.with_item_mut(item, |item| item.client = saved);
    }
    core.queue_item(item)
        .guard(ControlGuard::End, flags);
}
unsafe fn cmdq_fire_command(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    let core = io.core();
    let commands = core.command_state();
    let (snapshot, group, key) = commands.with_item(item, |item| {
        let client = item
            .client
            .as_ref()
            .and_then(|client| client.model_key);
        let target_client = item
            .target_client
            .as_ref()
            .and_then(|client| client.model_key);
        (
            item.command_snapshot(client, target_client),
            item.group,
            (*item
                .state
                .event
                .get())
            .key,
        )
    });
    let command_list = Rc::clone(&snapshot.list);
    let command = &command_list.commands()[snapshot.command_index];
    let entry = command.entry();
    let arguments = &*cmd_get_args(ptr::from_ref(command).cast_mut());
    let client = resolve_client(core, snapshot.client);
    let queue_name = cmdq_name(client.as_ref());
    let saved = client;
    if core.with_config_state(ConfigState::is_finished) {
        cmdq_add_message(client, command, key);
    }
    if log_get_level() > 1 {
        let printed = cmd_print(ptr::from_ref(command).cast_mut());
        crate::log_debug!(
            "cmdq_fire_command {}: ({}) {}",
            LogBytes(&queue_name),
            group,
            LogBytes::new(borrowed_c_str!(printed).to_bytes()),
        );
        free(printed.cast());
    }
    let flags = snapshot
        .state
        .flags
        .contains(QueueStateFlags::CONTROL) as i32;
    core.queue_item(item)
        .guard(ControlGuard::Begin, flags);

    let client = if client.is_null() {
        cmd_find_client(Some((core, item)), ptr::null(), true)
    } else {
        client
    };
    commands.with_item_mut(item, |item| item.client = client);
    let quiet = entry
        .flags
        .contains(CmdEntryFlags::CLIENT_CAN_FAIL);
    let find_client = |target: Option<&BStr>| match target {
        Some(target) => cmd_find_client(
            Some((core, item)),
            build_c_string_or_fatal(|output| output.bytes(target)).as_ptr(),
            quiet,
        ),
        None => cmd_find_client(Some((core, item)), ptr::null(), quiet),
    };
    let has_client_flag = entry
        .flags
        .intersects(CmdEntryFlags::CLIENT_C_FLAG | CmdEntryFlags::CLIENT_T_FLAG);
    let target_client = if entry
        .flags
        .contains(CmdEntryFlags::CLIENT_C_FLAG)
    {
        find_client(arguments.get(b'c'))
    } else if entry
        .flags
        .contains(CmdEntryFlags::CLIENT_T_FLAG)
    {
        find_client(arguments.get(b't'))
    } else {
        cmd_find_client(Some((core, item)), ptr::null(), true)
    };
    let retval = if has_client_flag && target_client.is_null() && !quiet {
        Err(CmdError)
    } else {
        let current = *snapshot
            .state
            .current
            .get();
        let source = cmdq_find_flag(core, item, command, target_client, current, &entry.source);
        let target = match source {
            Ok(_) => cmdq_find_flag(core, item, command, target_client, current, &entry.target),
            Err(error) => Err(error),
        };
        if let (Ok(source), Ok(target)) = (source, target) {
            let snapshot = commands.with_item_mut(item, |queue_item| {
                queue_item.target_client = target_client;
                queue_item.source = source;
                queue_item.target = target;
                let client = queue_item
                    .client
                    .as_ref()
                    .and_then(|client| client.model_key);
                let target_client = queue_item
                    .target_client
                    .as_ref()
                    .and_then(|client| client.model_key);
                queue_item.command_snapshot(client, target_client)
            });
            let mut context = CmdCtx::new(item, snapshot, io);
            (entry.exec)(command, &mut context)
        } else {
            Err(CmdError)
        }
    };
    let (completion_client, deferred) = commands.with_item_mut(item, |queue_item| {
        let completion_client = std::mem::replace(&mut queue_item.client, saved);
        (
            completion_client,
            queue_item
                .deferred_completion
                .is_some(),
        )
    });
    if retval == Ok(CmdFlow::Wait) && deferred {
        return retval;
    }

    cmdq_finish_command(core, item, retval, completion_client, true);
    // A handler that deferred but finished anyway gives the completion up.
    commands.with_item_mut(item, |item| item.deferred_completion = None);
    retval
}
/// Applies deferred command effects and makes the queue item runnable again.
///
/// This may be called from an I/O dispatch turn outside `cmdq_next`. It does
/// the normal queue drain itself, so `item` is no longer valid after a `true`
/// return. This also releases an item owned by a client that was lost while the
/// lifecycle operation was pending.
impl CoreState {
    pub(crate) unsafe fn complete_pending(
        &self,
        item: QueueItemId,
        retval: CmdResult,
        io: &mut crate::app::driver::IoContext<'_>,
    ) -> bool {
        if retval == Ok(CmdFlow::Wait) {
            return false;
        }
        let commands = self.command_state();
        let Some((completion, queue_client)) = commands
            .with_item_mut(item, |queue_item| Some((queue_item.take_deferred_completion()?, queue_item.client)))
        else {
            return false;
        };

        if !queue_client.is_null() {
            crate::app::server_client::server_client_add_ref(&*queue_client);
        }
        // A deferred lifecycle operation may have freed the borrowed model
        // pointers, so finish by resolving only from the retained client.
        cmdq_finish_command(self, item, retval, completion.client, false);
        if retval.is_err() {
            drop(commands.remove_group(item));
        }
        drop(completion);
        self.continue_item(item);
        cmdq_next(queue_client, io);
        io.request_core_turn();
        if !queue_client.is_null() {
            server_client_unref(queue_client);
        }
        true
    }
}

/// An unqueued callback item that owns its captures and runs once.
pub(crate) unsafe fn cmdq_get_callback<F>(name: *const ::core::ffi::c_char, callback: F) -> QueueItemBatch
where
    F: for<'a> FnOnce(QueueItemId, &mut crate::app::driver::IoContext<'a>) -> CmdResult + 'static,
{
    let state = QueueState::new(None, None, QueueStateFlags::empty());
    let item = QueueItem::allocate(
        borrowed_c_str!(name).to_bytes(),
        QueueItemKind::Callback(Some(Box::new(callback))),
        0,
        Rc::new(state),
    );
    QueueItemBatch(VecDeque::from([item]))
}
/// Reports the error captured by [`cmdq_get_error`].
fn cmdq_error_callback(
    item: QueueItemId,
    error: &CStr,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    io.core()
        .queue_item(item)
        .error_fmt(|message| message.bytes(error.to_bytes()));
    Ok(CmdFlow::Normal)
}
/// An unqueued callback that reports a copy of `error` for its client.
pub(crate) unsafe fn cmdq_get_error(error: *const ::core::ffi::c_char) -> QueueItemBatch {
    let error = borrowed_c_str!(error).to_owned();
    cmdq_get_callback(c"cmdq_error_callback".as_ptr(), move |item, io| cmdq_error_callback(item, &error, io))
}
/// Runs `c`'s queue (the global one for null) until it is empty or an item
/// waits, and returns how many items ran to the end.
pub unsafe fn cmdq_next(client: *mut Client, io: &mut crate::app::driver::IoContext<'_>) -> u32 {
    let core = io.core();
    let owner = queue_owner(client);
    let queue_name = cmdq_name(client.as_ref());
    let name = LogBytes(&queue_name);
    let mut items: u32 = 0;
    let Some(first) = core
        .command_state()
        .with_queue(owner, |queue| {
            queue
                .items
                .front()
                .copied()
        })
    else {
        crate::log_debug!("cmdq_next {name}: empty");
        return 0;
    };
    let first_lifecycle = core
        .command_state()
        .with_item(first, |item| item.lifecycle);
    if first_lifecycle == ItemLifecycle::Waiting {
        crate::log_debug!("cmdq_next {name}: waiting");
        return 0;
    }
    crate::log_debug!("cmdq_next {name}: enter");
    'waiting: {
        loop {
            let Some(id) = core
                .command_state()
                .with_queue(owner, |queue| {
                    let id = queue
                        .items
                        .front()
                        .copied();
                    queue.current = id;
                    id
                })
            else {
                break;
            };
            let (kind, flags, lifecycle, item_name) = core
                .command_state()
                .with_item(id, QueueItem::log_snapshot);
            crate::log_debug!("cmdq_next {name}: {} ({kind}), flags {flags:x}", LogBytes(item_name.as_slice()),);
            match lifecycle {
                ItemLifecycle::Waiting => break 'waiting,
                // Continued after waiting: it has already run.
                ItemLifecycle::Fired => {}
                ItemLifecycle::Pending => {
                    let number = core
                        .command_state()
                        .take_item_number();
                    let is_command = core
                        .command_state()
                        .with_item_mut(id, |item| {
                            item.time = time(ptr::null_mut());
                            item.number = number;
                            matches!(&item.kind, QueueItemKind::Command { .. })
                        });
                    let retval = if is_command {
                        let retval = cmdq_fire_command(id, io);
                        let deferred = core
                            .command_state()
                            .with_item(id, |item| {
                                item.deferred_completion
                                    .is_some()
                            });
                        if retval.is_err() && !deferred {
                            drop(
                                core.command_state()
                                    .remove_group(id),
                            );
                        }
                        retval
                    } else {
                        let callback = core
                            .command_state()
                            .with_item_mut(id, |item| match &mut item.kind {
                                QueueItemKind::Callback(callback) => callback.take(),
                                QueueItemKind::Command {
                                    ..
                                } => unreachable!(),
                            });
                        callback.expect("pending callback runs once")(id, io)
                    };
                    if retval == Ok(CmdFlow::Wait) {
                        core.command_state()
                            .with_item_mut(id, |item| item.lifecycle = ItemLifecycle::Waiting);
                        break 'waiting;
                    }
                    core.command_state()
                        .with_item_mut(id, |item| item.lifecycle = ItemLifecycle::Fired);
                    items += 1;
                }
            }
            core.command_state()
                .with_queue(owner, |queue| {
                    let position = queue.position(id);
                    queue
                        .items
                        .remove(position);
                });
            let item = core
                .command_state()
                .remove_item(id);
            drop(item);
        }
        crate::log_debug!("cmdq_next {name}: exit (empty)");
        return items;
    }
    crate::log_debug!("cmdq_next {name}: exit (wait)");
    items
}
impl CoreState {
    /// The item a client's queue is running, or none while idle or waiting.
    pub(crate) unsafe fn running(&self, client: *mut Client) -> Option<QueueItemId> {
        let owner = queue_owner(client);
        let commands = self.command_state();
        let current = commands.with_queue(owner, |queue| queue.current)?;
        let lifecycle = commands.with_item(current, |item| item.lifecycle);
        (lifecycle != ItemLifecycle::Waiting).then_some(current)
    }
}

unsafe fn cmdq_guard_values(
    core: &CoreState,
    client: *mut Client,
    time: i64,
    number: u32,
    guard: ControlGuard,
    flags: i32,
) {
    if !client.is_null()
        && (*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
    {
        let client = (*client)
            .model_key
            .expect("control queue client is not registered");
        core.control(client)
            .write_guard(guard, time, number, flags);
    }
}
unsafe fn cmdq_error_fmt_for(
    core: &CoreState,
    client: *mut Client,
    command: Option<&Command>,
    build: impl FnOnce(&mut ByteWriter),
) {
    match try_build_c_string(build) {
        Ok(mut message) => cmdq_error_report(core, client, command, &mut message),
        Err(_cause) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    }
}

/// Picks the sink for one built error message.
///
/// An item with no client is reporting about the command source rather than to
/// a person; a client that cannot show a status line is written to directly;
/// everything else lands on the status line.
unsafe fn cmdq_error_report(
    core: &CoreState,
    client: *mut Client,
    command: Option<&Command>,
    message: &mut [u8],
) {
    crate::log_debug!("cmdq_error: {}", LogBytes(c_string_bytes(message)));

    if client.is_null() {
        cmdq_error_record_for_source(core, command, c_string_bytes(message));
        return;
    }
    if (*client)
        .session()
        .is_null()
        || (*client)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
    {
        cmdq_error_write_to_client(core, &mut *client, c_string_bytes(message));
        return;
    }

    // The status line shows the message as a sentence, so it starts with a
    // capital. An empty message capitalises its own terminator, which leaves it
    // empty, exactly as the C path did.
    message[0] = toupper(message[0] as i32) as u8;
    status_message_set(client, -1, 1, 0, 0, |line| line.bytes(c_string_bytes(message)));
}

/// Reports an error that has no client to show it to: it becomes a config load
/// cause while the config is still running, and a server message afterwards.
/// Either way it is prefixed with the command's source position when there is
/// one.
unsafe fn cmdq_error_record_for_source(core: &CoreState, command: Option<&Command>, text: &[u8]) {
    let file = command.and_then(Command::file);
    let line = command.map_or(0, Command::line);

    if !core.with_config_state(ConfigState::is_finished) {
        if let Some(file) = file {
            cfg_add_cause(|cause| {
                cause.bytes(file);
                write!(cause, ":{line}: ");
                cause.bytes(text);
            });
        } else {
            cfg_add_cause(|cause| cause.bytes(text));
        }
    } else if let Some(file) = file {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(file);
            write!(message, ":{line}: ");
            message.bytes(text);
        });
    } else {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(text);
        });
    }
}

/// Writes an error straight to a client that has no status line to put it on,
/// and makes that client exit non-zero. The server message log keeps the
/// message as built, before any sanitizing.
unsafe fn cmdq_error_write_to_client(core: &CoreState, client: &mut Client, text: &[u8]) {
    server_add_message(|message| {
        message.bytes(client.name());
        message.bytes(b" message: ");
        message.bytes(text);
    });

    // A client that never announced UTF-8 support gets a sanitized copy.
    let sanitized = (!client
        .flags
        .intersects(crate::app::server_client::ClientFlags::UTF8))
    .then(|| utf8_sanitize(text));
    let text = match sanitized.as_ref() {
        Some(sanitized) => sanitized.as_slice(),
        None => text,
    };

    if client
        .flags
        .intersects(crate::app::server_client::ClientFlags::CONTROL)
    {
        let client = client
            .model_key
            .expect("control queue client is not registered");
        core.control(client)
            .write_fmt(|line| line.bytes(text));
    } else {
        file_error_fmt(ptr::from_mut(client), |message| {
            message.bytes(text);
            message.bytes(b"\n");
        });
    }
    client.retval = 1;
}

#[cfg(test)]
mod tests {
    #[test]
    fn command_state_keeps_global_queue_and_role_counters() {
        let state = super::CommandState::new();
        let moved = Box::new(state);

        assert!(moved.with_queue(super::QueueOwner::Global, |queue| {
            queue
                .items
                .is_empty()
        }));
        assert_eq!(moved.take_list_group(), 1);
        assert_eq!(moved.take_list_group(), 2);
        assert_eq!(moved.take_item_number(), 1);
        assert_eq!(moved.take_item_number(), 2);
        assert_eq!(moved.begin_source_file(2), Some(1));
        assert_eq!(moved.begin_source_file(2), Some(2));
        assert_eq!(moved.begin_source_file(2), None);
        assert_eq!(moved.finish_source_file(), 1);
        assert_eq!(moved.finish_source_file(), 0);
    }

    /// DIFF.md: each call returns its own name, where C formatted every name into
    /// one static buffer that a later call overwrote.
    #[test]
    fn queue_names_are_independent_values() {
        use crate::app::server_client::Client;
        use std::mem::MaybeUninit;

        let mut first = Box::new(MaybeUninit::new(Client::empty()));
        let mut second = Box::new(MaybeUninit::new(Client::empty()));
        unsafe {
            std::ptr::addr_of_mut!((*first.as_mut_ptr()).name).write(Some(bstr::BString::from(b"first")));
            std::ptr::addr_of_mut!((*second.as_mut_ptr()).name).write(Some(bstr::BString::from(b"second")));
            let first_name = super::cmdq_name(
                first
                    .as_mut_ptr()
                    .as_ref(),
            );
            let second_name = super::cmdq_name(
                second
                    .as_mut_ptr()
                    .as_ref(),
            );
            assert_eq!(first_name, b"<first>");
            assert_eq!(second_name, b"<second>");
            assert_eq!(super::cmdq_name(None), b"<global>");
            (*first.as_mut_ptr()).name = None;
            (*second.as_mut_ptr()).name = None;
        }
    }

    #[test]
    fn discarded_callback_drops_its_capture() {
        let capture = std::rc::Rc::new(());
        let owned = std::rc::Rc::clone(&capture);
        let batch = unsafe {
            super::cmdq_get_callback(c"discarded".as_ptr(), move |_, _| {
                drop(owned);
                Ok(super::CmdFlow::Normal)
            })
        };
        assert_eq!(std::rc::Rc::strong_count(&capture), 2);
        drop(batch);
        assert_eq!(std::rc::Rc::strong_count(&capture), 1);
    }

    mod completion_behavior_tests {
        use std::path::Path;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use super::super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::arguments::ArgumentParseSpec;
        use crate::command::cmd::{CmdExec, CommandEntry};

        static FOLLOWUP_COUNT: AtomicUsize = AtomicUsize::new(0);
        static PRUNED_COUNT: AtomicUsize = AtomicUsize::new(0);
        static SURVIVOR_COUNT: AtomicUsize = AtomicUsize::new(0);
        static WAIT_COUNT: AtomicUsize = AtomicUsize::new(0);
        static LATE_COMPLETION_LOG: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

        const DEFERRED_COMPLETION_CHILD_ENV: &str = "SOMA_WP7_CMDQ_COMPLETION_CHILD";
        const DEFERRED_COMPLETION_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::deferred_completion_queue_transitions_child";
        const LOST_CLIENT_COMPLETION_CHILD_ENV: &str = "SOMA_CMDQ_LOST_CLIENT_COMPLETION_CHILD";
        const LOST_CLIENT_COMPLETION_CHILD_TEST: &str = concat!(
            "command::cmd_queue::tests::completion_behavior_tests::",
            "lost_client_late_completion_keeps_remaining_queue_order_child"
        );

        fn run_isolated_child(environment: &str, test: &str) {
            let output = isolated_child_output(environment, test);
            assert!(
                output
                    .status
                    .success(),
                "isolated cmdq child failed: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }

        fn isolated_child_output(environment: &str, test: &str) -> std::process::Output {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let executable = std::env::current_exe().expect("missing unit-test executable");
            std::process::Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=2s",
                    "10s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    environment,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .output()
                .expect("failed to launch isolated cmdq child")
        }

        /// A registry entry for a test command: no arguments, no targets.
        const fn test_entry(name: &'static CStr, exec: CmdExec) -> CommandEntry {
            CommandEntry {
                name,
                alias: None,
                args: ArgumentParseSpec {
                    template: c"",
                    lower: 0,
                    upper: 0,
                    cb: None,
                },
                usage: c"",
                source: CommandTargetSpec::NONE,
                target: CommandTargetSpec::NONE,
                flags: CmdEntryFlags::empty(),
                exec,
            }
        }

        static DEFER_ENTRY: CommandEntry = test_entry(c"test-deferred", defer_command);
        static LATE_DEFER_ENTRY: CommandEntry = test_entry(c"test-late-deferred", late_defer_command);

        unsafe fn defer_command(
            _command: &Command,
            ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
        ) -> CmdResult {
            assert!(ctx.defer_completion());
            Ok(CmdFlow::Wait)
        }

        unsafe fn late_defer_command(
            _command: &Command,
            ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
        ) -> CmdResult {
            LATE_COMPLETION_LOG
                .lock()
                .expect("late completion log poisoned")
                .push("deferred-dispatched");
            assert!(ctx.defer_completion());
            Ok(CmdFlow::Wait)
        }

        fn count_followup(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            FOLLOWUP_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        }

        fn count_pruned(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            PRUNED_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        }

        fn count_survivor(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            SURVIVOR_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        }

        fn wait_once(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            WAIT_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Wait)
        }

        unsafe fn test_client() -> *mut Client {
            let core = crate::app::core::current_core();
            let mut owner = Box::new(Client::empty());
            let client_pointer = owner.as_mut() as *mut Client;
            let key = core
                .with_registry(|registry| registry.try_insert_client(owner))
                .unwrap_or_else(|_| panic!("test client registry is full"));
            (*client_pointer).core_handle = Some(core);
            (*client_pointer).model_key = Some(key);
            client_pointer
        }

        fn assert_queue_empty(core: &CoreState, key: ClientKey) {
            assert!(
                core.command_state()
                    .with_queue(QueueOwner::Client(key), |queue| queue
                        .items
                        .is_empty())
            );
        }

        unsafe fn free_test_client(client_pointer: *mut Client) {
            let client = &*client_pointer;
            assert_eq!(crate::app::server_client::server_client_reference_count(&*client_pointer), 1);
            let core = client
                .core_handle
                .expect("test client missing core handle");
            let key = client
                .model_key
                .expect("test client missing model key");
            assert_queue_empty(core.state(), key);
            assert!(core.with_registry(|registry| registry.detach_client(key)));
            assert_eq!(core.with_registry(|registry| registry.unpin_client(key)), Ok(0));
            core.state()
                .command_state()
                .remove_client_queue(key);
            let owner = core
                .with_registry(|registry| registry.remove_client(key))
                .expect("test client owner was not removed");
            drop(owner);
        }

        unsafe fn callback(
            name: &'static [u8],
            cb: unsafe fn(QueueItemId, &mut crate::app::driver::IoContext<'_>) -> CmdResult,
            group: u32,
        ) -> QueueItemBatch {
            let mut batch = cmdq_get_callback(
                name.as_ptr()
                    .cast(),
                move |item, io| cb(item, io),
            );
            batch.set_group(group);
            batch
        }

        fn reset_counts() {
            for count in [&FOLLOWUP_COUNT, &PRUNED_COUNT, &SURVIVOR_COUNT, &WAIT_COUNT] {
                count.store(0, Ordering::SeqCst);
            }
        }

        #[test]
        fn deferred_completion_exercises_real_queue_state_transitions() {
            run_isolated_child(DEFERRED_COMPLETION_CHILD_ENV, DEFERRED_COMPLETION_CHILD_TEST);
        }

        #[test]
        fn deferred_completion_queue_transitions_child() {
            if std::env::var_os(DEFERRED_COMPLETION_CHILD_ENV).is_none() {
                return;
            }

            reset_counts();
            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();
                    let core = (*client)
                        .core_handle
                        .expect("test client missing core handle");
                    let commands = core
                        .state()
                        .command_state();
                    let item = command_item(&DEFER_ENTRY, 1);
                    let item_id = item.id();
                    core.state()
                        .append(client, item);
                    core.state()
                        .append(client, callback(b"followup\0", count_followup, 0));
                    assert!(
                        core.state()
                            .find_waiting(item_id)
                            .is_none()
                    );
                    assert_eq!(crate::app::server_client::server_client_reference_count(&*client), 3);
                    assert!(
                        !core
                            .state()
                            .defer_completion(item_id),
                        "defer is only valid during dispatch"
                    );
                    assert_eq!(crate::app::server_client::server_client_reference_count(&*client), 3);

                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert!(
                        core.state()
                            .find_waiting(item_id)
                            .is_some()
                    );
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!(commands.with_item(item_id, |item| item.lifecycle), ItemLifecycle::Waiting);
                    assert!(commands.with_item(item_id, |item| {
                        item.deferred_completion
                            .is_some()
                    }));
                    assert_eq!(crate::app::server_client::server_client_reference_count(&*client), 4);
                    assert!(
                        !core
                            .state()
                            .complete_pending(item_id, Ok(CmdFlow::Wait), &mut driver.io_context())
                    );
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                    assert!(
                        core.state()
                            .complete_pending(item_id, Ok(CmdFlow::Normal), &mut driver.io_context())
                    );
                    assert!(
                        core.state()
                            .find_waiting(item_id)
                            .is_none()
                    );
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                    let key = (*client)
                        .model_key
                        .expect("test client missing model key");
                    assert_queue_empty(core.state(), key);
                    assert_eq!(crate::app::server_client::server_client_reference_count(&*client), 1);

                    let error_item = command_item(&DEFER_ENTRY, 7);
                    let error_id = error_item.id();
                    core.state()
                        .append(client, error_item);
                    core.state()
                        .append(client, callback(b"pruned\0", count_pruned, 7));
                    core.state()
                        .append(client, callback(b"survivor\0", count_survivor, 8));
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert!(
                        core.state()
                            .complete_pending(error_id, Err(CmdError), &mut driver.io_context())
                    );
                    assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                    assert_queue_empty(core.state(), key);
                    assert_eq!(crate::app::server_client::server_client_reference_count(&*client), 1);

                    let waiting = callback(b"ordinary-wait\0", wait_once, 0);
                    let waiting_id = waiting.id();
                    core.state()
                        .append(client, waiting);
                    core.state()
                        .append(client, callback(b"wait-followup\0", count_followup, 0));
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert!(
                        core.state()
                            .find_waiting(waiting_id)
                            .is_some()
                    );
                    assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(commands.with_item(waiting_id, |item| item.lifecycle), ItemLifecycle::Waiting);
                    assert!(commands.with_item(waiting_id, |item| {
                        item.deferred_completion
                            .is_none()
                    }));
                    let key = (*client)
                        .model_key
                        .expect("test client missing model key");
                    assert!(core.with_registry(|registry| registry.detach_client(key)));
                    assert!(
                        core.state()
                            .find_waiting(waiting_id)
                            .is_none()
                    );
                    core.with_registry(|registry| registry.restore_client_order_for_test(key));
                    core.state()
                        .continue_item(waiting_id);
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 1);
                    assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);

                    let global_waiting = callback(b"global-wait\0", wait_once, 0);
                    let global_id = global_waiting.id();
                    assert_ne!(global_id, item_id);
                    core.state()
                        .append(ptr::null_mut(), global_waiting);
                    assert!(
                        core.state()
                            .find_waiting(global_id)
                            .is_none()
                    );
                    assert_eq!(cmdq_next(ptr::null_mut(), &mut driver.io_context()), 0);
                    assert!(
                        core.state()
                            .find_waiting(global_id)
                            .is_some()
                    );
                    core.state()
                        .continue_item(global_id);
                    assert_eq!(cmdq_next(ptr::null_mut(), &mut driver.io_context()), 0);
                    assert!(
                        core.state()
                            .find_waiting(global_id)
                            .is_none()
                    );

                    free_test_client(client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        #[test]
        fn lost_client_late_completion_keeps_remaining_queue_order() {
            run_isolated_child(LOST_CLIENT_COMPLETION_CHILD_ENV, LOST_CLIENT_COMPLETION_CHILD_TEST);
        }

        #[test]
        fn lost_client_late_completion_keeps_remaining_queue_order_child() {
            if std::env::var_os(LOST_CLIENT_COMPLETION_CHILD_ENV).is_none() {
                return;
            }
            LATE_COMPLETION_LOG
                .lock()
                .expect("late completion log poisoned")
                .clear();

            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start cmdq test driver");
                unsafe {
                    let lost_client = test_client();
                    let remaining_client = test_client();
                    let model = (*lost_client)
                        .core_handle
                        .expect("lost test client missing core handle");
                    let pending = command_item(&LATE_DEFER_ENTRY, 1);
                    let pending_id = pending.id();
                    model
                        .state()
                        .append(lost_client, pending);
                    model
                        .state()
                        .append(
                            lost_client,
                            cmdq_get_callback(c"lost-client-followup".as_ptr(), |_, _| {
                                LATE_COMPLETION_LOG
                                    .lock()
                                    .expect("late completion log poisoned")
                                    .push("lost-client-followup");
                                Ok(CmdFlow::Normal)
                            }),
                        );
                    model
                        .state()
                        .append(
                            remaining_client,
                            cmdq_get_callback(c"other-before-completion".as_ptr(), |_, _| {
                                LATE_COMPLETION_LOG
                                    .lock()
                                    .expect("late completion log poisoned")
                                    .push("other-before-completion");
                                Ok(CmdFlow::Normal)
                            }),
                        );

                    assert_eq!(cmdq_next(lost_client, &mut driver.io_context()), 0);
                    let lost_key = (*lost_client)
                        .model_key
                        .expect("lost test client has no key");
                    assert!(model.with_registry(|registry| registry.detach_client(lost_key)));
                    LATE_COMPLETION_LOG
                        .lock()
                        .expect("late completion log poisoned")
                        .push("client-lost");
                    assert!(
                        model
                            .state()
                            .find_waiting(pending_id)
                            .is_none()
                    );

                    assert_eq!(cmdq_next(remaining_client, &mut driver.io_context()), 1);
                    LATE_COMPLETION_LOG
                        .lock()
                        .expect("late completion log poisoned")
                        .push("completion-arrived");
                    assert!(
                        model
                            .state()
                            .complete_pending(pending_id, Ok(CmdFlow::Normal), &mut driver.io_context(),)
                    );
                    LATE_COMPLETION_LOG
                        .lock()
                        .expect("late completion log poisoned")
                        .push("completion-returned");
                    assert!(
                        model
                            .state()
                            .find_waiting(pending_id)
                            .is_none()
                    );

                    model
                        .state()
                        .append(
                            remaining_client,
                            cmdq_get_callback(c"other-after-completion".as_ptr(), |_, _| {
                                LATE_COMPLETION_LOG
                                    .lock()
                                    .expect("late completion log poisoned")
                                    .push("other-after-completion");
                                Ok(CmdFlow::Normal)
                            }),
                        );
                    assert_eq!(cmdq_next(remaining_client, &mut driver.io_context()), 1);

                    assert_eq!(crate::app::server_client::server_client_reference_count(&*lost_client), 1);
                    model
                        .state()
                        .command_state()
                        .remove_client_queue(lost_key);
                    let lost_owner = model.with_registry(|registry| {
                        assert_eq!(registry.unpin_client(lost_key), Ok(0));
                        registry
                            .remove_client(lost_key)
                            .expect("lost test client owner was not removed")
                    });
                    drop(lost_owner);
                    free_test_client(remaining_client);
                }

                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");

            assert_eq!(
                LATE_COMPLETION_LOG
                    .lock()
                    .expect("late completion log poisoned")
                    .as_slice(),
                [
                    "deferred-dispatched",
                    "client-lost",
                    "other-before-completion",
                    "completion-arrived",
                    "lost-client-followup",
                    "completion-returned",
                    "other-after-completion",
                ],
            );
        }

        const EXEC_RESULT_CHILD_ENV: &str = "SOMA_B5T3_CMDQ_EXEC_RESULT_CHILD";
        const EXEC_RESULT_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::exec_results_steer_the_queue_child";

        static NORMAL_ENTRY: CommandEntry = test_entry(c"test-normal", |_, _| Ok(CmdFlow::Normal));
        static STOP_ENTRY: CommandEntry = test_entry(c"test-stop", |_, _| Ok(CmdFlow::Stop));
        static ERROR_ENTRY: CommandEntry = test_entry(c"test-error", |_, _| Err(CmdError));

        /// An unqueued item for `entry`, without hooks, in `group`.
        unsafe fn command_item(entry: &'static CommandEntry, group: u32) -> QueueItemBatch {
            let list = command_list(&[&[entry]]);
            let state = Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
            let mut batch = cmdq_get_command(list, Some(state));
            batch.set_group(group);
            batch
        }

        /// Normal and stop both let the queue go on; an error drops the rest
        /// of its group and nothing else.
        #[test]
        fn exec_results_steer_the_queue() {
            run_isolated_child(EXEC_RESULT_CHILD_ENV, EXEC_RESULT_CHILD_TEST);
        }

        #[test]
        fn exec_results_steer_the_queue_child() {
            if std::env::var_os(EXEC_RESULT_CHILD_ENV).is_none() {
                return;
            }

            reset_counts();
            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();
                    let core = (*client)
                        .core_handle
                        .expect("test client missing core handle");
                    let normal = command_item(&NORMAL_ENTRY, 1);
                    let error = command_item(&ERROR_ENTRY, 2);
                    let stop = command_item(&STOP_ENTRY, 4);
                    core.state()
                        .append(client, normal);
                    core.state()
                        .append(client, callback(b"after-normal\0", count_followup, 1));
                    core.state()
                        .append(client, error);
                    core.state()
                        .append(client, callback(b"pruned\0", count_pruned, 2));
                    core.state()
                        .append(client, callback(b"survivor\0", count_survivor, 3));
                    core.state()
                        .append(client, stop);
                    core.state()
                        .append(client, callback(b"after-stop\0", count_followup, 4));

                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 6);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);
                    assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!((*client).retval, 0, "the handler reported nothing itself");

                    free_test_client(client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        static BOUND_RUNS: AtomicUsize = AtomicUsize::new(0);

        const REBIND_CHILD_ENV: &str = "SOMA_B5T2_CMDQ_REBIND_CHILD";
        const REBIND_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::rebound_key_commands_run_while_queued_child";

        static BOUND_ENTRY: CommandEntry = test_entry(c"test-bound", |_, _| {
            BOUND_RUNS.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        });

        /// A key's command list is shared between the binding and the items
        /// queued from it: rebinding the key while they wait must neither
        /// free the commands under them nor keep the list once they are done.
        #[test]
        fn rebound_key_commands_run_while_queued() {
            run_isolated_child(REBIND_CHILD_ENV, REBIND_CHILD_TEST);
        }

        #[test]
        fn rebound_key_commands_run_while_queued_child() {
            use std::rc::Rc;

            use crate::command::cmd::CmdList;
            use crate::config::key_bindings::{
                KeyTableRef, key_bindings_add, key_bindings_dispatch, key_bindings_remove_table,
            };

            if std::env::var_os(REBIND_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();
                    let table = c"cmdq-rebind";
                    let key = Key::from_char('q');

                    let mut list = CmdList::new();
                    list.append(Command::new(&*(&raw const BOUND_ENTRY), Box::default(), None, 0, 0));
                    let list = Rc::new(list);
                    let bound = Rc::downgrade(&list);
                    key_bindings_add(table.to_bytes(), key, None, false, Some(list));
                    let table_reference =
                        KeyTableRef::lookup(table.to_bytes(), false).expect("bound table exists");
                    let binding = table_reference
                        .table()
                        .binding_cloned(key)
                        .expect("bound key exists");
                    key_bindings_dispatch(&binding, None, client, None, ptr::null_mut());
                    drop(binding);
                    assert_eq!(bound.strong_count(), 2, "the binding and the queued item");

                    // Rebinding drops the old binding and its share of the list.
                    key_bindings_add(table.to_bytes(), key, None, false, Some(Rc::new(CmdList::new())));
                    assert_eq!(bound.strong_count(), 1, "the queued item keeps the list");

                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 1);
                    assert_eq!(BOUND_RUNS.load(Ordering::SeqCst), 1);
                    assert_eq!(bound.strong_count(), 0, "the list went with its last item");

                    key_bindings_remove_table(table.to_bytes());
                    free_test_client(client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        const QUEUE_ORDER_CHILD_ENV: &str = "SOMA_B5T5_CMDQ_ORDER_CHILD";
        const QUEUE_ORDER_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::queue_order_and_state_child";

        /// What the queue ran, in order, as the handlers and callbacks saw it.
        static QUEUE_LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        /// The allocation identity of the state the shared-state list uses.
        static SHARED_STATE: AtomicUsize = AtomicUsize::new(0);

        fn record(event: impl Into<String>) {
            QUEUE_LOG
                .lock()
                .expect("queue log poisoned")
                .push(event.into());
        }

        /// A queued item's name without its address, which changes between runs.
        fn item_label(core: &CoreState, item: QueueItemId) -> String {
            let name = core
                .command_state()
                .with_item(item, |item| {
                    item.name
                        .to_vec()
                });
            let name = String::from_utf8(name).expect("test queue item names are UTF-8");
            name.split('/')
                .next()
                .unwrap_or_default()
                .to_owned()
        }

        static Q_B1: CommandEntry = test_entry(c"q-b1", record_command);
        static Q_B2: CommandEntry = test_entry(c"q-b2", record_command);
        static Q_OK1: CommandEntry = test_entry(c"q-ok1", record_command);
        static Q_FAIL: CommandEntry = test_entry(c"q-fail", record_command);
        static Q_OK2: CommandEntry = test_entry(c"q-ok2", record_command);
        static Q_OK3: CommandEntry = test_entry(c"q-ok3", record_command);
        static Q_STOP: CommandEntry = test_entry(c"q-stop", record_command);
        static Q_AFTER_STOP: CommandEntry = test_entry(c"q-after-stop", record_command);
        static Q_STATE_FIRST: CommandEntry = test_entry(c"q-state-first", record_state);
        static Q_STATE_SECOND: CommandEntry = test_entry(c"q-state-second", record_state);

        /// Records the command's name; `q-fail` and `q-stop` end as named.
        fn record_command(command: &Command, _ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
            let name = command
                .entry()
                .name
                .to_string_lossy()
                .into_owned();
            record(name.as_str());
            match name.as_str() {
                "q-fail" => Err(CmdError),
                "q-stop" => Ok(CmdFlow::Stop),
                _ => Ok(CmdFlow::Normal),
            }
        }

        /// Records what an item sees of the state it shares with the rest of
        /// its list; the first one moves the shared current target.
        unsafe fn record_state(
            command: &Command,
            ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
        ) -> CmdResult {
            let name = command
                .entry()
                .name
                .to_string_lossy()
                .into_owned();
            let current = ctx.current();
            let key = (*ctx.event())
                .key
                .name(false);
            let mut formats = FormatTree::new_no_jobs(
                ctx.core()
                    .handle(),
                ptr::null_mut(),
                None,
                FORMAT_NONE,
                0,
            );
            ctx.core()
                .queue_item(ctx.item_id())
                .merge_formats(&mut *formats);
            let command = format_value(&mut *formats, b"command");
            let shared = format_value(&mut *formats, b"queue_shared");
            record(format!(
                "{name}: idx {} key {} flags {:#x} same-state {} command {command} shared {shared}",
                (*current).index,
                String::from_utf8_lossy(&key),
                ctx.flags()
                    .bits(),
                ptr::from_ref(ctx.state()).addr() == SHARED_STATE.load(Ordering::SeqCst),
            ));
            (*current).index = 7;
            Ok(CmdFlow::Normal)
        }

        fn format_value(formats: &mut FormatTree, wanted: &[u8]) -> String {
            let mut found = String::from("-");
            formats.each(|key, value| {
                if key == wanted {
                    found = value.map_or_else(
                        || String::from("(null)"),
                        |value| {
                            std::str::from_utf8(value)
                                .expect("test format value is UTF-8")
                                .to_owned()
                        },
                    );
                }
            });
            found
        }

        /// Records the label captured by the item.
        fn record_callback(
            _item: QueueItemId,
            label: &CStr,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> CmdResult {
            record(label.to_string_lossy());
            Ok(CmdFlow::Normal)
        }

        fn record_and_wait(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            record("q-wait");
            Ok(CmdFlow::Wait)
        }

        /// Queues around itself while it runs: a command list after itself,
        /// a callback after that list's last item, one at the end of the
        /// queue and one straight after itself.
        unsafe fn spawn_nested(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            record("q-spawn");
            let core = io.core();
            let client = core
                .queue_item(item)
                .client();
            record(format!("running is self {}", core.running(client) == Some(item)));
            let list = command_list(&[&[&Q_B1, &Q_B2]]);
            let state = Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
            let last = core.insert_after(item, cmdq_get_command(list, Some(state)));
            record(format!("insert_after returned {}", item_label(core, last)));
            core.insert_after(last, recorded(c"q-d"));
            let appended = core.append(client, recorded(c"q-c"));
            record(format!("append returned {}", item_label(core, appended)));
            core.insert_after(item, recorded(c"q-e"));
            Ok(CmdFlow::Normal)
        }

        unsafe fn recorded(label: &'static CStr) -> QueueItemBatch {
            cmdq_get_callback(label.as_ptr(), move |item, io| record_callback(item, label, io))
        }

        /// A shared list with one group per slice.
        fn command_list(groups: &[&[&'static CommandEntry]]) -> Rc<CmdList> {
            let mut list = crate::command::cmd::CmdList::new();
            for group in groups {
                let mut part = crate::command::cmd::CmdList::new();
                for &entry in *group {
                    part.append(Command::new(entry, Box::default(), None, 0, 0));
                }
                list.move_from(&mut part);
            }
            Rc::new(list)
        }

        unsafe fn queue_list(
            core: &CoreState,
            client: *mut Client,
            groups: &[&[&'static CommandEntry]],
            state: Rc<QueueState>,
        ) {
            let list = command_list(groups);
            core.append(client, cmdq_get_command(list, Some(state)));
        }

        /// The order the queue runs items in, how waiting, stopping and a
        /// failure in a group steer it, what a list's items share, and that
        /// each client's queue runs on its own.
        #[test]
        fn queue_order_and_state() {
            run_isolated_child(QUEUE_ORDER_CHILD_ENV, QUEUE_ORDER_CHILD_TEST);
        }

        #[test]
        fn queue_order_and_state_child() {
            if std::env::var_os(QUEUE_ORDER_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start cmdq test driver");
                unsafe {
                    // The format tree walks the builtin table, which reads this.
                    let core = driver
                        .io_context()
                        .core_handle();
                    core.state()
                        .set_socket_path(
                            b"/nonexistent/soma-cmdq-order"
                                .as_slice()
                                .into(),
                        );
                    let client = test_client();
                    let other = test_client();
                    let no_hooks = || Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
                    let mut next = |client: *mut Client| {
                        let ran = cmdq_next(client, &mut driver.io_context());
                        record(format!("next -> {ran}"));
                    };

                    // Nested insertion around the running item.
                    core.state()
                        .append(
                            client,
                            cmdq_get_callback(c"q-spawn".as_ptr(), |item, io| spawn_nested(item, io)),
                        );
                    let appended = core
                        .state()
                        .append(client, recorded(c"q-x"));
                    record(format!("append returned {}", item_label(core.state(), appended)));
                    next(client);

                    // A failure drops the rest of its group only.
                    let state = no_hooks();
                    queue_list(core.state(), client, &[&[&Q_OK1, &Q_FAIL, &Q_OK2], &[&Q_OK3]], state);
                    next(client);

                    // A waiting item holds the queue until it is continued.
                    let waiting = cmdq_get_callback(c"q-wait".as_ptr(), record_and_wait);
                    let waiting_id = waiting.id();
                    core.state()
                        .append(client, waiting);
                    core.state()
                        .append(client, recorded(c"q-after-wait"));
                    next(client);
                    record(format!(
                        "running while waiting {}",
                        core.state()
                            .running(client)
                            .is_some()
                    ));
                    next(client);
                    core.state()
                        .continue_item(waiting_id);
                    next(client);

                    // Stop lets the queue go on.
                    let state = no_hooks();
                    queue_list(core.state(), client, &[&[&Q_STOP, &Q_AFTER_STOP]], state);
                    next(client);

                    // One state for every item of a list, outliving the queueing scope.
                    let event = KeyEvent {
                        key: Key::from_char('x'),
                        ..KeyEvent::default()
                    };
                    let state = Rc::new(QueueState::new(None, Some(&event), QueueStateFlags::NO_HOOKS));
                    cmdq_add_format(&state, c"queue_shared".as_ptr(), |value| value.bytes(b"yes"));
                    SHARED_STATE.store(Rc::as_ptr(&state).addr(), Ordering::SeqCst);
                    queue_list(core.state(), client, &[&[&Q_STATE_FIRST], &[&Q_STATE_SECOND]], state);
                    next(client);

                    // Each client, and the global queue, runs on its own.
                    core.state()
                        .append(other, recorded(c"q-other"));
                    core.state()
                        .append(client, recorded(c"q-mine"));
                    core.state()
                        .append(ptr::null_mut(), recorded(c"q-global"));
                    record(format!(
                        "references {} {}",
                        crate::app::server_client::server_client_reference_count(&*client),
                        crate::app::server_client::server_client_reference_count(&*other)
                    ));
                    next(other);
                    next(client);
                    next(ptr::null_mut());
                    record(format!(
                        "references {} {}",
                        crate::app::server_client::server_client_reference_count(&*client),
                        crate::app::server_client::server_client_reference_count(&*other)
                    ));

                    free_test_client(other);
                    free_test_client(client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");

            let log = std::mem::take(
                &mut *QUEUE_LOG
                    .lock()
                    .expect("queue log poisoned"),
            );
            let expected = [
                "append returned [q-x",
                "q-spawn",
                "running is self true",
                "insert_after returned [q-b2",
                "append returned [q-c",
                "q-e",
                "q-b1",
                "q-b2",
                "q-d",
                "q-x",
                "q-c",
                "next -> 7",
                "q-ok1",
                "q-fail",
                "q-ok3",
                "next -> 3",
                "q-wait",
                "next -> 0",
                "running while waiting false",
                "next -> 0",
                "q-after-wait",
                "next -> 1",
                "q-stop",
                "q-after-stop",
                "next -> 2",
                "q-state-first: idx -1 key x flags 0x4 same-state true command q-state-first shared yes",
                "q-state-second: idx 7 key x flags 0x4 same-state true command q-state-second shared yes",
                "next -> 2",
                "references 2 2",
                "q-other",
                "next -> 1",
                "q-mine",
                "next -> 1",
                "q-global",
                "next -> 1",
                "references 1 1",
            ];
            assert_eq!(log, expected);
        }

        const PENDING_FREE_CHILD_ENV: &str = "SOMA_B5T5_CMDQ_PENDING_FREE_CHILD";
        const PENDING_FREE_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::freeing_a_queue_with_pending_items_child";
        const PENDING_FREE_SURVIVED: &str = "freed a queue with a pending item";

        /// A client's queue is only freed empty; one still holding an item
        /// ends the server instead of dropping the item.
        #[test]
        fn freeing_a_queue_with_pending_items_is_fatal() {
            let output = isolated_child_output(PENDING_FREE_CHILD_ENV, PENDING_FREE_CHILD_TEST);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "stdout:\n{stdout}"
            );
            assert!(!stdout.contains(PENDING_FREE_SURVIVED), "stdout:\n{stdout}");
        }

        #[test]
        fn freeing_a_queue_with_pending_items_child() {
            if std::env::var_os(PENDING_FREE_CHILD_ENV).is_none() {
                return;
            }
            let _core = crate::app::core::test_core();
            unsafe {
                let client = test_client();
                let core = (*client)
                    .core_handle
                    .expect("test client missing core handle");
                core.state()
                    .append(client, recorded(c"q-pending"));
                let key = (*client)
                    .model_key
                    .expect("test client missing model key");
                core.state()
                    .with_command_state(|state| state.remove_client_queue(key));
            }
            println!("{PENDING_FREE_SURVIVED}");
        }
    }

    mod add_format_tests {
        use super::super::*;
        fn stored_value(state: &QueueState, key: &[u8]) -> Option<Vec<u8>> {
            state
                .formats
                .borrow()
                .iter()
                .find_map(|(stored_key, value)| (stored_key.as_slice() == key).then(|| value.to_vec()))
        }

        #[test]
        fn cmdq_add_format_builds_the_value_before_borrowing_the_state() {
            unsafe {
                let state = Rc::new(QueueState::new(None, None, QueueStateFlags::empty()));
                assert!(
                    state
                        .formats
                        .borrow()
                        .is_empty()
                );
                cmdq_add_format(&state, c"cmdq_add_format_test_key".as_ptr(), |value| {
                    assert!(
                        state
                            .formats
                            .borrow()
                            .is_empty(),
                        "the state must not be borrowed or changed until the value is built",
                    );
                    value.bytes(b"payload");
                });
                assert_eq!(stored_value(&state, b"cmdq_add_format_test_key"), Some(b"payload".to_vec()),);
            }
        }

        #[test]
        fn cmdq_add_format_keeps_raw_bytes_and_stops_at_the_first_nul() {
            unsafe {
                let state = Rc::new(QueueState::new(None, None, QueueStateFlags::empty()));
                cmdq_add_format(&state, c"cmdq_add_format_raw".as_ptr(), |value| value.bytes(b"raw \xff\xfe"));
                cmdq_add_format(&state, c"cmdq_add_format_nul".as_ptr(), |value| {
                    value.bytes(b"visible\0hidden")
                });
                assert_eq!(stored_value(&state, b"cmdq_add_format_raw"), Some(b"raw \xff\xfe".to_vec()),);
                assert_eq!(stored_value(&state, b"cmdq_add_format_nul"), Some(b"visible".to_vec()),);
            }
        }

        #[test]
        fn later_format_entries_replace_matching_keys() {
            unsafe {
                let state = Rc::new(QueueState::new(None, None, QueueStateFlags::empty()));
                cmdq_add_format(&state, c"cmdq_add_format_first".as_ptr(), |value| value.bytes(b"one"));
                cmdq_add_format(&state, c"cmdq_add_format_second".as_ptr(), |value| value.bytes(b"two"));
                cmdq_add_format(&state, c"cmdq_add_format_first".as_ptr(), |value| value.bytes(b"updated"));
                assert_eq!(
                    state
                        .formats
                        .borrow()
                        .len(),
                    2
                );
                assert_eq!(stored_value(&state, b"cmdq_add_format_first"), Some(b"updated".to_vec()),);
                assert_eq!(stored_value(&state, b"cmdq_add_format_second"), Some(b"two".to_vec()),);
            }
        }

        #[test]
        fn adding_a_tree_copies_resolved_values_and_overrides_existing_entries() {
            let core = crate::app::core::test_core();
            unsafe {
                let state = Rc::new(QueueState::new(None, None, QueueStateFlags::empty()));
                cmdq_add_format(&state, c"shared".as_ptr(), |value| value.bytes(b"old"));
                let mut source = FormatTree::new_no_jobs(core.handle(), ptr::null_mut(), None, FORMAT_NONE, 0);
                source.add(b"other", |value| value.bytes(b"copied"));
                source.add(b"shared", |value| value.bytes(b"new"));

                cmdq_add_formats(&state, &source);

                assert_eq!(stored_value(&state, b"other"), Some(b"copied".to_vec()));
                assert_eq!(stored_value(&state, b"shared"), Some(b"new".to_vec()));
            }
        }
    }

    mod insert_hook_tests {
        use super::super::*;
        use crate::app::log::{log_add_level, log_open};
        use crate::command::arguments::Args;
        use crate::events::{Notification, events_add_sink, events_remove_sink};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };
        use std::cell::Cell;

        /// Bytes the child's hook name carries. Odd and unused by other allocation
        /// cases so the interposer cannot match an unrelated reservation.
        const MESSAGE_SIZE: usize = 6193;

        const CHILD_ENV: &str = "SOMA_CMDQ_INSERT_HOOK_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "command::cmd_queue::tests::insert_hook_tests::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-cmdq-insert-hook-allocation-";
        const PROCEEDED: &str = "proceeded";

        unsafe fn hook_item(flags: QueueStateFlags) -> QueueItemId {
            // The hook only reads the arguments; any real entry will do.
            let entry = &*(&raw const crate::command::cmd_new_session::cmd_new_session_entry);
            let mut list = CmdList::new();
            list.append(Command::new(entry, Box::<Args>::default(), None, 0, 0));
            let state = Rc::new(QueueState::new(None, None, flags));
            let item = cmdq_get_command(Rc::new(list), Some(state));
            crate::app::core::current_core()
                .state()
                .append(ptr::null_mut(), item)
        }

        fn free_hook_item(core: &CoreState, item: QueueItemId) {
            core.command_state()
                .with_queue(QueueOwner::Global, |queue| {
                    let position = queue.position(item);
                    queue
                        .items
                        .remove(position);
                });
            drop(
                core.command_state()
                    .remove_item(item),
            );
        }

        unsafe fn capture_name(notification: &Notification, captured: *mut Vec<Vec<u8>>) {
            let captured = unsafe { &mut *captured };
            captured.push(
                notification
                    .name()
                    .to_vec(),
            );
        }

        #[test]
        fn cmdq_insert_hook_skips_the_name_when_hooks_are_disabled() {
            let core = crate::app::core::test_core();
            let built = Cell::new(false);
            unsafe {
                let item = hook_item(QueueStateFlags::NO_HOOKS);
                core.queue_item(item)
                    .insert_hook(None, |name| {
                        built.set(true);
                        name.bytes(b"command-error");
                    });
                free_hook_item(&core, item);
            }
            assert!(!built.get(), "NO_HOOKS must return before the name is built",);
        }

        #[test]
        fn cmdq_insert_hook_fires_raw_and_dynamic_names() {
            let _registry = crate::events::tests::registry_turn();
            let mut captured: Vec<Vec<u8>> = Vec::new();
            unsafe {
                let item = hook_item(QueueStateFlags::empty());
                let core = crate::app::core::current_core();
                let captured_ptr = &raw mut captured;
                let raw = events_add_sink(
                    b"cmdq-hook-\xff\0"
                        .as_ptr()
                        .cast(),
                    move |notification| capture_name(notification, captured_ptr),
                );
                let dynamic = events_add_sink(c"after-new-session".as_ptr(), move |notification| {
                    capture_name(notification, captured_ptr)
                });
                let truncated = events_add_sink(c"visible".as_ptr(), move |notification| {
                    capture_name(notification, captured_ptr)
                });

                core.state()
                    .queue_item(item)
                    .insert_hook(None, |name| name.bytes(b"cmdq-hook-\xff"));
                let entry_name = b"new-session\0";
                core.state()
                    .queue_item(item)
                    .insert_hook(None, |name| {
                        name.bytes(b"after-");
                        name.bytes(c_string_bytes(entry_name));
                    });
                core.state()
                    .queue_item(item)
                    .insert_hook(None, |name| name.bytes(b"visible\0hidden"));

                events_remove_sink(raw);
                events_remove_sink(dynamic);
                events_remove_sink(truncated);
                free_hook_item(core.state(), item);
            }
            assert_eq!(
                captured,
                vec![b"cmdq-hook-\xff".to_vec(), b"after-new-session".to_vec(), b"visible".to_vec(),],
            );
        }

        #[test]
        fn name_allocation_failure_exits_like_fatal() {
            prove_fatal("cmdq-insert-hook-name", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        #[test]
        fn insert_hook_proceeds_without_the_injected_failure() {
            let run_root = new_run_root("cmdq-insert-hook-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never finished the hook",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the insert-hook allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished the hook after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the insert-hook allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let core = crate::app::core::test_core();
            log_add_level();
            log_open(b"cmdq-insert-hook-allocation");

            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            unsafe {
                let item = hook_item(QueueStateFlags::empty());
                arm_interposer();
                core.queue_item(item)
                    .insert_hook(None, |name| name.bytes(&text));
                std::fs::write(PROCEEDED, b"1").expect("failed to record insert-hook allocation progress");
                free_hook_item(&core, item);
            }
        }
    }

    mod print_allocation {
        //! Exit behaviour of the command print path when its message cannot be allocated.
        //!
        //! The print path builds a whole message before any of it reaches a client, so a
        //! refused allocation has to end the process the way tmux's `fatal` does instead
        //! of printing part of a line or aborting on an infallible append. That is a
        //! process-level fact, so every case re-runs this test binary as a child under a
        //! `malloc` interposer that refuses exactly the one reservation under test, and
        //! reads the outcome back from the exit status and the child's own log.
        //!
        //! Two sites carry the contract and are driven separately:
        //!
        //! - the composed path, where [`cmdq_print_fmt`] assembles a message;
        //! - the copied path, where [`server_client_print`] makes the terminated copy that every sink below
        //!   it reads as a C string.
        //!
        //! What the log proves is that nothing reached the sink: `server_client_print`
        //! logs the message it is about to hand on, so an abandoned message must leave
        //! no such line. The negative control runs the same children without the
        //! interposer, where that line does appear.

        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};
        use std::ptr;

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server_client::server_client_print;
        use crate::command::cmd_queue::{QueueOwner, cmdq_empty_command, cmdq_get_callback};

        /// Byte count of the single reservation the interposer refuses. Both sites are
        /// driven to request exactly this many bytes; it is odd and unusual so that no
        /// unrelated allocation in the child matches it.
        const FAILURE_SIZE: usize = 6151;

        /// Leading text of every payload, so the log line the sink would have produced
        /// is recognisable.
        const MARKER: &str = "print-allocation-marker";

        const CHILD_ENV: &str = "SOMA_PRINT_ALLOC_FAILURE_CHILD";
        const COMPOSED_CHILD: &str =
            "command::cmd_queue::tests::print_allocation::composed_message_allocation_failure_child";
        const COPIED_CHILD: &str =
            "command::cmd_queue::tests::print_allocation::copied_message_allocation_failure_child";

        #[test]
        fn composed_message_allocation_failure_exits_like_fatal() {
            let run_root = new_run_root("composed");
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, COMPOSED_CHILD, Some(&preload));
            let log = child_log(&run_root);

            assert_fatal_exit(&output, &log);
            // `xvasprintf` is what the fixed C tmux reported for this same failure.
            assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
            assert_nothing_reached_the_sink(&output, &log);

            std::fs::remove_dir_all(&run_root).expect("failed to clean composed print failure directory");
        }

        #[test]
        fn copied_message_allocation_failure_exits_like_fatal() {
            let run_root = new_run_root("copied");
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, COPIED_CHILD, Some(&preload));
            let log = child_log(&run_root);

            assert_fatal_exit(&output, &log);
            assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: out of memory");
            assert_nothing_reached_the_sink(&output, &log);

            std::fs::remove_dir_all(&run_root).expect("failed to clean copied print failure directory");
        }

        /// Negative control: the same children and the same payloads with only the
        /// refused reservation removed. Both messages then reach the sink, so the fatal
        /// exits above are attributable to the injected failure rather than to the
        /// payload, the null client or the child harness.
        #[test]
        fn print_paths_reach_the_sink_without_the_injected_failure() {
            for (case, child) in [("composed", COMPOSED_CHILD), ("copied", COPIED_CHILD)] {
                let run_root = new_run_root(&format!("control-{case}"));

                let output = run_child(&run_root, child, None);
                let log = child_log(&run_root);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(0),
                    "{case} control child did not finish normally: {}\n{log}",
                    output.status,
                );
                assert!(
                    !log.contains("fatal:"),
                    "{case} control child reported a fatal without an injected failure:\n{log}",
                );
                assert!(
                    log.contains(&format!("server_client_print: {MARKER}")),
                    "{case} control child never handed a message to the sink:\n{log}",
                );

                std::fs::remove_dir_all(&run_root).expect("failed to clean control print failure directory");
            }
        }

        fn assert_fatal_exit(output: &Output, log: &str) {
            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }

        /// The diagnostic has to keep the timestamped shape of every other log line, not
        /// just carry the right text.
        fn assert_timestamped_fatal(log: &str, expected: &str) {
            let line = log
                .lines()
                .find(|line| line.ends_with(expected))
                .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
            let (timestamp, text) = line
                .split_once(' ')
                .unwrap_or_else(|| panic!("fatal line has no timestamp: {line:?}"));
            let (seconds, microseconds) = timestamp
                .split_once('.')
                .unwrap_or_else(|| panic!("fatal timestamp is not seconds.microseconds: {line:?}"));
            assert!(
                !seconds.is_empty()
                    && seconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "fatal timestamp has no seconds: {line:?}",
            );
            assert!(
                microseconds.len() == 6
                    && microseconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "fatal timestamp has no six-digit microseconds: {line:?}",
            );
            assert_eq!(text, expected, "unexpected fatal text");
        }

        fn assert_nothing_reached_the_sink(output: &Output, log: &str) {
            assert!(!log.contains("server_client_print"), "an abandoned message still reached the sink:\n{log}",);
            for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
                assert!(
                    !String::from_utf8_lossy(bytes).contains(MARKER),
                    "an abandoned message leaked to {stream}:\n{}",
                    String::from_utf8_lossy(bytes),
                );
            }
        }

        fn new_run_root(case: &str) -> PathBuf {
            let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("print-allocation-failure-{case}-{}", std::process::id()));
            std::fs::create_dir_all(&run_root).expect("failed to create print failure test directory");
            run_root
        }

        fn compile_interposer(run_root: &Path) -> PathBuf {
            let preload = run_root.join("print-allocation-failure.so");
            let compile = Command::new("/usr/bin/timeout")
                .args(["--kill-after=1s", "10s", "cc", "-shared", "-fPIC", "-Werror"])
                .arg(format!("-DPRINT_ALLOCATION_FAILURE_SIZE={FAILURE_SIZE}"))
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/print_allocation_failure.c"))
                .arg("-o")
                .arg(&preload)
                .output()
                .expect("failed to launch cc for the print allocation interposer");
            assert!(
                compile
                    .status
                    .success(),
                "failed to compile the print allocation interposer:\n{}",
                String::from_utf8_lossy(&compile.stderr),
            );
            preload
        }

        fn run_child(run_root: &Path, child_test: &str, preload: Option<&Path>) -> Output {
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let mut child = Command::new("/usr/bin/timeout");
            child
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, "1")
                // The fatal text quotes strerror, which is locale dependent.
                .env("LC_ALL", "C")
                .current_dir(run_root);
            if let Some(preload) = preload {
                child.env("LD_PRELOAD", preload);
            }
            child
                .output()
                .expect("failed to launch print failure child")
        }

        /// The child's log, or an empty string when the run produced none.
        fn child_log(run_root: &Path) -> String {
            std::fs::read_dir(run_root)
                .expect("failed to inspect print failure test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect print failure artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-print-allocation-"))
                })
                .map(|path| std::fs::read_to_string(path).expect("failed to read print failure log"))
                .unwrap_or_default()
        }

        /// Gives the child somewhere to write, since `fatal` and the sink's own log line
        /// both go to the log file rather than to a standard stream.
        fn open_child_log() {
            log_add_level();
            log_open(b"print-allocation");
        }

        /// Builds a payload of `length` bytes that starts with [`MARKER`].
        ///
        /// The buffer is given spare capacity up front so its own allocation never
        /// matches the refused size.
        fn payload(length: usize) -> Vec<u8> {
            let mut bytes = Vec::with_capacity(2 * FAILURE_SIZE);
            bytes.extend_from_slice(MARKER.as_bytes());
            bytes.resize(length, b'x');
            bytes
        }

        #[test]
        fn composed_message_allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // An empty writer reserves exactly what the first append asks for, so the
            // payload goes in first to make the refused size predictable. The appends
            // after it must be dropped rather than resurrect a partial message.
            let message = payload(FAILURE_SIZE);
            // A global queue item has no client, which keeps the case to the print path.
            unsafe {
                let core = crate::app::core::test_core();
                let commands = core.command_state();
                let batch = cmdq_get_callback(c"print-allocation".as_ptr(), cmdq_empty_command);
                let item = core.append(ptr::null_mut(), batch);
                core.queue_item(item)
                    .print_fmt(|writer| {
                        writer.bytes(&message);
                        write!(writer, " [{FAILURE_SIZE}]");
                    });
                let removed = commands.with_queue(QueueOwner::Global, |queue| {
                    queue
                        .items
                        .pop_front()
                });
                assert_eq!(removed, Some(item));
                drop(commands.remove_item(item));
            }
        }

        #[test]
        fn copied_message_allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // The copy carries a terminator, so it reserves one byte more than the
            // message it was handed. A null client keeps the case to the copy itself.
            let message = payload(FAILURE_SIZE - 1);
            unsafe { server_client_print(ptr::null_mut(), true, &message) };
        }
    }
}
