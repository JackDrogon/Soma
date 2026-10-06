use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::ClientView;
pub use crate::app::server_client::{Client, KeyEvent};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, find_client};
use crate::config::cfg::ConfigState;
use crate::config::key_string::Key;
use crate::control::ControlGuard;
use crate::events::{Notification, NotificationData};
use bstr::{BStr, BString};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use crate::app::log::{LogBytes, log_get_level};
use crate::platform::bytes::{ByteWriter, build_bytes, build_c_string, c_string_bytes};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::command::cmd::{CmdEntryFlags, CmdFlow, CmdList, CmdResult, Command};
use crate::command::cmd_find::find_target_bytes;
use crate::command::command_queues::CommandQueues;
use crate::error::Message;
pub use crate::format::FormatTree;
use crate::mux::model::ClientKey;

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
}

/// One entry of a command queue: a command from a parsed list, or a callback,
/// with the clients and target state it runs with.
///
/// A pending batch owns each item until it is queued. [`CommandState`] then
/// owns it until the queue has finished with it.
pub struct QueueItem {
    id: QueueItemId,
    /// `[<name>/<address>]`, as the log shows it.
    name: Arc<BString>,
    queue_owner: Option<QueueOwner>,
    /// The client whose queue holds the item, counted while it is queued.
    client: Option<ClientKey>,
    target_client: Option<ClientKey>,
    retained_client: Option<RetainedClient>,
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

    pub(crate) fn item_id(&self) -> QueueItemId {
        self.item
    }

    /// Reports `error` for this command (tmux `cmdq_error`): the `cmdq_error` log line, then the client, the
    /// status line or the configuration causes. Failing the command is a separate `return Err(..)`.
    pub(crate) fn report(&self, error: &crate::error::Error) {
        CommandQueues::new(self.core())
            .report_error(self.client_key(), Some(self.command()), |message| error.write_message(message))
    }

    /// Prints raw bytes to this command's client.
    pub(crate) fn print_data(&self, bytes: &[u8]) {
        ServerActions::new(self.core()).print_client(self.client_key(), true, bytes)
    }

    /// Builds one message and prints it to this command's client.
    pub(crate) fn print_fmt(&self, build: impl FnOnce(&mut ByteWriter)) {
        self.print_data(c_string_bytes(&build_bytes(build)));
    }

    pub(crate) fn command(&self) -> &Command {
        &self
            .list
            .commands()[self.command_index]
    }

    pub(crate) fn client_key(&self) -> Option<ClientKey> {
        self.client
    }

    pub(crate) fn target_client_key(&self) -> Option<ClientKey> {
        self.target_client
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

    /// Copies the input event, sharing its bytes without holding an event borrow across dispatch.
    pub(crate) fn key_event(&self) -> KeyEvent {
        self.state
            .event
            .borrow()
            .clone()
    }

    /// Copies the key and mouse report without retaining the event borrow across dispatch.
    pub(crate) fn input_event(&self) -> (Key, crate::terminal::tty_keys::MouseEvent) {
        let event = self
            .state
            .event
            .borrow();
        (event.key, event.m)
    }

    pub(crate) fn set_mouse_event(&self, mouse: crate::terminal::tty_keys::MouseEvent) {
        self.state
            .event
            .borrow_mut()
            .m = mouse;
    }

    /// Copies the current target before resolution may re-enter queue state.
    pub(crate) fn current_target(&self) -> FindState {
        self.state
            .current
            .get()
    }

    /// Commits a resolved target before hooks or other command effects can read queue state.
    pub(crate) fn set_current_target(&self, current: FindState) {
        self.state
            .current
            .set(current);
    }

    pub(crate) fn flags(&self) -> QueueStateFlags {
        self.state
            .flags
    }

    pub(crate) fn defer_completion(&self) -> bool {
        CommandQueues::new(self.core()).defer_completion(self.item)
    }

    pub(crate) fn insert_hook(&self, current: Option<&FindState>, build: impl FnOnce(&mut ByteWriter)) {
        CommandQueues::new(self.core())
            .item(self.item)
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
type QueueCallback = dyn for<'a> FnOnce(QueueItemId, &mut IoContext<'a>) -> CmdResult;

enum QueueItemKind {
    /// Command `index` of `list`; the item's share keeps the command alive.
    Command {
        list: Rc<CmdList>,
        index: usize,
    },
    Callback(Option<Box<QueueCallback>>),
}

/// Items created together but not yet attached to a queue.
pub(crate) struct QueueItemBatch(pub(super) VecDeque<Box<QueueItem>>);

impl QueueItemBatch {
    /// An unqueued callback whose name is copied and whose capture runs once.
    pub(crate) fn callback<F>(name: &[u8], callback: F) -> Self
    where
        F: for<'a> FnOnce(QueueItemId, &mut IoContext<'a>) -> CmdResult + 'static,
    {
        let state = QueueState::default();
        let item = QueueItem::allocate(
            c_string_bytes(name),
            QueueItemKind::Callback(Some(Box::new(callback))),
            0,
            Rc::new(state),
        );
        Self(VecDeque::from([item]))
    }
}

/// Where an item is in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ItemLifecycle {
    /// Not run yet.
    Pending,
    /// Run; the queue drops it when it next reaches it.
    Fired,
    /// Run and returned [`CmdFlow::Wait`]: it holds its queue until
    /// [`CoreState::continue_item`].
    Waiting,
}

/// Releases one client pin without keeping its role root alive.
pub(super) struct RetainedClient {
    client: ClientKey,
    cleanup: Weak<CoreState>,
}

impl RetainedClient {
    /// Owns the release of a pin already taken by queue orchestration.
    pub(super) fn from_retained(core: &CoreState, client: ClientKey) -> Self {
        Self {
            client,
            cleanup: core.cleanup_token(),
        }
    }
}

impl Drop for RetainedClient {
    fn drop(&mut self) {
        if let Some(core) = self
            .cleanup
            .upgrade()
        {
            ClientView::new(&core, self.client).release();
        }
    }
}

/// Retains the client of a command whose lifecycle operation completes it later.
pub(super) struct DeferredCompletion {
    retained_client: Option<RetainedClient>,
}

impl DeferredCompletion {
    pub(super) fn client(&self) -> Option<ClientKey> {
        self.retained_client
            .as_ref()
            .map(|retained| retained.client)
    }
}

impl QueueItem {
    /// Attaches an unqueued item to a queue whose client pin has already been retained.
    pub(super) fn attach_queue(
        &mut self,
        core: &CoreState,
        client: Option<ClientKey>,
        owner: QueueOwner,
    ) -> (QueueItemId, Arc<BString>) {
        self.client = client;
        self.retained_client = client.map(|client| RetainedClient::from_retained(core, client));
        self.queue_owner = Some(owner);
        (self.id, Arc::clone(&self.name))
    }

    /// Copies the insertion anchor before queue storage is mutated.
    pub(super) fn insertion_anchor(&self) -> (Option<ClientKey>, QueueOwner, Arc<BString>) {
        let owner = self
            .queue_owner
            .expect("item is not queued");
        (self.client, owner, Arc::clone(&self.name))
    }

    /// Releases only a wait; pending work must still run, and fired work must not repeat.
    pub(super) fn continue_item(&mut self) {
        if self.is_waiting() {
            self.lifecycle = ItemLifecycle::Fired;
        }
    }

    pub(super) fn is_waiting(&self) -> bool {
        self.lifecycle == ItemLifecycle::Waiting
    }

    fn has_deferred_completion(&self) -> bool {
        self.deferred_completion
            .is_some()
    }

    /// Copies the queue and client only for a pending command without a deferred completion.
    pub(super) fn deferred_queue(&self) -> Option<(QueueOwner, Option<ClientKey>)> {
        if !matches!(self.kind, QueueItemKind::Command { .. })
            || self.lifecycle != ItemLifecycle::Pending
            || self.has_deferred_completion()
        {
            return None;
        }
        let owner = self
            .queue_owner
            .expect("item is not queued");
        Some((owner, self.client))
    }

    /// Owns the extra client pin already taken for a deferred completion.
    pub(super) fn defer_completion(&mut self, core: &CoreState) {
        self.deferred_completion = Some(DeferredCompletion {
            retained_client: self
                .client
                .map(|client| RetainedClient::from_retained(core, client)),
        });
    }

    /// A new unqueued item, named for the log after `name` and its address.
    fn allocate(name: &[u8], kind: QueueItemKind, group: u32, state: Rc<QueueState>) -> Box<QueueItem> {
        let mut item = Box::new(QueueItem {
            id: QueueItemId::allocate(),
            name: Arc::default(),
            queue_owner: None,
            client: None,
            target_client: None,
            retained_client: None,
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
        let log_name = BString::from(build_bytes(|text| {
            text.bytes(b"[");
            text.bytes(name);
            write!(text, "/{item_pointer:p}]");
        }));
        *Arc::get_mut(&mut item.name).expect("unqueued item uniquely owns its name") = log_name;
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

    fn command_snapshot(&self) -> CommandSnapshot {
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
            client: self.client,
            target_client: self.target_client,
            state: Rc::clone(&self.state),
            source: self.source,
            target: self.target,
        }
    }

    pub(super) fn take_deferred_completion(&mut self) -> Option<(DeferredCompletion, Option<ClientKey>)> {
        if !matches!(self.kind, QueueItemKind::Command { .. }) || !self.is_waiting() {
            return None;
        }
        self.deferred_completion
            .take()
            .map(|completion| (completion, self.client))
    }

    /// tmux's `CMDQ_FIRED`/`CMDQ_WAITING`/`CMDQ_COMPLETION_PENDING` bits and
    /// item type number, which the `-v` log still prints.
    fn log_snapshot(&self) -> (i32, i32, ItemLifecycle, Arc<BString>) {
        let lifecycle = match self.lifecycle {
            ItemLifecycle::Pending => 0,
            ItemLifecycle::Fired => 0x1,
            ItemLifecycle::Waiting => 0x1 | 0x2,
        };
        let completion = if self.has_deferred_completion() { 0x4 } else { 0 };
        let kind = i32::from(matches!(self.kind, QueueItemKind::Callback(_)));
        (kind, lifecycle | completion, self.lifecycle, Arc::clone(&self.name))
    }
}

impl Drop for QueueItem {
    fn drop(&mut self) {
        // Released in C's order: the deferred completion's client, then the
        // queue's; the list and state shares go with the fields.
        self.deferred_completion = None;
        self.retained_client = None;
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
    pub(super) fn append(&mut self, item: QueueItemId) {
        self.items
            .push_back(item);
    }

    pub(super) fn insert(&mut self, position: usize, item: QueueItemId) {
        self.items
            .insert(position, item);
    }

    pub(super) fn current(&self) -> Option<QueueItemId> {
        self.current
    }

    pub(super) fn position(&self, item: QueueItemId) -> usize {
        self.items
            .iter()
            .position(|queued| *queued == item)
            .expect("queued item missing from its queue")
    }

    fn start_next(&mut self) -> Option<QueueItemId> {
        self.current = self
            .items
            .front()
            .copied();
        self.current
    }

    fn remove(&mut self, item: QueueItemId) {
        self.items
            .remove(self.position(item));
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

    pub(super) fn with_item<R>(&self, id: QueueItemId, use_item: impl FnOnce(&QueueItem) -> R) -> R {
        let items = self
            .items
            .borrow();
        use_item(
            items
                .get(&id)
                .expect("queue item is no longer owned"),
        )
    }

    pub(super) fn with_item_mut<R>(&self, id: QueueItemId, use_item: impl FnOnce(&mut QueueItem) -> R) -> R {
        let mut items = self
            .items
            .borrow_mut();
        use_item(
            items
                .get_mut(&id)
                .expect("queue item is no longer owned"),
        )
    }

    pub(super) fn insert_item(&self, item: Box<QueueItem>) {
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

    pub(super) fn with_queue<R>(&self, owner: QueueOwner, use_queue: impl FnOnce(&mut CommandQueue) -> R) -> R {
        let mut queues = self
            .queues
            .borrow_mut();
        let queue = queues
            .entry(owner)
            .or_default();
        use_queue(queue)
    }

    pub(super) fn remove_group(&self, id: QueueItemId) -> Vec<QueueItem> {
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
            let mut removed = Vec::new();
            let mut after_current = false;
            queue
                .items
                .retain(|queued| {
                    if *queued == id {
                        after_current = true;
                        return true;
                    }
                    if after_current
                        && items
                            .get(queued)
                            .expect("queued item is no longer owned")
                            .group
                            == group
                    {
                        removed.push(*queued);
                        return false;
                    }
                    true
                });
            removed
        });
        let mut items = self
            .items
            .borrow_mut();
        removed
            .into_iter()
            .map(|id| {
                *items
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
    pub(super) core: &'root CoreState,
    pub(super) id: QueueItemId,
}

impl QueueItemHandle<'_> {
    fn with_item<R>(self, use_item: impl FnOnce(&QueueItem) -> R) -> R {
        self.core
            .command_state()
            .with_item(self.id, use_item)
    }

    pub(crate) fn client_key(self) -> Option<ClientKey> {
        self.with_item(|item| item.client)
    }

    /// Copies the invoking client's raw name; clientless items have an empty name.
    pub(crate) fn client_name(self) -> BString {
        let client = self.client_key();
        self.core
            .with_registry(|registry| match client.and_then(|key| registry.client(key)) {
                Some(client) => BString::from(client.name()),
                None => BString::default(),
            })
    }

    /// Copies the target identities before parsing or format callbacks re-enter queue storage.
    pub(crate) fn target_keys(self) -> (Option<ClientKey>, FindState) {
        self.with_item(|item| (item.target_client, item.target))
    }

    pub(crate) fn state(self) -> Rc<QueueState> {
        self.with_item(|item| Rc::clone(&item.state))
    }

    /// Copies the retained input event before a callback can re-enter the queue.
    pub(crate) fn key_event(self) -> KeyEvent {
        self.with_item(|item| {
            item.state
                .event
                .borrow()
                .clone()
        })
    }

    /// Copies only the input key and mouse report, without cloning the event's byte owner.
    pub(crate) fn input_event(self) -> (Key, crate::terminal::tty_keys::MouseEvent) {
        self.with_item(|item| {
            let event = item
                .state
                .event
                .borrow();
            (event.key, event.m)
        })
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
        commands.with_queue(owner, |queue| queue.current() == Some(self.id))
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
        ServerActions::new(self.core).print_client(self.client_key(), true, bytes)
    }

    pub(crate) fn print_fmt(self, build: impl FnOnce(&mut ByteWriter)) {
        self.print_data(c_string_bytes(&build_bytes(build)));
    }

    /// Reports `error` for this item (tmux `cmdq_error`); whether the command also fails is the caller's choice.
    pub(crate) fn report(self, error: &crate::error::Error) {
        let client = self.client_key();
        let command = self.command();
        let command = command
            .as_ref()
            .map(|(list, index)| &list.commands()[*index]);
        CommandQueues::new(self.core).report_error(client, command, |message| error.write_message(message))
    }

    /// Writes command framing only for a control client, preserving the command's origin flag.
    pub(crate) fn guard(self, guard: ControlGuard, from_control: bool) {
        let (client, time, number) = self.with_item(|item| (item.client, item.time, item.number));
        let Some(client) = client else { return };
        let is_control = self
            .core
            .with_registry(|registry| {
                registry
                    .client(client)
                    .is_some_and(|client| {
                        client
                            .flags()
                            .contains(crate::app::server_client::ClientFlags::CONTROL)
                    })
            });
        if !is_control {
            return;
        }
        self.core
            .control_clients()
            .context(client)
            .write_guard(guard, time, number, from_control);
    }

    /// Fires a command hook after copying every value needed from the queue item.
    pub(crate) fn insert_hook(self, current: Option<&FindState>, build: impl FnOnce(&mut ByteWriter)) {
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
        let name = build_c_string(build);
        let command = &list.commands()[command_index];
        let arguments = command.args();
        let mut payload = NotificationData::new();
        if let Some(current) = current {
            payload.set_target_keys(self.core, current);
        }
        {
            let payload_ref = &mut *payload;
            payload_ref.set_queue_item(self.id);
            payload_ref.set(
                b"arguments",
                arguments.print(
                    self.core
                        .utf8(),
                ),
            );

            for index in 0..arguments.count() {
                let key = format!("argument_{index}");
                let value = arguments
                    .string(index)
                    .expect("argument index is in range");
                payload_ref.set(key.as_bytes(), value);
            }
            for flag in arguments.flags() {
                let flag_key = [b'f', b'l', b'a', b'g', b'_', flag];
                match arguments.get(flag) {
                    Some(value) => payload_ref.set(&flag_key, value),
                    None => payload_ref.set(&flag_key, b"1"),
                }
                let mut key = Vec::with_capacity(flag_key.len() + 12);
                for (index, flag_value) in arguments
                    .flag_values(flag)
                    .iter()
                    .enumerate()
                {
                    key.clear();
                    key.extend_from_slice(&flag_key);
                    key.extend_from_slice(format!("_{index}").as_bytes());
                    let value = flag_value
                        .string()
                        .expect("flag values are strings");
                    payload_ref.set(&key, value);
                }
            }
        }
        self.core
            .events()
            .fire(Notification::custom(name.to_bytes(), payload));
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
    // Pointer-returning handler bridges remain until their callers migrate.
    // Internal reads always finish before dispatch, hooks or client writes.
    event: RefCell<KeyEvent>,
    current: Cell<FindState>,
}

impl Default for QueueState {
    fn default() -> Self {
        let mut current = FindState::default();
        current.clear(FindFlags::empty());
        Self {
            flags: QueueStateFlags::empty(),
            formats: RefCell::new(BTreeMap::new()),
            event: RefCell::new(KeyEvent::default()),
            current: Cell::new(current),
        }
    }
}

impl QueueState {
    /// Copies the mouse report before target selection can re-enter queue machinery.
    pub(super) fn mouse_event(&self) -> crate::terminal::tty_keys::MouseEvent {
        self.event
            .borrow()
            .m
    }

    /// A copy of `event` (no key when omitted) and of `current` when it is a
    /// valid target; otherwise the current target is cleared.
    pub(crate) fn new(
        core: &CoreState,
        current: Option<&FindState>,
        event: Option<&KeyEvent>,
        flags: QueueStateFlags,
    ) -> Self {
        let mut state = Self {
            flags,
            ..Self::default()
        };
        if let Some(event) = event {
            state.event = RefCell::new(event.clone());
        }
        if let Some(current) = current
            && current.is_valid(core)
        {
            let mut own_current = state
                .current
                .get();
            own_current.copy_from(current);
            state
                .current
                .set(own_current);
        }
        state
    }

    /// A new state with this state's event and flags, and `current`, or this
    /// state's current target when none is supplied.
    pub(crate) fn copy(&self, core: &CoreState, current: Option<&FindState>) -> Self {
        let current = match current {
            Some(current) => *current,
            None => self
                .current
                .get(),
        };
        let event = self
            .event
            .borrow()
            .clone();
        Self::new(core, Some(&current), Some(&event), self.flags)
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

/// How the log names `client`'s queue: `<name>`, `<address>` for a client
/// without a name yet, or `<global>`.
pub(super) fn cmdq_name(client: Option<&Client>) -> Vec<u8> {
    let Some(client) = client else {
        return b"<global>".to_vec();
    };
    let mut name = b"<".to_vec();
    match client.assigned_name() {
        Some(assigned) => name.extend_from_slice(assigned.as_ref()),
        None => name.extend_from_slice(format!("{client:p}").as_bytes()),
    }
    name.push(b'>');
    // C formatted this into a 256-byte buffer with `xsnprintf`, which ends
    // the server when the name does not fit.
    if name.len() >= 256 {
        crate::fatalx!("xsnprintf: overflow");
    }
    name
}

impl QueueOwner {
    pub(super) fn for_client(client: Option<&Client>) -> Self {
        match client {
            Some(client) => Self::Client(
                client
                    .key()
                    .expect("queued client has no model key"),
            ),
            None => Self::Global,
        }
    }
}

/// Adds one format value to the command queue state.
///
/// The value is assembled in full before the state is borrowed, the way
/// `xvasprintf` produced it before `format_add`.
impl QueueState {
    pub(crate) fn add_format(&self, key: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let mut value = build_bytes(build);
        value.truncate(c_string_bytes(&value).len());
        let value = BString::from(value);
        let key = BString::from(c_string_bytes(key));
        self.formats
            .borrow_mut()
            .insert(key, value);
    }
    pub(crate) fn add_formats(&self, tree: &FormatTree) {
        let entries = tree
            .resolved_entries()
            .map(|(key, value)| (key.clone(), value.clone()));
        self.formats
            .borrow_mut()
            .extend(entries);
    }
}
fn cmdq_empty_command(_item: QueueItemId, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    Ok(CmdFlow::Normal)
}
/// An unqueued batch with one item per command, sharing `state` (a new one when
/// none); an empty list gives a single callback that does nothing.
pub(crate) fn cmdq_get_command(list: Rc<CmdList>, state: Option<Rc<QueueState>>) -> QueueItemBatch {
    if list
        .commands()
        .is_empty()
    {
        return QueueItemBatch::callback(b"cmdq_empty_command", cmdq_empty_command);
    }
    let state = match state {
        Some(state) => state,
        None => Rc::new(QueueState::default()),
    };

    let mut batch = QueueItemBatch(VecDeque::with_capacity(
        list.commands()
            .len(),
    ));
    for (index, command) in list
        .commands()
        .iter()
        .enumerate()
    {
        let item = QueueItem::allocate(
            command
                .entry()
                .name
                .to_bytes(),
            QueueItemKind::Command {
                list: Rc::clone(&list),
                index,
            },
            command.group(),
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
fn cmdq_find_flag(
    core: &CoreState,
    item: QueueItemId,
    command: &Command,
    target_client: Option<ClientKey>,
    current: FindState,
    flag: &CommandTargetSpec,
) -> crate::error::Result<FindState> {
    let Some(letter) = flag.flag else {
        let mut state = FindState::default();
        state.fill_from_client(core, target_client, FindFlags::empty());
        return Ok(state);
    };
    let arguments = command.args();
    find_target_bytes(
        core,
        item,
        current,
        arguments
            .get(letter)
            .map(BStr::as_ref),
        flag.r#type,
        flag.flags,
    )
}

impl QueueItemHandle<'_> {
    /// Clientless hooks may use the best session; attached clients keep their current session.
    fn has_session_or_no_client(self, client: Option<ClientKey>) -> bool {
        let Some(client) = client else { return true };
        self.core
            .with_registry(|registry| {
                registry
                    .client(client)
                    .is_none()
                    || registry
                        .client_session(client)
                        .is_some()
            })
    }

    pub(super) fn finish_command(
        self,
        retval: &CmdResult,
        completion_client: Option<ClientKey>,
        use_stored_find_state: bool,
    ) {
        let core = self.core;
        let item = self.id;
        let commands = core.command_state();
        let snapshot = commands.with_item(item, QueueItem::command_snapshot);
        let command = &snapshot
            .list
            .commands()[snapshot.command_index];
        let entry = command.entry();
        let target = snapshot.target;
        let current = snapshot
            .state
            .current
            .get();
        let from_control = snapshot
            .state
            .flags
            .contains(QueueStateFlags::CONTROL);
        let mut from_client = FindState::default();

        if let Err(error) = retval {
            crate::log_debug!(
                "cmdq_report: {}: {}",
                LogBytes::new(
                    entry
                        .name
                        .to_bytes()
                ),
                LogBytes::new(crate::error::diagnostic(error).as_bytes()),
            );
            let client_has_session = self.has_session_or_no_client(snapshot.client);
            let hook_target = if use_stored_find_state && target.is_valid(core) {
                Some(&target)
            } else if use_stored_find_state && current.is_valid(core) {
                Some(&current)
            } else if client_has_session
                && from_client.fill_from_client(core, snapshot.client, FindFlags::empty())
            {
                Some(&from_client)
            } else {
                None
            };
            let queue_item = CommandQueues::new(core).item(item);
            queue_item.insert_hook(hook_target, |name| name.bytes(b"command-error"));
            queue_item.guard(ControlGuard::Error, from_control);
            return;
        }

        if entry
            .flags
            .contains(CmdEntryFlags::AFTER_HOOK)
        {
            let saved =
                commands.with_item_mut(item, |item| std::mem::replace(&mut item.client, completion_client));
            let hook_target = if use_stored_find_state && target.is_valid(core) {
                Some(&target)
            } else if use_stored_find_state && current.is_valid(core) {
                Some(&current)
            } else if self.has_session_or_no_client(completion_client)
                && from_client.fill_from_client(core, completion_client, FindFlags::empty())
            {
                Some(&from_client)
            } else {
                None
            };
            if let Some(hook_target) = hook_target {
                CommandQueues::new(core)
                    .item(item)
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
        CommandQueues::new(core)
            .item(item)
            .guard(ControlGuard::End, from_control);
    }
    fn fire_command(self, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
        let core = self.core;
        let item = self.id;
        let commands = core.command_state();
        let (snapshot, group, key) = commands.with_item(item, |item| {
            (
                item.command_snapshot(),
                item.group,
                item.state
                    .event
                    .borrow()
                    .key,
            )
        });
        let command_list = Rc::clone(&snapshot.list);
        let command = &command_list.commands()[snapshot.command_index];
        let entry = command.entry();
        let arguments = command.args();
        let client = snapshot.client;
        let queue_name = core.with_registry(|registry| {
            cmdq_name(
                snapshot
                    .client
                    .and_then(|key| registry.client(key)),
            )
        });
        let saved = client;
        if core.with_config_state(ConfigState::is_finished) {
            CommandQueues::new(core).record_command(snapshot.client, command, key);
        }
        if log_get_level() > 1 {
            let printed = command.print(core.utf8());
            crate::log_debug!(
                "cmdq_fire_command {}: ({}) {}",
                LogBytes(&queue_name),
                group,
                LogBytes::new(&printed),
            );
        }
        let from_control = snapshot
            .state
            .flags
            .contains(QueueStateFlags::CONTROL);
        CommandQueues::new(core)
            .item(item)
            .guard(ControlGuard::Begin, from_control);

        let client = if snapshot
            .client
            .is_none()
        {
            find_client(core, item, None, true).ok()
        } else {
            client
        };
        commands.with_item_mut(item, |item| item.client = client);
        let quiet = entry
            .flags
            .contains(CmdEntryFlags::CLIENT_CAN_FAIL);
        let find_client_target =
            |target: Option<&BStr>| find_client(core, item, target.map(BStr::as_ref), quiet);
        let has_client_flag = entry
            .flags
            .intersects(CmdEntryFlags::CLIENT_C_FLAG | CmdEntryFlags::CLIENT_T_FLAG);
        let target_client = if entry
            .flags
            .contains(CmdEntryFlags::CLIENT_C_FLAG)
        {
            find_client_target(arguments.get(b'c'))
        } else if entry
            .flags
            .contains(CmdEntryFlags::CLIENT_T_FLAG)
        {
            find_client_target(arguments.get(b't'))
        } else {
            find_client(core, item, None, true)
        };
        let retval = match target_client {
            Err(error) if has_client_flag && !quiet => Err(error),
            result => {
                let target_client = result.ok();
                let current = snapshot
                    .state
                    .current
                    .get();
                // The target is only looked up once the source is found.
                let found = cmdq_find_flag(core, item, command, target_client, current, &entry.source).and_then(
                    |source| {
                        let target = cmdq_find_flag(core, item, command, target_client, current, &entry.target)?;
                        Ok((source, target))
                    },
                );
                match found {
                    Ok((source, target)) => {
                        let snapshot = commands.with_item_mut(item, |queue_item| {
                            queue_item.target_client = target_client;
                            queue_item.source = source;
                            queue_item.target = target;
                            queue_item.command_snapshot()
                        });
                        let mut context = CmdCtx::new(item, snapshot, io);
                        (entry.exec)(command, &mut context)
                    }
                    Err(error) => Err(error),
                }
            }
        };
        let (completion_client, deferred) = commands.with_item_mut(item, |queue_item| {
            let completion_client = queue_item.client;
            queue_item.client = saved;
            (
                completion_client,
                queue_item
                    .deferred_completion
                    .is_some(),
            )
        });
        if matches!(retval, Ok(CmdFlow::Wait)) && deferred {
            return retval;
        }

        self.finish_command(&retval, completion_client, true);
        // A handler that deferred but finished anyway gives the completion up.
        // Releasing the counted client may re-enter the registry or queue machinery.
        let abandoned = commands.with_item_mut(item, |item| {
            item.deferred_completion
                .take()
        });
        drop(abandoned);
        retval
    }
}
/// An unqueued callback that reports `error` for its client when the queue reaches it.
pub(crate) fn cmdq_get_error(error: crate::error::Error) -> QueueItemBatch {
    QueueItemBatch::callback(b"cmdq_error_callback", move |item, io| {
        CommandQueues::new(io.core())
            .item(item)
            .report(&error);
        Ok(CmdFlow::Normal)
    })
}
/// Runs the client's queue (the global one for `None`) until it is empty or an item
/// waits, and returns how many items ran to the end.
pub(crate) fn cmdq_next(client: Option<ClientKey>, io: &mut crate::app::driver::IoContext<'_>) -> u32 {
    let core = io.core();
    let owner = match client {
        Some(client) => QueueOwner::Client(client),
        None => QueueOwner::Global,
    };
    let queue_name = core.with_registry(|registry| cmdq_name(client.and_then(|key| registry.client(key))));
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
        crate::log_debug!("cmdq_next {name}: empty", name = name);
        return 0;
    };
    let first_lifecycle = core
        .command_state()
        .with_item(first, |item| item.lifecycle);
    if first_lifecycle == ItemLifecycle::Waiting {
        crate::log_debug!("cmdq_next {name}: waiting", name = name);
        return 0;
    }
    crate::log_debug!("cmdq_next {name}: enter", name = name);
    'waiting: {
        while let Some(id) = core
            .command_state()
            .with_queue(owner, CommandQueue::start_next)
        {
            let (kind, flags, lifecycle, item_name) = core
                .command_state()
                .with_item(id, QueueItem::log_snapshot);
            crate::log_debug!(
                "cmdq_next {name}: {} ({kind}), flags {flags:x}",
                LogBytes(item_name.as_slice()),
                name = name
            );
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
                            item.time = match SystemTime::now().duration_since(UNIX_EPOCH) {
                                Ok(elapsed) => elapsed.as_secs() as i64,
                                Err(error) => {
                                    let elapsed = error.duration();
                                    -(elapsed.as_secs() as i64) - i64::from(elapsed.subsec_nanos() != 0)
                                }
                            };
                            item.number = number;
                            matches!(&item.kind, QueueItemKind::Command { .. })
                        });
                    let retval = if is_command {
                        let retval = CommandQueues::new(core)
                            .item(id)
                            .fire_command(io);
                        let deferred = core
                            .command_state()
                            .with_item(id, QueueItem::has_deferred_completion);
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
                    if matches!(retval, Ok(CmdFlow::Wait)) {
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
                .with_queue(owner, |queue| queue.remove(id));
            let item = core
                .command_state()
                .remove_item(id);
            drop(item);
        }
        crate::log_debug!("cmdq_next {name}: exit (empty)", name = name);
        return items;
    }
    crate::log_debug!("cmdq_next {name}: exit (wait)", name = name);
    items
}
#[cfg(test)]
pub(crate) mod test_support {
    use super::{CmdFlow, QueueItemBatch, QueueItemId, cmdq_next};
    use crate::app::core::CoreOwner;
    use crate::app::driver::{RoleDriver, run_role};

    /// Runs pending global callbacks before releasing their role root.
    pub(crate) fn drain_global_queue(owner: CoreOwner) {
        run_role(|| async move {
            let mut driver = RoleDriver::start(owner).unwrap();
            cmdq_next(None, &mut driver.io_context());
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// A real identity whose callback has completed, for stale-item and value-collection tests.
    pub(crate) fn completed_item() -> QueueItemId {
        let [item] = completed_items();
        item
    }

    /// Allocates all collection-test identities with one role driver, then completes their callbacks.
    pub(crate) fn completed_items<const N: usize>() -> [QueueItemId; N] {
        let core = crate::app::core::test_support::test_core();
        let items = std::array::from_fn(|_| {
            core.command_queues()
                .append(None, QueueItemBatch::callback(b"identity", |_, _| Ok(CmdFlow::Normal)))
        });
        drain_global_queue(core);
        items
    }
}

#[cfg(test)]
mod tests {
    /// Reads the identity of the first pending item without exposing batch storage outside this file.
    fn batch_id(batch: &super::QueueItemBatch) -> super::QueueItemId {
        batch
            .0
            .front()
            .expect("queue item batch is empty")
            .id
    }

    mod buffer_failures {
        use super::super::*;
        use crate::app::paste::paste_get;
        use crate::command::arguments::{ArgString, ArgValue};
        use crate::command::cmd::test_support::parse_command;

        /// Queues real argv bytes, with a same-group command that must be pruned after failure.
        fn assert_failure(
            words: &[&[u8]],
            current: Option<&FindState>,
            expected: &[u8],
            io: &mut IoContext<'_>,
        ) {
            let core = io.core();
            let mut values: Vec<_> = words
                .iter()
                .map(|word| ArgValue::String(ArgString::from(*word)))
                .collect();
            let command = parse_command(&mut values, None, 0, Default::default()).unwrap();
            let mut list = CmdList::new(core);
            list.append(command);
            let mut pruned = CmdList::parse(core, b"set-buffer -b pruned unreachable", None)
                .unwrap_or_else(|error| panic!("pruned command fixture: {:?}", error.message()));
            list.append_all(Rc::get_mut(&mut pruned).unwrap());
            let state = Rc::new(QueueState::new(core, current, None, QueueStateFlags::NO_HOOKS));
            CommandQueues::new(core).append(None, cmdq_get_command(Rc::new(list), Some(state)));
            let before = ServerActions::new(core)
                .messages_newest_first()
                .len();

            // When
            assert_eq!(cmdq_next(None, io), 1, "command {words:?}");

            // Then
            assert!(paste_get(core, b"pruned").is_none(), "failed group continued: {words:?}");
            let messages = ServerActions::new(core).messages_newest_first();
            assert_eq!(messages.len(), before + 2, "report count for {words:?}");
            assert_eq!(
                messages[0]
                    .text
                    .as_slice(),
                [b"message: ".as_slice(), expected].concat()
            );
            assert!(
                messages[1]
                    .text
                    .starts_with(b"command: "),
                "command log missing for {words:?}"
            );
        }

        /// Given empty buffers and raw-byte names, when commands fail, then each reports once and prunes its group.
        #[test]
        fn lookup_wording_and_group_pruning() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                let cases: &[(&[&[u8]], &[u8])] = &[
                    (&[b"delete-buffer"], b"no buffer"),
                    (&[b"delete-buffer", b"-b", b"missing-\xff"], b"unknown buffer: missing-\xff"),
                    (&[b"set-buffer", b"-n", b"renamed"], b"no buffer"),
                    (
                        &[b"set-buffer", b"-b", b"missing-\xfe", b"-n", b"renamed"],
                        b"unknown buffer: missing-\xfe",
                    ),
                    (&[b"show-buffer"], b"no buffers"),
                    (&[b"show-buffer", b"-b", b"missing-\xff"], b"no buffer missing-\xff"),
                    (&[b"save-buffer", b"unused"], b"no buffers"),
                    (&[b"save-buffer", b"-b", b"missing-\xfe", b"unused"], b"no buffer missing-\xfe"),
                    (&[b"list-buffers", b"-O", b"invalid"], b"invalid sort order"),
                ];
                for &(words, expected) in cases {
                    assert_failure(words, None, expected, &mut driver.io_context());
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a live pane and no buffers, when pasting, then unnamed absence is silent and named absence fails.
        /// An exited pane fails before buffer lookup, even when the requested buffer is also missing.
        #[test]
        fn pane_exit_precedes_buffer_lookup() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                crate::command::test_support::initialize_options(&owner);
                let root = owner.shared_state();
                let core = root.as_ref();
                let (window, pane, _) = crate::mux::layout::test_support::split_window(core, 80, 24);
                let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
                core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.install_endpoint(crate::app::endpoint::NativeEndpoint::create(
                        socket.into(),
                        crate::runtime::io::ModelLink::Pane(pane.id()),
                        true,
                        true,
                    ));
                });
                let session = crate::app::server_client::test_support::session(core, b"buffers");
                let link = core
                    .sessions()
                    .attach(session, window, 0)
                    .unwrap();
                core.sessions()
                    .set_current(session, Some(link));
                let mut current = FindState::default();
                current.fill_from_winlink_pane(core, link, pane, FindFlags::empty());
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                let list = CmdList::parse(core, b"paste-buffer", None)
                    .unwrap_or_else(|error| panic!("paste command fixture: {:?}", error.message()));
                let state = Rc::new(QueueState::new(core, Some(&current), None, QueueStateFlags::NO_HOOKS));
                CommandQueues::new(core).append(None, cmdq_get_command(list, Some(state)));
                let before = ServerActions::new(core)
                    .messages_newest_first()
                    .len();

                // When / Then
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 1);
                let messages = ServerActions::new(core).messages_newest_first();
                assert_eq!(
                    messages.len(),
                    before + 1,
                    "messages: {:?}",
                    messages
                        .iter()
                        .map(|entry| &entry.text)
                        .collect::<Vec<_>>()
                );
                assert_failure(
                    &[b"paste-buffer", b"-b", b"missing-\xff"],
                    Some(&current),
                    b"no buffer missing-\xff",
                    &mut driver.io_context(),
                );
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .record_exit_status(0);
                });
                assert_failure(
                    &[b"paste-buffer", b"-b", b"missing-\xff"],
                    Some(&current),
                    b"target pane has exited",
                    &mut driver.io_context(),
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod finder_failures {
        use super::super::*;
        use crate::error::{Code, CommandError, TargetObject};

        /// Given unresolved command targets, when dispatched, then the reported error reaches the queue unchanged.
        #[test]
        fn original_error_reaches_queue() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                for (command, expected) in [
                    (
                        b"switch-client -c missing-client:".as_slice(),
                        b"can't find client: missing-client".as_slice(),
                    ),
                    (b"switch-client".as_slice(), b"no current client".as_slice()),
                    (b"select-window".as_slice(), b"no current target".as_slice()),
                    (b"move-window -s missing -t ignored".as_slice(), b"no current target".as_slice()),
                ] {
                    let list = CmdList::parse(core, command, None)
                        .unwrap_or_else(|error| panic!("finder command fixture: {:?}", error.message()));
                    let queues = CommandQueues::new(core);
                    let item = queues.append(None, cmdq_get_command(list, None));
                    let before = ServerActions::new(core)
                        .messages_newest_first()
                        .len();
                    // When
                    let result = queues
                        .item(item)
                        .fire_command(&mut driver.io_context());
                    // Then
                    let error = result.unwrap_err();
                    assert_eq!(error.message(), expected, "command {command:?}");
                    assert!(matches!(
                        error.code(),
                        Code::Command(
                            CommandError::TargetNotFound {
                                object: TargetObject::Client,
                                ..
                            } | CommandError::TargetCurrentMissing {
                                object: TargetObject::Client
                            } | CommandError::TargetCurrentUnavailable
                        )
                    ));
                    let messages = ServerActions::new(core).messages_newest_first();
                    // The command's own `command:` entry, then exactly one report.
                    assert_eq!(messages.len(), before + 2, "command {command:?} report count");
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        [b"message: ".as_slice(), expected].concat()
                    );
                    assert_eq!(
                        messages[1]
                            .text
                            .as_slice(),
                        [b"command: ".as_slice(), command].concat()
                    );
                    let commands = core.command_state();
                    let removed = commands.with_queue(QueueOwner::Global, |queue| {
                        queue
                            .items
                            .pop_front()
                    });
                    assert_eq!(removed, Some(item));
                    drop(commands.remove_item(item));
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod handler_contracts {
        use super::super::*;

        /// Given client-bound and clientless items, when reading their identity, then the target is not substituted.
        #[test]
        fn item_client_key_preserves_clientless_and_invoking_identities() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let key = core.with_registry_mut(|registry| registry.insert_client(Box::new(Client::empty())));
            for client in [Some(key), None] {
                let mut item = QueueItem::allocate(
                    b"client-identity",
                    QueueItemKind::Callback(None),
                    0,
                    Rc::new(QueueState::default()),
                );
                item.client = client;
                item.target_client = Some(key);
                let id = item.id;
                core.command_state()
                    .insert_item(item);

                // When
                let handle = core
                    .command_queues()
                    .item(id);
                let actual = handle.client_key();
                // Then
                assert_eq!(actual, client, "target client must not replace {client:?}");
                assert_eq!(
                    handle
                        .target_keys()
                        .0,
                    Some(key)
                );
                drop(
                    core.command_state()
                        .remove_item(id),
                );
            }
        }

        /// Given optional invoking and target clients, when a context is built, then their identities stay distinct.
        #[test]
        fn context_keeps_invoking_and_target_client_keys_distinct() {
            crate::app::driver::run_role(|| async {
                // Given
                let core = crate::app::core::test_support::test_core();
                let (client, target) = core.with_registry_mut(|registry| {
                    let client = registry.insert_client(Box::new(Client::empty()));
                    let target = registry.insert_client(Box::new(Client::empty()));
                    (client, target)
                });
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();
                let mut io = driver.io_context();
                let list = CmdList::parse(io.core(), b"display-message", None)
                    .unwrap_or_else(|error| panic!("client keys fixture: {:?}", error.message()));
                let state = Rc::new(QueueState::default());
                let item = QueueItem::allocate(
                    b"keys",
                    QueueItemKind::Command {
                        list: Rc::clone(&list),
                        index: 0,
                    },
                    0,
                    Rc::clone(&state),
                );
                for (client, target_client) in
                    [(Some(client), Some(target)), (Some(client), None), (None, Some(target)), (None, None)]
                {
                    let snapshot = CommandSnapshot {
                        list: Rc::clone(&list),
                        command_index: 0,
                        client,
                        target_client,
                        state: Rc::clone(&state),
                        source: FindState::default(),
                        target: FindState::default(),
                    };

                    // When
                    let context = CmdCtx::new(item.id, snapshot, &mut io);

                    // Then
                    assert_eq!(context.client_key(), client);
                    assert_eq!(context.target_client_key(), target_client);
                }
                drop(item);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Runs a parsed handler with the same owned snapshot used by the dispatcher, without target lookup.
        pub(super) fn execute(source: &[u8], io: &mut IoContext<'_>) -> CmdResult {
            execute_targets(source, FindState::default(), FindState::default(), io)
        }

        /// Runs a handler against resolved live targets, without changing production dispatch.
        fn execute_targets(
            command: &[u8],
            source: FindState,
            target: FindState,
            io: &mut IoContext<'_>,
        ) -> CmdResult {
            let list = CmdList::parse(io.core(), command, None)
                .unwrap_or_else(|error| panic!("handler fixture: {:?}", error.message()));
            let state = Rc::new(QueueState::default());
            let item = QueueItem::allocate(
                b"handler-fixture",
                QueueItemKind::Command {
                    list: Rc::clone(&list),
                    index: 0,
                },
                0,
                Rc::clone(&state),
            );
            let item_id = item.id;
            io.core()
                .command_state()
                .insert_item(item);
            let snapshot = CommandSnapshot {
                list: Rc::clone(&list),
                command_index: 0,
                client: None,
                target_client: None,
                state,
                source,
                target,
            };
            let mut context = CmdCtx::new(item_id, snapshot, io);
            let command = &list.commands()[0];
            let result = (command
                .entry()
                .exec)(command, &mut context);
            drop(
                context
                    .core()
                    .command_state()
                    .remove_item(item_id),
            );
            result
        }

        mod pane_orders {
            use super::*;

            /// Real command handlers need the same inherited option defaults as server startup.
            fn initialize_options(core: &CoreState) {
                use crate::config::options::{OPTIONS_TABLE, OptionScope};
                for definition in OPTIONS_TABLE {
                    for (scope, options) in [
                        (OptionScope::SERVER, core.global_options()),
                        (OptionScope::SESSION, core.global_session_options()),
                        (OptionScope::WINDOW, core.global_window_options()),
                    ] {
                        if definition
                            .scope
                            .contains(scope)
                        {
                            let command = definition.default_command(core);
                            options
                                .borrow_mut()
                                .set_default_prepared(core, definition, command);
                        }
                    }
                }
            }

            /// Given different index and stacking orders, when moving before, then both precede the target.
            #[test]
            fn same_window_moves_insert_before_in_both_orders() {
                assert_move_orders(b"move-pane -b", true);
            }

            /// Given different index and stacking orders, when moving after, then both follow the target.
            #[test]
            fn same_window_moves_insert_after_in_both_orders() {
                assert_move_orders(b"move-pane", false);
            }

            /// Executes one real move in its own process-local driver.
            fn assert_move_orders(command: &[u8], before: bool) {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    initialize_options(core);
                    let (window, source_pane, target_pane) =
                        crate::mux::layout::test_support::split_window(core, 81, 24);
                    let session = crate::app::server_client::test_support::session(core, b"orders");
                    let link = core
                        .sessions()
                        .attach(session, window, 0)
                        .unwrap();
                    core.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .move_pane_in_z_order(target_pane, 0);
                    });
                    let mut source = FindState::default();
                    source.fill_from_winlink_pane(core, link, source_pane, FindFlags::empty());
                    let mut target = FindState::default();
                    target.fill_from_winlink_pane(core, link, target_pane, FindFlags::empty());
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                    // When
                    let result = execute_targets(command, source, target, &mut driver.io_context());

                    // Then
                    assert_eq!(result.ok(), Some(CmdFlow::Normal), "command {command:?}");
                    let expected = if before {
                        [source_pane, target_pane]
                    } else {
                        [target_pane, source_pane]
                    };
                    core.with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(window.panes(), expected, "index order for {command:?}");
                        assert_eq!(window.z_order(), expected, "stacking order for {command:?}");
                    });
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given two pane geometries, when rotated up, then only index order and positions exchange.
            #[test]
            fn rotation_up_exchanges_geometry_without_rotating_stacking_order() {
                assert_rotation(b"rotate-window");
            }

            /// Given two pane geometries, when rotated down, then only index order and positions exchange.
            #[test]
            fn rotation_down_exchanges_geometry_without_rotating_stacking_order() {
                assert_rotation(b"rotate-window -D");
            }

            /// Executes one real rotation in its own process-local driver.
            fn assert_rotation(command: &[u8]) {
                crate::app::driver::run_role(|| async {
                    // Given
                    let owner = crate::app::core::test_support::test_core();
                    let root = owner.shared_state();
                    let core = root.as_ref();
                    initialize_options(core);
                    let (window, first, second) = crate::mux::layout::test_support::split_window(core, 81, 24);
                    let session = crate::app::server_client::test_support::session(core, b"rotation");
                    let link = core
                        .sessions()
                        .attach(session, window, 0)
                        .unwrap();
                    let geometry = core.with_registry(|registry| {
                        [first, second].map(|key| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            (pane.position(), pane.size(), pane.layout_cell())
                        })
                    });
                    let mut target = FindState::default();
                    target.fill_from_winlink_pane(core, link, first, FindFlags::empty());
                    let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();

                    // When
                    let result =
                        execute_targets(command, FindState::default(), target, &mut driver.io_context());

                    // Then
                    assert_eq!(result.ok(), Some(CmdFlow::Normal), "command {command:?}");
                    core.with_registry(|registry| {
                        let window = registry
                            .window(window)
                            .unwrap();
                        assert_eq!(window.panes(), [second, first], "index order");
                        assert_eq!(window.z_order(), [first, second], "stacking order");
                        for (key, expected) in [(first, geometry[1]), (second, geometry[0])] {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(
                                (pane.position(), pane.size(), pane.layout_cell()),
                                expected,
                                "pane {key:?}"
                            );
                        }
                    });
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// Given invalid handler arguments, when dispatched, then their raw diagnostics and error results stay exact.
        #[test]
        fn handler_errors_keep_bytes_and_failure_results() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                let cases: &[(&[u8], &[u8])] = &[
                    (b"bind-key NotAKey", b"unknown key: NotAKey"),
                    (b"unbind-key", b"missing key"),
                    (b"unbind-key -a x", b"key given with -a"),
                    (b"list-commands not-a-command", b"unknown command: not-a-command"),
                    (b"set-buffer", b"no data specified"),
                    (b"delete-buffer -b missing-\xfe", b"unknown buffer: missing-\xfe"),
                    (b"set-environment '' value", b"empty variable name"),
                    (b"set-environment A=B value", b"variable name contains ="),
                    (b"set-environment -u A value", b"can't specify a value with -u"),
                    (b"set-environment -r A value", b"can't specify a value with -r"),
                    (b"set-environment A", b"no value specified"),
                    (b"show-environment", b"no current session"),
                    (b"show-prompt-history -T invalid", b"invalid type: invalid"),
                    (b"attach-session", b"no sessions"),
                    (b"display-message -F '#{pane_id}' ignored", b"only one of -F or argument must be given"),
                    (b"save-buffer -b missing-\xfe -", b"no buffer missing-\xfe"),
                    (b"set-hook", b"missing argument"),
                    (b"set-hook -B invalid", b"invalid subscription: invalid"),
                    (b"server-access", b"missing user or group argument"),
                ];
                for &(source, diagnostic) in cases {
                    // When
                    let result = execute(source, &mut driver.io_context());
                    let messages = crate::app::server_actions::ServerActions::new(core).messages_newest_first();
                    let expected = [b"message: ".as_slice(), diagnostic].concat();
                    // Then
                    assert!(result.is_err(), "source {:?}", source);
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected,
                        "source {:?}",
                        source
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        mod command_rendering {
            use super::*;

            /// Given aliases and an empty format, when listed, then both one entry and the full table succeed.
            #[test]
            fn empty_command_formats_suppress_output_without_losing_aliases() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let mut driver =
                        crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core())
                            .unwrap();
                    // When / Then
                    for command in [b"list-commands -F '' capturep".as_slice(), b"list-commands -F ''"] {
                        assert_eq!(
                            execute(command, &mut driver.io_context()).ok(),
                            Some(CmdFlow::Normal),
                            "{command:?}"
                        );
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// Given visible and hidden environment entries, when shown globally, then either filter succeeds.
            #[test]
            fn environment_filters_accept_visible_hidden_and_shell_forms() {
                crate::app::driver::run_role(|| async {
                    // Given
                    let mut driver =
                        crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core())
                            .unwrap();
                    for command in
                        [b"set-environment -g RAW value-\xff".as_slice(), b"set-environment -gh SECRET value"]
                    {
                        assert_eq!(execute(command, &mut driver.io_context()).ok(), Some(CmdFlow::Normal));
                    }
                    // When / Then
                    for command in
                        [b"show-environment -g".as_slice(), b"show-environment -gh", b"show-environment -gs RAW"]
                    {
                        assert_eq!(
                            execute(command, &mut driver.io_context()).ok(),
                            Some(CmdFlow::Normal),
                            "{command:?}"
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

        /// Given byte-valued environment and buffers, when handlers mutate them, then values and success stay exact.
        #[test]
        fn handler_mutations_keep_non_utf8_values() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                // When / Then
                for source in [b"set-environment -g RAW value-\xfe".as_slice(), b"set-buffer -b raw value-\xfe"]
                {
                    assert_eq!(
                        execute(source, &mut driver.io_context()).ok(),
                        Some(CmdFlow::Normal),
                        "{source:?}"
                    );
                }
                assert_eq!(
                    core.global_environment()
                        .borrow()
                        .find(b"RAW")
                        .unwrap()
                        .value(),
                    Some(BString::from(b"value-\xfe"))
                );
                assert_eq!(
                    crate::app::paste::paste_get(core, b"raw")
                        .unwrap()
                        .data(),
                    b"value-\xfe"
                );
                assert_eq!(
                    execute(b"delete-buffer -b raw", &mut driver.io_context()).ok(),
                    Some(CmdFlow::Normal)
                );
                assert!(crate::app::paste::paste_get(core, b"raw").is_none(), "buffer was not deleted");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a named raw-byte buffer, when appended and renamed, then bytes and replacement order stay exact.
        #[test]
        fn buffer_append_and_rename_keep_raw_bytes() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                assert_eq!(
                    execute(b"set-buffer -b raw first-\xfe", &mut driver.io_context()).ok(),
                    Some(CmdFlow::Normal)
                );

                // When
                assert_eq!(
                    execute(b"set-buffer -a -b raw second-\xfd", &mut driver.io_context()).ok(),
                    Some(CmdFlow::Normal)
                );
                assert_eq!(
                    execute(b"set-buffer -b raw -n renamed", &mut driver.io_context()).ok(),
                    Some(CmdFlow::Normal)
                );

                // Then
                let io = driver.io_context();
                let core = io.core();
                assert!(crate::app::paste::paste_get(core, b"raw").is_none(), "rename kept the old buffer");
                let buffer = crate::app::paste::paste_get(core, b"renamed").unwrap();
                assert_eq!(buffer.data(), b"first-\xfesecond-\xfd", "buffer bytes changed");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod context_snapshots {
        use super::super::*;

        /// Given a clientless context, when it runs a literal display command, then it logs the unchanged bytes.
        #[test]
        fn clientless_display_keeps_literal_non_utf8_bytes() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());

                // When
                let result =
                    super::handler_contracts::execute(b"display-message -l raw-\xfe", &mut driver.io_context());

                // Then
                assert_eq!(result.ok(), Some(CmdFlow::Normal), "clientless display failed");
                let messages = crate::app::server_actions::ServerActions::new(core).messages_newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: raw-\xfe",
                    "display bytes changed"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a queue context, when current and mouse state are committed, then later reads see owned copies.
        #[test]
        fn current_and_input_snapshots_keep_committed_values() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let mut io = driver.io_context();
                let list = CmdList::parse(io.core(), b"display-message -p value", None)
                    .unwrap_or_else(|error| panic!("context fixture: {:?}", error.message()));
                let state = Rc::new(QueueState::default());
                let batch = cmdq_get_command(Rc::clone(&list), Some(Rc::clone(&state)));
                let item = super::batch_id(&batch);
                let snapshot = CommandSnapshot {
                    list,
                    command_index: 0,
                    client: None,
                    target_client: None,
                    state: Rc::clone(&state),
                    source: FindState::default(),
                    target: FindState::default(),
                };
                let context = CmdCtx::new(item, snapshot, &mut io);
                let mut current = FindState::default();
                current.set_index(Some(7));
                current.flags = FindFlags::QUIET;
                let mouse = crate::terminal::tty_keys::MouseEvent {
                    valid: true,
                    x: 19,
                    y: 23,
                    ..Default::default()
                };

                // When
                context.set_current_target(current);
                context.set_mouse_event(mouse);
                let saved_current = context.current_target();
                let (_, saved_mouse) = context.input_event();
                state
                    .current
                    .set(FindState::default());
                context.set_mouse_event(Default::default());

                // Then
                assert_eq!(saved_current.index(), Some(7), "current snapshot was not retained");
                assert_eq!(saved_current.flags, FindFlags::QUIET);
                assert!(saved_mouse.valid, "mouse snapshot was not retained");
                assert_eq!((saved_mouse.x, saved_mouse.y), (19, 23));
                drop(context);
                drop(batch);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod ordering {
        use super::super::*;

        /// Given pending and waiting callbacks, when continued, then pending work still runs and waits run once.
        #[test]
        fn continuing_callbacks_preserves_pending_work_and_never_repeats_waiting_work() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let calls = Rc::new(Cell::new(0));
                let first_calls = Rc::clone(&calls);
                let queues = CommandQueues::new(core);
                let first = queues.append(
                    None,
                    QueueItemBatch::callback(b"waiting-\xff", move |_, _| {
                        first_calls.set(first_calls.get() + 1);
                        Ok(CmdFlow::Wait)
                    }),
                );
                let tail_calls = Rc::clone(&calls);
                queues.append(
                    None,
                    QueueItemBatch::callback(b"tail", move |_, _| {
                        tail_calls.set(tail_calls.get() + 10);
                        Ok(CmdFlow::Normal)
                    }),
                );

                // When / Then
                queues.continue_item(first);
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 0, "pending callback skipped its wait");
                assert_eq!(calls.get(), 1, "pending work did not run once");
                assert_eq!(queues.running(None), None, "waiting item was reported as running");
                assert!(!queues.defer_completion(first), "callbacks cannot defer command completion");
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 0, "waiting queue advanced");
                queues.continue_item(first);
                queues.continue_item(first);
                assert_eq!(queues.running(None), Some(first), "continued item lost its current identity");
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 1, "tail did not run after continuation");
                assert_eq!(calls.get(), 11, "waiting callback ran twice or tail was skipped");
                assert_eq!(queues.running(None), None, "drained queue retained a running item");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given appended callbacks, when another batch is inserted after the first, then it precedes the tail.
        #[test]
        fn insert_after_preserves_batch_order_and_returns_its_last_item() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let callback = || QueueItemBatch::callback(b"ordering", |_, _| Ok(CmdFlow::Normal));
            let first = CommandQueues::new(&core).append(None, callback());
            let tail = CommandQueues::new(&core).append(None, callback());
            let mut batch = callback();
            let inserted_first = super::batch_id(&batch);
            let second = callback();
            let inserted_last = super::batch_id(&second);
            batch
                .0
                .extend(second.0);

            // When
            let last = CommandQueues::new(&core).insert_after(first, batch);
            let order = core
                .command_state()
                .with_queue(QueueOwner::Global, |queue| std::mem::take(&mut queue.items));

            // Then
            assert_eq!(last, inserted_last, "inserted batch must return its tail");
            assert_eq!(order, [first, inserted_first, inserted_last, tail], "queue order changed");
            for item in order {
                drop(
                    core.command_state()
                        .remove_item(item),
                );
            }
        }
    }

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
        use crate::app::server_client::test_support::register_test_client;

        let core = crate::app::core::test_support::test_core();
        let first = register_test_client(&core, b"first");
        let second = register_test_client(&core, b"second");
        let first_name = core.with_registry(|registry| super::cmdq_name(registry.client(first)));
        let second_name = core.with_registry(|registry| super::cmdq_name(registry.client(second)));
        assert_eq!(first_name, b"<first>");
        assert_eq!(second_name, b"<second>");
        assert_eq!(super::cmdq_name(None), b"<global>");
    }

    /// Given a captured value, when its unqueued callback is dropped, then the capture is released.
    #[test]
    fn discarded_callback_drops_its_capture() {
        // Given
        let capture = std::rc::Rc::new(());
        let owned = std::rc::Rc::clone(&capture);
        let batch = super::QueueItemBatch::callback(b"discarded", move |_, _| {
            drop(owned);
            Ok(super::CmdFlow::Normal)
        });
        assert_eq!(std::rc::Rc::strong_count(&capture), 2);

        // When
        drop(batch);

        // Then
        assert_eq!(std::rc::Rc::strong_count(&capture), 1);
    }

    mod completion_behavior_tests {
        use std::ffi::CStr;
        use std::path::Path;
        use std::ptr;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use super::super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::arguments::ArgumentParseSpec;
        use crate::command::cmd::{CmdExec, CommandEntry};
        use crate::error::{Error, MuxError};
        use crate::format::{FormatFlags, FormatTag};

        static FOLLOWUP_COUNT: AtomicUsize = AtomicUsize::new(0);
        static PRUNED_COUNT: AtomicUsize = AtomicUsize::new(0);
        static SURVIVOR_COUNT: AtomicUsize = AtomicUsize::new(0);
        static WAIT_COUNT: AtomicUsize = AtomicUsize::new(0);
        static LATE_COMPLETION_LOG: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

        /// Given a queued capture, when the callback runs, then dispatch releases it and empties the queue.
        #[test]
        fn draining_global_callbacks_releases_captures() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let capture = Rc::new(());
                let captured = Rc::clone(&capture);
                owner
                    .command_queues()
                    .append(
                        None,
                        QueueItemBatch::callback(b"capture", move |_, _| {
                            drop(captured);
                            Ok(CmdFlow::Normal)
                        }),
                    );
                assert_eq!(Rc::strong_count(&capture), 2);
                let mut driver = RoleDriver::start(owner).unwrap();

                // When / Then
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 1);
                assert_eq!(Rc::strong_count(&capture), 1);
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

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

        fn defer_command(_command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
            assert!(ctx.defer_completion());
            Ok(CmdFlow::Wait)
        }

        fn late_defer_command(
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

        fn count_pruned(_command: &Command, _ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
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

        fn test_client(core: &CoreState) -> ClientKey {
            crate::app::server_client::test_support::register_test_client(core, b"")
        }

        /// Given a retained client, when its cleanup token drops, then exactly its extra pin is released.
        #[test]
        fn cleanup_releases_only_its_retained_client_pin() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            test_client(&core);
            let client = core.with_registry(|registry| registry.client_keys()[0]);
            CommandQueues::new(&core).retain_client(Some(client), 1);
            let retained = RetainedClient::from_retained(&core, client);

            // When
            drop(retained);

            // Then
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(1));
        }

        /// Given optional clients and several pins, when retained, then only the requested live client changes.
        #[test]
        fn retaining_multiple_pins_preserves_optional_clients() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let client = test_client(&core);
            // When
            CommandQueues::new(&core).retain_client(None, 3);
            CommandQueues::new(&core).retain_client(Some(client), 0);
            CommandQueues::new(&core).retain_client(Some(client), 3);
            // Then
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(4));
            for _ in 0..3 {
                drop(RetainedClient::from_retained(&core, client));
            }
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(1));
        }

        /// Given a cleanup token surviving its root, when released late, then it never accesses the dead registry.
        #[test]
        fn late_client_cleanup_does_not_keep_the_root_alive() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            test_client(&core);
            let client = core.with_registry(|registry| registry.client_keys()[0]);
            CommandQueues::new(&core).retain_client(Some(client), 1);
            let retained = RetainedClient::from_retained(&core, client);
            let cleanup = core.cleanup_token();

            // When
            drop(core);

            // Then
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "client cleanup retained a strong root"
            );
            drop(retained);
        }

        fn assert_queue_empty(core: &CoreState, key: ClientKey) {
            assert!(
                core.command_state()
                    .with_queue(QueueOwner::Client(key), |queue| queue
                        .items
                        .is_empty())
            );
        }

        fn free_test_client(core: &CoreState, key: ClientKey) {
            assert_eq!(core.with_registry(|registry| registry.client_pins(key)), Some(1));
            assert_queue_empty(core, key);
            assert!(core.with_registry_mut(|registry| registry.detach_client(key)));
            release_test_client(core, key);
        }

        /// Releases empty client storage after its production detach operation.
        fn release_test_client(core: &CoreState, key: ClientKey) {
            assert_eq!(core.with_registry_mut(|registry| registry.unpin_client(key)), Ok(0));
            core.command_state()
                .remove_client_queue(key);
            let owner = core
                .with_registry_mut(|registry| registry.remove_client(key))
                .expect("test client owner was not removed");
            drop(owner);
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
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = test_client(core);
                let commands = core.command_state();
                let queues = CommandQueues::new(core);
                let pins = || {
                    core.with_registry(|registry| {
                        registry
                            .client_pins(client)
                            .unwrap()
                    })
                };

                let item = command_batch(core, &[&[&DEFER_ENTRY]]);
                let item_id = super::batch_id(&item);
                queues.append(Some(client), item);
                queues.append(Some(client), QueueItemBatch::callback(b"followup\0", count_followup));
                assert!(
                    core.command_queues()
                        .find_waiting(item_id)
                        .is_none()
                );
                assert_eq!(pins(), 3);
                assert!(
                    !core
                        .command_queues()
                        .defer_completion(item_id),
                    "defer is only valid during dispatch"
                );
                assert_eq!(pins(), 3);

                assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 0);
                assert!(
                    core.command_queues()
                        .find_waiting(item_id)
                        .is_some()
                );
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(commands.with_item(item_id, |item| item.lifecycle), ItemLifecycle::Waiting);
                assert!(commands.with_item(item_id, |item| {
                    item.deferred_completion
                        .is_some()
                }));
                assert_eq!(pins(), 4);
                assert!(
                    !core
                        .command_queues()
                        .complete_pending(item_id, Ok(CmdFlow::Wait), &mut driver.io_context())
                );
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                assert!(
                    core.command_queues()
                        .complete_pending(item_id, Ok(CmdFlow::Normal), &mut driver.io_context())
                );
                assert!(
                    core.command_queues()
                        .find_waiting(item_id)
                        .is_none()
                );
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                assert_queue_empty(core, client);
                assert_eq!(pins(), 1);

                let error_item = command_batch(core, &[&[&DEFER_ENTRY, &PRUNED_ENTRY]]);
                let error_id = super::batch_id(&error_item);
                queues.append(Some(client), error_item);
                queues.append(Some(client), QueueItemBatch::callback(b"survivor\0", count_survivor));
                assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 0);
                let error = Error::from(MuxError::PaneExited);
                assert!(
                    core.command_queues()
                        .complete_pending(error_id, Err(error), &mut driver.io_context())
                );
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                assert_queue_empty(core, client);
                assert_eq!(pins(), 1);

                let waiting = QueueItemBatch::callback(b"ordinary-wait\0", wait_once);
                let waiting_id = super::batch_id(&waiting);
                queues.append(Some(client), waiting);
                queues.append(Some(client), QueueItemBatch::callback(b"wait-followup\0", count_followup));
                assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 0);
                assert!(
                    core.command_queues()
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
                assert!(core.with_registry_mut(|registry| registry.detach_client(client)));
                assert!(
                    core.command_queues()
                        .find_waiting(waiting_id)
                        .is_none()
                );
                // A detached client's pinned queue can still drain; it never re-enters the live client order.
                queues.continue_item(waiting_id);
                assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1);
                assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);

                let global_waiting = QueueItemBatch::callback(b"global-wait\0", wait_once);
                let global_id = super::batch_id(&global_waiting);
                assert_ne!(global_id, item_id);
                queues.append(None, global_waiting);
                assert!(
                    core.command_queues()
                        .find_waiting(global_id)
                        .is_none()
                );
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 0);
                assert!(
                    core.command_queues()
                        .find_waiting(global_id)
                        .is_some()
                );
                queues.continue_item(global_id);
                assert_eq!(cmdq_next(None, &mut driver.io_context()), 0);
                assert!(
                    core.command_queues()
                        .find_waiting(global_id)
                        .is_none()
                );
                assert_eq!(pins(), 1);
                assert_queue_empty(core, client);
                assert!(core.with_registry(|registry| {
                    registry
                        .active_client(client)
                        .is_none()
                }));
                release_test_client(core, client);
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
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let lost_client = test_client(core);
                let remaining_client = test_client(core);
                let queues = CommandQueues::new(core);
                let pending = command_batch(core, &[&[&LATE_DEFER_ENTRY]]);
                let pending_id = super::batch_id(&pending);
                queues.append(Some(lost_client), pending);
                queues.append(
                    Some(lost_client),
                    QueueItemBatch::callback(b"lost-client-followup", |_, _| {
                        LATE_COMPLETION_LOG
                            .lock()
                            .unwrap()
                            .push("lost-client-followup");
                        Ok(CmdFlow::Normal)
                    }),
                );
                queues.append(
                    Some(remaining_client),
                    QueueItemBatch::callback(b"other-before-completion", |_, _| {
                        LATE_COMPLETION_LOG
                            .lock()
                            .unwrap()
                            .push("other-before-completion");
                        Ok(CmdFlow::Normal)
                    }),
                );

                assert_eq!(cmdq_next(Some(lost_client), &mut driver.io_context()), 0);
                assert!(core.with_registry_mut(|registry| registry.detach_client(lost_client)));
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push("client-lost");
                assert!(
                    core.command_queues()
                        .find_waiting(pending_id)
                        .is_none()
                );
                assert_eq!(cmdq_next(Some(remaining_client), &mut driver.io_context()), 1);
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push("completion-arrived");
                assert!(
                    core.command_queues()
                        .complete_pending(pending_id, Ok(CmdFlow::Normal), &mut driver.io_context())
                );
                LATE_COMPLETION_LOG
                    .lock()
                    .unwrap()
                    .push("completion-returned");
                assert!(
                    core.command_queues()
                        .find_waiting(pending_id)
                        .is_none()
                );

                queues.append(
                    Some(remaining_client),
                    QueueItemBatch::callback(b"other-after-completion", |_, _| {
                        LATE_COMPLETION_LOG
                            .lock()
                            .unwrap()
                            .push("other-after-completion");
                        Ok(CmdFlow::Normal)
                    }),
                );
                assert_eq!(cmdq_next(Some(remaining_client), &mut driver.io_context()), 1);
                assert_eq!(core.with_registry(|registry| registry.client_pins(lost_client)), Some(1));
                core.command_state()
                    .remove_client_queue(lost_client);
                let lost_owner = core.with_registry_mut(|registry| {
                    assert_eq!(registry.unpin_client(lost_client), Ok(0));
                    registry
                        .remove_client(lost_client)
                        .expect("lost test client owner was not removed")
                });
                drop(lost_owner);
                free_test_client(core, remaining_client);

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
        static ERROR_ENTRY: CommandEntry = test_entry(c"test-error", |_, _| {
            let error = Error::from(MuxError::PaneExited);
            Err(error)
        });
        static FOLLOWUP_ENTRY: CommandEntry =
            test_entry(c"test-followup", |_, ctx| count_followup(ctx.item_id(), ctx.io()));
        static PRUNED_ENTRY: CommandEntry = test_entry(c"test-pruned", count_pruned);
        static SURVIVOR_ENTRY: CommandEntry =
            test_entry(c"test-survivor", |_, ctx| count_survivor(ctx.item_id(), ctx.io()));

        /// Commands grouped by the production list operations, with hooks disabled.
        fn command_batch(core: &CoreState, groups: &[&[&'static CommandEntry]]) -> QueueItemBatch {
            let list = command_list(core, groups);
            let state = Rc::new(QueueState::new(core, None, None, QueueStateFlags::NO_HOOKS));
            cmdq_get_command(list, Some(state))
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
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                let client = test_client(core);
                let queues = CommandQueues::new(core);
                let batch = command_batch(
                    core,
                    &[
                        &[&NORMAL_ENTRY, &FOLLOWUP_ENTRY],
                        &[&ERROR_ENTRY, &PRUNED_ENTRY],
                        &[&SURVIVOR_ENTRY],
                        &[&STOP_ENTRY, &FOLLOWUP_ENTRY],
                    ],
                );
                queues.append(Some(client), batch);

                assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 6);
                assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                assert_eq!(
                    core.with_registry(|registry| registry
                        .client(client)
                        .unwrap()
                        .exit_status()),
                    0,
                    "the handler reported nothing itself"
                );
                free_test_client(core, client);
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        const TYPED_ERROR_CHILD_ENV: &str = "SOMA_B19_CMDQ_TYPED_ERROR_CHILD";
        const TYPED_ERROR_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::typed_failure_logged_child";

        static TYPED_ERROR_ENTRY: CommandEntry = test_entry(c"test-typed-error", |_, ctx| {
            let source = std::io::Error::from_raw_os_error(2);
            let error = crate::error::Error::from(crate::error::ProcessError::JobFork {
                source,
            });
            ctx.report(&error);
            Err(error)
        });

        /// Given a handler that reports and returns a typed failure, when the queue runs it, then the report is
        /// written once and the `-v` log gets both the `cmdq_error` and xerror's `cmdq_report` line.
        #[test]
        fn typed_failure_logged() {
            use crate::app::test_support::{child_log, new_run_root, run_child};
            // Given
            let root = new_run_root("cmdq-typed-error");
            // When
            let output = run_child(&root, TYPED_ERROR_CHILD_ENV, TYPED_ERROR_CHILD_TEST);
            // Then
            assert!(
                output
                    .status
                    .success(),
                "typed error child failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let log = child_log(&root, "tmux-typed-error-");
            assert!(
                log.contains("cmdq_error: fork error: No such file or directory\n"),
                "cmdq_error line: {log}"
            );
            assert!(
                log.contains("cmdq_report: test-typed-error: fork error: No such file or directory\n"),
                "cmdq_report line: {log}"
            );
            std::fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn typed_failure_logged_child() {
            if std::env::var_os(TYPED_ERROR_CHILD_ENV).is_none() {
                return;
            }
            crate::app::log::log_add_level();
            crate::app::log::log_open(b"typed-error");
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                core.global_options()
                    .borrow_mut()
                    .set_default(core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                let batch = command_batch(core, &[&[&TYPED_ERROR_ENTRY, &PRUNED_ENTRY]]);
                CommandQueues::new(core).append(None, batch);

                assert_eq!(cmdq_next(None, &mut driver.io_context()), 1);
                assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0, "the failure dropped the rest of its group");
                let messages = crate::app::server_actions::ServerActions::new(core).messages_newest_first();
                assert!(
                    messages[0]
                        .text
                        .ends_with(b"No such file or directory"),
                    "the report reached the server messages: {:?}",
                    BStr::new(&messages[0].text)
                );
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
            use crate::config::key_bindings::{KeyTableRef, key_bindings_dispatch};

            if std::env::var_os(REBIND_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core())
                    .expect("failed to start cmdq test driver");
                {
                    let client = test_client(
                        driver
                            .io_context()
                            .core(),
                    );
                    let table = c"cmdq-rebind";
                    let key = Key::from_char('q');

                    let mut list = CmdList::new(
                        driver
                            .io_context()
                            .core(),
                    );
                    list.append(Command::new(&BOUND_ENTRY, Default::default(), None, 0, Default::default()));
                    let list = Rc::new(list);
                    let bound = Rc::downgrade(&list);
                    let io = driver.io_context();
                    let core = io.core();
                    core.key_bindings()
                        .add(core.utf8(), table.to_bytes(), key, None, false, Some(list));
                    let table_reference = KeyTableRef::lookup(
                        driver
                            .io_context()
                            .core(),
                        table.to_bytes(),
                        false,
                    )
                    .expect("bound table exists");
                    let binding = table_reference
                        .table()
                        .binding_cloned(key)
                        .expect("bound key exists");
                    key_bindings_dispatch(
                        driver
                            .io_context()
                            .core(),
                        &binding,
                        None,
                        Some(client),
                        None,
                        None,
                    );
                    drop(binding);
                    assert_eq!(bound.strong_count(), 2, "the binding and the queued item");

                    // Rebinding drops the old binding and its share of the list.
                    let io = driver.io_context();
                    let core = io.core();
                    core.key_bindings()
                        .add(core.utf8(), table.to_bytes(), key, None, false, Some(Rc::new(CmdList::new(core))));
                    assert_eq!(bound.strong_count(), 1, "the queued item keeps the list");

                    assert_eq!(cmdq_next(Some(client), &mut driver.io_context()), 1);
                    assert_eq!(BOUND_RUNS.load(Ordering::SeqCst), 1);
                    assert_eq!(bound.strong_count(), 0, "the list went with its last item");

                    let io = driver.io_context();
                    let core = io.core();
                    core.key_bindings()
                        .remove_table(core, table.to_bytes());
                    free_test_client(
                        driver
                            .io_context()
                            .core(),
                        client,
                    );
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
                "q-fail" => {
                    let error = Error::from(MuxError::PaneExited);
                    Err(error)
                }
                "q-stop" => Ok(CmdFlow::Stop),
                _ => Ok(CmdFlow::Normal),
            }
        }

        /// Records what an item sees of the state it shares with the rest of
        /// its list; the first one moves the shared current target.
        fn record_state(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
            let name = command
                .entry()
                .name
                .to_string_lossy()
                .into_owned();
            assert!(
                ctx.state
                    .event
                    .try_borrow_mut()
                    .is_ok(),
                "event borrow must end before dispatch"
            );
            let mut current = ctx
                .state
                .current
                .get();
            let key = ctx
                .state
                .event
                .borrow()
                .key
                .name(
                    ctx.core()
                        .utf8(),
                    false,
                );
            let mut formats =
                FormatTree::new_no_jobs(ctx.core(), None, None, FormatTag::None, FormatFlags::empty());
            CommandQueues::new(ctx.core())
                .item(ctx.item_id())
                .merge_formats(&mut formats);
            let command = format_value(&mut formats, b"command");
            let shared = format_value(&mut formats, b"queue_shared");
            record(format!(
                "{name}: idx {:?} key {} flags {:#x} same-state {} command {command} shared {shared}",
                current.index(),
                String::from_utf8_lossy(&key),
                ctx.flags()
                    .bits(),
                ptr::from_ref(ctx.state()).addr() == SHARED_STATE.load(Ordering::SeqCst),
            ));
            current.set_index(Some(7));
            ctx.state
                .current
                .set(current);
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
        fn spawn_nested(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            record("q-spawn");
            let core = io.core();
            let client_key = core
                .command_queues()
                .item(item)
                .client_key();
            record(format!(
                "running is self {}",
                core.command_queues()
                    .running(client_key)
                    == Some(item)
            ));
            let list = command_list(core, &[&[&Q_B1, &Q_B2]]);
            let state = Rc::new(QueueState::new(core, None, None, QueueStateFlags::NO_HOOKS));
            let last = CommandQueues::new(core).insert_after(item, cmdq_get_command(list, Some(state)));
            record(format!("insert_after returned {}", item_label(core, last)));
            CommandQueues::new(core).insert_after(last, recorded(c"q-d"));
            let appended = CommandQueues::new(core).append(client_key, recorded(c"q-c"));
            record(format!("append returned {}", item_label(core, appended)));
            CommandQueues::new(core).insert_after(item, recorded(c"q-e"));
            Ok(CmdFlow::Normal)
        }

        fn recorded(label: &'static CStr) -> QueueItemBatch {
            QueueItemBatch::callback(label.to_bytes(), move |item, io| record_callback(item, label, io))
        }

        /// A shared list with one group per slice.
        fn command_list(core: &CoreState, groups: &[&[&'static CommandEntry]]) -> Rc<CmdList> {
            let mut list = crate::command::cmd::CmdList::new(core);
            for group in groups {
                list.start_group(core);
                for &entry in *group {
                    list.append(Command::new(entry, Default::default(), None, 0, Default::default()));
                }
            }
            Rc::new(list)
        }

        fn queue_list(
            core: &CoreState,
            client: Option<ClientKey>,
            groups: &[&[&'static CommandEntry]],
            state: Rc<QueueState>,
        ) {
            let list = command_list(core, groups);
            CommandQueues::new(core).append(client, cmdq_get_command(list, Some(state)));
        }

        /// Given nested insertions and a waiting command, when drained and continued, then the queue keeps
        /// the order the queue runs items in, how waiting, stopping and a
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
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = RoleDriver::start(owner).unwrap();
                core.set_socket_path(
                    b"/nonexistent/soma-cmdq-order"
                        .as_slice()
                        .into(),
                );
                let client = test_client(core);
                let other = test_client(core);
                let queues = CommandQueues::new(core);
                let no_hooks = || Rc::new(QueueState::new(core, None, None, QueueStateFlags::NO_HOOKS));
                let mut next = |client: Option<ClientKey>| {
                    let ran = cmdq_next(client, &mut driver.io_context());
                    record(format!("next -> {ran}"));
                };

                // Nested insertion around the running item.
                queues.append(Some(client), QueueItemBatch::callback(b"q-spawn", spawn_nested));
                let appended = queues.append(Some(client), recorded(c"q-x"));
                record(format!("append returned {}", item_label(core, appended)));
                next(Some(client));

                // A failure drops the rest of its group only.
                queue_list(core, Some(client), &[&[&Q_OK1, &Q_FAIL, &Q_OK2], &[&Q_OK3]], no_hooks());
                next(Some(client));

                // A waiting item holds the queue until it is continued.
                let waiting = QueueItemBatch::callback(b"q-wait", record_and_wait);
                let waiting_id = super::batch_id(&waiting);
                queues.append(Some(client), waiting);
                queues.append(Some(client), recorded(c"q-after-wait"));
                next(Some(client));
                record(format!(
                    "running while waiting {}",
                    core.command_queues()
                        .running(Some(client))
                        .is_some()
                ));
                next(Some(client));
                queues.continue_item(waiting_id);
                next(Some(client));

                // Stop lets the queue go on.
                queue_list(core, Some(client), &[&[&Q_STOP, &Q_AFTER_STOP]], no_hooks());
                next(Some(client));

                // One state for every item of a list, outliving the queueing scope.
                let event = KeyEvent {
                    key: Key::from_char('x'),
                    ..KeyEvent::default()
                };
                let state = Rc::new(QueueState::new(core, None, Some(&event), QueueStateFlags::NO_HOOKS));
                state.add_format(b"queue_shared", |value| value.bytes(b"yes"));
                SHARED_STATE.store(Rc::as_ptr(&state).addr(), Ordering::SeqCst);
                queue_list(core, Some(client), &[&[&Q_STATE_FIRST], &[&Q_STATE_SECOND]], state);
                next(Some(client));

                // Each client, and the global queue, runs on its own.
                queues.append(Some(other), recorded(c"q-other"));
                queues.append(Some(client), recorded(c"q-mine"));
                queues.append(None, recorded(c"q-global"));
                let pins = || {
                    core.with_registry(|registry| {
                        (
                            registry
                                .client_pins(client)
                                .unwrap(),
                            registry
                                .client_pins(other)
                                .unwrap(),
                        )
                    })
                };
                let (client_pins, other_pins) = pins();
                record(format!("references {client_pins} {other_pins}"));
                next(Some(other));
                next(Some(client));
                next(None);
                let (client_pins, other_pins) = pins();
                record(format!("references {client_pins} {other_pins}"));
                free_test_client(core, other);
                free_test_client(core, client);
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
                "q-state-first: idx None key x flags 0x4 same-state true command q-state-first shared yes",
                "q-state-second: idx Some(7) key x flags 0x4 same-state true command q-state-second shared yes",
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
            let core = crate::app::core::test_support::test_core();
            let client = test_client(&core);
            CommandQueues::new(&core).append(Some(client), recorded(c"q-pending"));
            core.with_command_state(|state| state.remove_client_queue(client));
            println!("{PENDING_FREE_SURVIVED}");
        }
    }

    mod add_format_tests {
        use super::super::*;
        use crate::format::{FormatFlags, FormatTag};
        fn stored_value(state: &QueueState, key: &[u8]) -> Option<Vec<u8>> {
            state
                .formats
                .borrow()
                .iter()
                .find_map(|(stored_key, value)| (stored_key.as_slice() == key).then(|| value.to_vec()))
        }

        /// Given empty formats, when a value is built, then the state stays unborrowed until insertion.
        #[test]
        fn cmdq_add_format_builds_the_value_before_borrowing_the_state() {
            // Given
            let state = Rc::new(QueueState::default());
            assert!(
                state
                    .formats
                    .borrow()
                    .is_empty()
            );
            // When
            state.add_format(b"cmdq_add_format_test_key", |value| {
                assert!(
                    state
                        .formats
                        .borrow()
                        .is_empty(),
                    "the state must not be borrowed or changed until the value is built",
                );
                value.bytes(b"payload");
            });
            // Then
            assert_eq!(stored_value(&state, b"cmdq_add_format_test_key"), Some(b"payload".to_vec()),);
        }

        /// Given raw bytes and embedded NULs, when formats are added, then bytes before the first NUL are kept.
        #[test]
        fn cmdq_add_format_keeps_raw_bytes_and_stops_at_the_first_nul() {
            // Given
            let state = Rc::new(QueueState::default());
            // When
            state.add_format(b"cmdq_add_format_raw", |value| value.bytes(b"raw \xff\xfe"));
            state.add_format(b"cmdq_add_format_nul", |value| value.bytes(b"visible\0hidden"));
            // Then
            assert_eq!(stored_value(&state, b"cmdq_add_format_raw"), Some(b"raw \xff\xfe".to_vec()),);
            assert_eq!(stored_value(&state, b"cmdq_add_format_nul"), Some(b"visible".to_vec()),);
        }

        /// Given two format keys, when one is added again, then its value changes without duplicating the key.
        #[test]
        fn later_format_entries_replace_matching_keys() {
            // Given
            let state = Rc::new(QueueState::default());
            state.add_format(b"cmdq_add_format_first", |value| value.bytes(b"one"));
            state.add_format(b"cmdq_add_format_second", |value| value.bytes(b"two"));
            // When
            state.add_format(b"cmdq_add_format_first", |value| value.bytes(b"updated"));
            // Then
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

        #[test]
        fn adding_a_tree_copies_resolved_values_and_overrides_existing_entries() {
            let core = crate::app::core::test_support::test_core();
            let state = Rc::new(QueueState::default());
            state.add_format(b"shared", |value| value.bytes(b"old"));
            let mut source = FormatTree::new_no_jobs(&core, None, None, FormatTag::None, FormatFlags::empty());
            source.add(b"other", |value| value.bytes(b"copied"));
            source.add(b"shared", |value| value.bytes(b"new"));

            state.add_formats(&source);

            assert_eq!(stored_value(&state, b"other"), Some(b"copied".to_vec()));
            assert_eq!(stored_value(&state, b"shared"), Some(b"new".to_vec()));
        }
    }

    mod insert_hook_tests {
        use super::super::*;
        use crate::command::arguments::Args;
        use crate::events::{Events, Notification};
        use std::cell::Cell;

        fn hook_item(core: &CoreState, flags: QueueStateFlags) -> QueueItemId {
            // The hook only reads the arguments; any real entry will do.
            let entry = &crate::command::cmd_new_session::CMD_NEW_SESSION_ENTRY;
            let mut list = CmdList::new(core);
            list.append(Command::new(entry, Args::default(), None, 0, Default::default()));
            let state = Rc::new(QueueState::new(core, None, None, flags));
            let item = cmdq_get_command(Rc::new(list), Some(state));
            CommandQueues::new(core).append(None, item)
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

        fn capture_name(notification: &Notification, captured: &RefCell<Vec<Vec<u8>>>) {
            captured
                .borrow_mut()
                .push(
                    notification
                        .name()
                        .to_vec(),
                );
        }

        #[test]
        fn cmdq_insert_hook_skips_the_name_when_hooks_are_disabled() {
            let core = crate::app::core::test_support::test_core();
            let built = Cell::new(false);
            let item = hook_item(&core, QueueStateFlags::NO_HOOKS);
            CommandQueues::new(&core)
                .item(item)
                .insert_hook(None, |name| {
                    built.set(true);
                    name.bytes(b"command-error");
                });
            free_hook_item(&core, item);
            assert!(!built.get(), "NO_HOOKS must return before the name is built",);
        }

        #[test]
        fn cmdq_insert_hook_fires_raw_and_dynamic_names() {
            let core = crate::app::core::test_support::test_core();
            let captured = Rc::new(RefCell::new(Vec::new()));
            let item = hook_item(&core, QueueStateFlags::empty());
            let raw_capture = Rc::clone(&captured);
            let dynamic_capture = Rc::clone(&captured);
            let truncated_capture = Rc::clone(&captured);
            let raw = Events::new(&core)
                .add_sink(b"cmdq-hook-\xff", move |notification| capture_name(notification, &raw_capture));
            let dynamic = Events::new(&core).add_sink(b"after-new-session", move |notification| {
                capture_name(notification, &dynamic_capture)
            });
            let truncated = Events::new(&core)
                .add_sink(b"visible", move |notification| capture_name(notification, &truncated_capture));

            CommandQueues::new(&core)
                .item(item)
                .insert_hook(None, |name| name.bytes(b"cmdq-hook-\xff"));
            let entry_name = b"new-session\0";
            CommandQueues::new(&core)
                .item(item)
                .insert_hook(None, |name| {
                    name.bytes(b"after-");
                    name.bytes(c_string_bytes(entry_name));
                });
            CommandQueues::new(&core)
                .item(item)
                .insert_hook(None, |name| name.bytes(b"visible\0hidden"));

            Events::new(&core).remove_sink(raw);
            Events::new(&core).remove_sink(dynamic);
            Events::new(&core).remove_sink(truncated);
            free_hook_item(&core, item);
            assert_eq!(
                *captured.borrow(),
                vec![b"cmdq-hook-\xff".to_vec(), b"after-new-session".to_vec(), b"visible".to_vec(),],
            );
        }

        /// Given a long hook name, when fired, then its matching sink receives the complete name.
        #[test]
        fn long_hook_names_reach_their_matching_sink() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let text = vec![b'x'; 6193];
            let fired = Rc::new(Cell::new(false));
            let captured = Rc::clone(&fired);
            let expected = text.clone();
            let sink = Events::new(&core).add_sink(&text, move |notification| {
                captured.set(notification.name() == expected);
            });
            let item = hook_item(&core, QueueStateFlags::empty());
            // When
            CommandQueues::new(&core)
                .item(item)
                .insert_hook(None, |name| name.bytes(&text));
            Events::new(&core).remove_sink(sink);
            free_hook_item(&core, item);
            // Then
            assert!(fired.get(), "the long hook name did not reach its sink");
        }
    }

    mod print_paths {
        //! Isolate logging to observe composed and copied messages at the print sink.

        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server_actions::ServerActions;
        use crate::command::cmd_queue::{QueueItemBatch, QueueOwner, cmdq_empty_command};
        use crate::command::command_queues::CommandQueues;

        const MESSAGE_SIZE: usize = 6151;

        /// Leading text of every payload, so the log line the sink would have produced
        /// is recognisable.
        const MARKER: &str = "print-path-marker";

        const CHILD_ENV: &str = "SOMA_CMDQ_PRINT_CHILD";
        const COMPOSED_CHILD: &str = "command::cmd_queue::tests::print_paths::composed_message_child";
        const COPIED_CHILD: &str = "command::cmd_queue::tests::print_paths::copied_message_child";

        /// Given long composed and copied messages, when printed, then both reach the sink.
        #[test]
        fn both_print_paths_reach_the_sink() {
            for (case, child) in [("composed", COMPOSED_CHILD), ("copied", COPIED_CHILD)] {
                let run_root = new_run_root(&format!("control-{case}"));

                let output = run_child(&run_root, child);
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

        fn new_run_root(case: &str) -> PathBuf {
            let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("print-paths-{case}-{}", std::process::id()));
            std::fs::create_dir_all(&run_root).expect("failed to create print failure test directory");
            run_root
        }

        fn run_child(run_root: &Path, child_test: &str) -> Output {
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let mut child = Command::new("/usr/bin/timeout");
            child
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, "1")
                .env("LC_ALL", "C")
                .current_dir(run_root);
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
                        .is_some_and(|name| name.starts_with("tmux-print-paths-"))
                })
                .map(|path| std::fs::read_to_string(path).expect("failed to read print failure log"))
                .unwrap_or_default()
        }

        /// Gives the child somewhere to write, since `fatal` and the sink's own log line
        /// both go to the log file rather than to a standard stream.
        fn open_child_log() {
            log_add_level();
            log_open(b"print-paths");
        }

        /// Builds a payload of `length` bytes that starts with [`MARKER`].
        fn payload(length: usize) -> Vec<u8> {
            let mut bytes = Vec::with_capacity(length);
            bytes.extend_from_slice(MARKER.as_bytes());
            bytes.resize(length, b'x');
            bytes
        }

        #[test]
        fn composed_message_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            let message = payload(MESSAGE_SIZE);
            // A global queue item has no client, which keeps the case to the print path.
            let core = crate::app::core::test_support::test_core();
            let commands = core.command_state();
            let batch = QueueItemBatch::callback(b"print-paths", cmdq_empty_command);
            let item = CommandQueues::new(&core).append(None, batch);
            CommandQueues::new(&core)
                .item(item)
                .print_fmt(|writer| {
                    writer.bytes(&message);
                    write!(writer, " [{MESSAGE_SIZE}]");
                });
            let removed = commands.with_queue(QueueOwner::Global, |queue| {
                queue
                    .items
                    .pop_front()
            });
            assert_eq!(removed, Some(item));
            drop(commands.remove_item(item));
        }

        #[test]
        fn copied_message_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            // A null client keeps the case to the copy itself.
            let message = payload(MESSAGE_SIZE - 1);
            let core = crate::app::core::CoreState::new();
            ServerActions::new(&core).print_client(None, true, &message);
        }
    }
}
