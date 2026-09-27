use crate::app::file::file_error_fmt;
use crate::app::server::server_add_message;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{server_client_print, server_client_unref};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{
    FindFlags, cmd_find_clear_state, cmd_find_client, cmd_find_copy_state, cmd_find_from_client,
    cmd_find_valid_state,
};
use crate::config::cfg::{cfg_add_cause, cfg_finished};
use crate::config::key_string::Key;
use crate::control::{control_write_fmt, control_write_guard};
use crate::events::events_fire;
use crate::events::payload::{event_payload_create, event_payload_set_target};
use bstr::{BStr, BString};
use nix::errno::Errno;
use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::ptr;
use std::rc::Rc;

use crate::app::log::{LogBytes, log_get_level};
use crate::platform::bytes::{
    ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes, try_build_c_string,
};
use crate::platform::libc_bindings::{free, getpwuid, getuid, time, toupper};
use crate::process::proc::proc_get_peer_uid;
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::utf8::utf8_sanitize;

use crate::command::arguments::Args;
use crate::command::arguments::args_print;
use crate::command::cmd::{
    CmdEntryFlags, CmdError, CmdFlow, CmdList, CmdResult, Command, cmd_get_args, cmd_get_entry, cmd_get_group,
    cmd_print,
};
pub use crate::command::cmd::{cmd, cmd_list};
use crate::command::cmd_find::cmd_find_target;
pub use crate::format::format_tree;
use crate::format::{format_create_no_jobs, format_free};
pub use crate::mux::session::session;
use crate::ui::status::status_message_set;

macro_rules! borrowed_c_str {
    ($pointer:expr $(,)?) => {
        CStr::from_ptr($pointer)
    };
}

pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;
/// One entry of a command queue: a command from a parsed list, or a callback,
/// with the clients and target state it runs with.
///
/// Items are handed around as the pointer `Box::into_raw` gave. A batch that
/// is not queued yet (see [`cmdq_get_command`]) is owned through its first
/// item and the `batch_next` links; [`cmdq_append`] and [`cmdq_insert_after`]
/// move each item into its queue, which drops it once it has run or been
/// cancelled. Handlers and callbacks may keep the pointer only while the item
/// is still queued, typically while it waits.
pub struct QueueItem {
    /// `[<name>/<address>]`, as the log shows it.
    name: CString,
    /// The queue holding the item; null until it is queued.
    queue: *mut CommandQueue,
    /// The next item of a batch that is not queued yet. Queued items keep no
    /// link: C left stale ones there that nothing read.
    batch_next: *mut QueueItem,
    /// The client whose queue holds the item, counted while it is queued.
    client: *mut client,
    target_client: *mut client,
    kind: QueueItemKind,
    /// The command list group; 0 for callbacks, which belong to none.
    group: u32,
    number: u32,
    time: i64,
    lifecycle: ItemLifecycle,
    /// Set while a lifecycle operation finishes the command later (see
    /// [`cmdq_defer_completion`]).
    deferred_completion: Option<DeferredCompletion>,
    state: Rc<QueueState>,
    source: cmd_find_state,
    target: cmd_find_state,
}

/// The C name, kept until the handler signatures are renamed.
pub type cmdq_item = QueueItem;

/// What an item runs.
enum QueueItemKind {
    /// Command `index` of `list`; the item's share keeps the command alive.
    Command {
        list: Rc<CmdList>,
        index: usize,
    },
    Callback(
        Option<Box<dyn for<'a> FnOnce(*mut cmdq_item, &mut crate::app::driver::IoContext<'a>) -> CmdResult>>,
    ),
}

/// Where an item is in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemLifecycle {
    /// Not run yet.
    Pending,
    /// Run; the queue drops it when it next reaches it.
    Fired,
    /// Run and returned [`CmdFlow::Wait`]: it holds its queue until
    /// [`cmdq_continue`].
    Waiting,
}

/// A command whose lifecycle operation completes it later, and the client it
/// ran for, counted until then (null when it had none).
struct DeferredCompletion {
    client: *mut client,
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
    unsafe fn allocate(
        name: *const ::core::ffi::c_char,
        kind: QueueItemKind,
        group: u32,
        state: Rc<QueueState>,
    ) -> *mut QueueItem {
        let item = Box::into_raw(Box::new(QueueItem {
            name: CString::default(),
            queue: ptr::null_mut(),
            batch_next: ptr::null_mut(),
            client: ptr::null_mut(),
            target_client: ptr::null_mut(),
            kind,
            group,
            number: 0,
            time: 0,
            lifecycle: ItemLifecycle::Pending,
            deferred_completion: None,
            state,
            source: cmd_find_state::default(),
            target: cmd_find_state::default(),
        }));
        (*item).name = build_c_string_or_fatal(|text| {
            text.bytes(b"[");
            text.bytes(borrowed_c_str!(name).to_bytes());
            write!(text, "/{item:p}]");
        });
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

    /// tmux's `CMDQ_FIRED`/`CMDQ_WAITING`/`CMDQ_COMPLETION_PENDING` bits and
    /// item type number, which the `-v` log still prints.
    fn log_flags(&self) -> (i32, i32) {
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
        let kind = match self.kind {
            QueueItemKind::Command {
                ..
            } => 0,
            QueueItemKind::Callback(_) => 1,
        };
        (kind, lifecycle | completion)
    }
}

impl Drop for QueueItem {
    fn drop(&mut self) {
        // Released in C's order: the deferred completion's client, then the
        // queue's; the list and state shares go with the fields.
        self.deferred_completion = None;
        if !self
            .client
            .is_null()
        {
            // SAFETY: a queued item holds a counted reference to its client.
            unsafe { server_client_unref(self.client) };
        }
    }
}

/// A client's command queue, or the global one: items run front to back.
pub struct CommandQueue {
    /// The item `cmdq_next` is running or waiting on; null otherwise.
    current: *mut QueueItem,
    /// Each item is the pointer `Box::into_raw` gave, owned by the queue.
    items: VecDeque<*mut QueueItem>,
}

/// The C name, kept until the client's queue field is converted.
pub type cmdq_list = CommandQueue;

impl CommandQueue {
    fn new() -> Self {
        CommandQueue {
            current: ptr::null_mut(),
            items: VecDeque::new(),
        }
    }

    /// Where a queued item is. Its `queue` names this queue, so it is here.
    fn position(&self, item: *mut QueueItem) -> usize {
        self.items
            .iter()
            .position(|&queued| queued == item)
            .expect("queued item missing from its queue")
    }

    /// Takes `item` out of the queue and drops it.
    unsafe fn remove(&mut self, item: *mut QueueItem) {
        let position = self.position(item);
        self.items
            .remove(position);
        drop(Box::from_raw(item));
    }
}

/// What the items made from one command list share: the state flags, formats
/// added for them, the key event that queued them, and the current target,
/// which a command may move for the ones after it.
///
/// Items hold an `Rc`; callers outside the queue hold it as the pointer
/// `Rc::into_raw` gave, one strong count each (see [`cmdq_new_state`] and
/// [`cmdq_free_state`]). The accessors hand out pointers into the cells, which
/// is why the shared parts are cells.
pub struct QueueState {
    flags: QueueStateFlags,
    formats: Cell<*mut format_tree>,
    event: UnsafeCell<key_event>,
    current: UnsafeCell<cmd_find_state>,
}

/// The C name, kept until the handler signatures are renamed.
pub type cmdq_state = QueueState;

impl QueueState {
    /// A copy of `event` (no key when null) and of `current` when it is a
    /// valid target; otherwise the current target is cleared.
    unsafe fn new(current: *const cmd_find_state, event: *mut key_event, flags: QueueStateFlags) -> Self {
        let event = if event.is_null() {
            key_event {
                client: ptr::null_mut(),
                key: Key::NONE,
                m: MouseEvent::default(),
                buf: ptr::null_mut(),
                len: 0,
            }
        } else {
            *event
        };
        let mut state = QueueState {
            flags,
            formats: Cell::new(ptr::null_mut()),
            event: UnsafeCell::new(event),
            current: UnsafeCell::new(cmd_find_state::default()),
        };
        let own_current = state
            .current
            .get_mut();
        match current.as_ref() {
            Some(current) if cmd_find_valid_state(current) != 0 => cmd_find_copy_state(own_current, current),
            _ => cmd_find_clear_state(own_current, FindFlags::empty()),
        }
        state
    }
}

impl Drop for QueueState {
    fn drop(&mut self) {
        let formats = self
            .formats
            .get();
        if !formats.is_null() {
            // SAFETY: the tree was created for this state and only it owns it.
            unsafe { format_free(formats) };
        }
    }
}

/// A new share of the state behind a borrowed handle.
unsafe fn state_from_handle(state: *mut cmdq_state) -> Rc<QueueState> {
    Rc::increment_strong_count(state);
    Rc::from_raw(state)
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

pub const CLIENT_CONTROL: i32 = 0x2000;
pub const CLIENT_UTF8: i32 = 0x10000;
pub const FORMAT_NONE: i32 = 0;
/// How the log names `c`'s queue: `<name>`, `<address>` for a client without
/// a name yet, or `<global>`.
unsafe fn cmdq_name(c: *mut client) -> Vec<u8> {
    if c.is_null() {
        return b"<global>".to_vec();
    }
    let mut name = b"<".to_vec();
    if (*c)
        .name
        .is_null()
    {
        name.extend_from_slice(format!("{c:p}").as_bytes());
    } else {
        name.extend_from_slice(borrowed_c_str!((*c).name).to_bytes());
    }
    name.push(b'>');
    // C formatted this into a 256-byte buffer with `xsnprintf`, which ends
    // the server when the name does not fit.
    if name.len() >= 256 {
        crate::fatalx!("xsnprintf: overflow");
    }
    name
}
unsafe fn cmdq_get(c: *mut client) -> *mut cmdq_list {
    // Mutable global state until it becomes a field of the server state.
    static mut global_queue: *mut cmdq_list = ptr::null_mut();
    if c.is_null() {
        if global_queue.is_null() {
            global_queue = cmdq_new();
        }
        return global_queue;
    }
    (*c).queue
}
/// A new empty queue, owned through the returned pointer until [`cmdq_free`].
pub fn cmdq_new() -> *mut cmdq_list {
    Box::into_raw(Box::new(CommandQueue::new()))
}
/// Frees an empty queue; one still holding items is a fatal error, as in C.
pub unsafe fn cmdq_free(queue: *mut cmdq_list) {
    if !(*queue)
        .items
        .is_empty()
    {
        crate::fatalx!("queue not empty");
    }
    drop(Box::from_raw(queue));
}
pub unsafe fn cmdq_get_name(item: *mut cmdq_item) -> *const ::core::ffi::c_char {
    (*item)
        .name
        .as_ptr()
}
/// The item's command, null for a callback. Nothing writes through it.
pub unsafe fn cmdq_get_cmd(item: *mut cmdq_item) -> *mut cmd {
    (*item)
        .command()
        .map_or(ptr::null_mut(), |command| (&raw const *command).cast_mut())
}
pub unsafe fn cmdq_get_client(item: *mut cmdq_item) -> *mut client {
    (*item).client
}
pub unsafe fn cmdq_get_target_client(item: *mut cmdq_item) -> *mut client {
    (*item).target_client
}
/// A borrowed handle to the item's state, for [`cmdq_get_command`] and
/// [`cmdq_copy_state`].
pub unsafe fn cmdq_get_state(item: *mut cmdq_item) -> *mut cmdq_state {
    Rc::as_ptr(&(*item).state).cast_mut()
}
/// The target the item's command runs against. The queue resolves it before
/// the command runs and leaves it alone while it runs, so readers share it.
pub unsafe fn cmdq_get_target<'a>(item: *mut cmdq_item) -> &'a cmd_find_state {
    // SAFETY: the item outlives its command's run and nothing writes its
    // target during that run.
    &(*item).target
}
/// The source the item's command runs against; shared as the target is.
pub unsafe fn cmdq_get_source<'a>(item: *mut cmdq_item) -> &'a cmd_find_state {
    // SAFETY: as for `cmdq_get_target`.
    &(*item).source
}
pub unsafe fn cmdq_get_event(item: *mut cmdq_item) -> *mut key_event {
    (*cmdq_get_state(item))
        .event
        .get()
}
pub unsafe fn cmdq_get_current(item: *mut cmdq_item) -> *mut cmd_find_state {
    (*cmdq_get_state(item))
        .current
        .get()
}
pub unsafe fn cmdq_get_flags(item: *mut cmdq_item) -> QueueStateFlags {
    (*cmdq_get_state(item)).flags
}
/// A handle to a new state, owning one count until [`cmdq_free_state`].
pub unsafe fn cmdq_new_state(
    current: *const cmd_find_state,
    event: *mut key_event,
    flags: QueueStateFlags,
) -> *mut cmdq_state {
    Rc::into_raw(Rc::new(QueueState::new(current, event, flags))).cast_mut()
}
/// A handle to a new state with `state`'s event and flags, and `current`, or
/// `state`'s current target when that is null.
pub unsafe fn cmdq_copy_state(state: *mut cmdq_state, current: *const cmd_find_state) -> *mut cmdq_state {
    let current = if current.is_null() {
        (*state)
            .current
            .get()
            .cast_const()
    } else {
        current
    };
    cmdq_new_state(
        current,
        (*state)
            .event
            .get(),
        (*state).flags,
    )
}
/// Gives back the count one handle owns, freeing the state with the last one.
pub unsafe fn cmdq_free_state(state: *mut cmdq_state) {
    Rc::decrement_strong_count(state);
}
/// Adds one format value to the command queue state.
///
/// The value is assembled in full before the state's tree is created, the way
/// `xvasprintf` produced it before `format_create`. A refused allocation is
/// fatal under that same diagnostic, and the abandoned value never reaches the
/// tree. Ownership of the finished string is transferred into the tree, so
/// there is no second copy and no C `free`.
pub(crate) unsafe fn cmdq_add_format(
    state: *mut cmdq_state,
    key: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = match try_build_bytes(build) {
        Ok(value) => BString::from(c_string_bytes(&value)),
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    let tree = &mut *cmdq_state_formats(state);
    tree.add_owned(borrowed_c_str!(key).to_bytes(), value);
}
pub unsafe fn cmdq_add_formats(state: *mut cmdq_state, ft: *mut format_tree) {
    let tree = &mut *cmdq_state_formats(state);
    tree.merge(&*ft);
}
/// The state's format tree, created on first use.
unsafe fn cmdq_state_formats(state: *mut cmdq_state) -> *mut format_tree {
    if (*state)
        .formats
        .get()
        .is_null()
    {
        (*state)
            .formats
            .set(format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), FORMAT_NONE, 0));
    }
    (*state)
        .formats
        .get()
}
pub unsafe fn cmdq_merge_formats(item: *mut cmdq_item, ft: *mut format_tree) {
    let tree = &mut *ft;
    if let Some(command) = (*item).command() {
        let entry = cmd_get_entry((&raw const *command).cast_mut());
        let name = (*entry)
            .name
            .to_bytes();
        tree.add(b"command", |value| value.bytes(name));
    }
    let formats = (*cmdq_get_state(item))
        .formats
        .get();
    if !formats.is_null() {
        tree.merge(&*formats);
    }
}
/// Queues the batch starting at `item` at the end of `c`'s queue (the global
/// one for null) and returns its last item.
pub unsafe fn cmdq_append(c: *mut client, mut item: *mut cmdq_item) -> *mut cmdq_item {
    let queue = cmdq_get(c);
    loop {
        let next = (*item).batch_next;
        (*item).batch_next = ptr::null_mut();
        if !c.is_null() {
            (*c).references += 1;
        }
        (*item).client = c;
        (*item).queue = queue;
        (*queue)
            .items
            .push_back(item);
        let queue_name = cmdq_name(c);
        crate::log_debug!(
            "cmdq_append {}: {}",
            LogBytes(&queue_name),
            LogBytes(
                (*item)
                    .name
                    .as_bytes()
            ),
        );
        if next.is_null() {
            return item;
        }
        item = next;
    }
}
/// Queues the batch starting at `item` right after `after`, in `after`'s
/// queue and for its client, and returns its last item, after which a caller
/// queues whatever should follow the batch.
pub unsafe fn cmdq_insert_after(mut after: *mut cmdq_item, mut item: *mut cmdq_item) -> *mut cmdq_item {
    let c = (*after).client;
    let queue = (*after).queue;
    let mut position = (*queue).position(after);
    loop {
        let next = (*item).batch_next;
        (*item).batch_next = ptr::null_mut();
        if !c.is_null() {
            (*c).references += 1;
        }
        (*item).client = c;
        (*item).queue = queue;
        position += 1;
        (*queue)
            .items
            .insert(position, item);
        let queue_name = cmdq_name(c);
        crate::log_debug!(
            "cmdq_insert_after {}: {} after {}",
            LogBytes(&queue_name),
            LogBytes(
                (*item)
                    .name
                    .as_bytes()
            ),
            LogBytes(
                (*after)
                    .name
                    .as_bytes()
            ),
        );
        after = item;
        if next.is_null() {
            return after;
        }
        item = next;
    }
}
/// Fires a command hook under a built event name.
///
/// A queue marked [`QueueStateFlags::NO_HOOKS`] returns before the name is built, the
/// way the C function returned before `xvasprintf`. The name is assembled in
/// full first; a refused allocation is fatal under that same diagnostic. The
/// owned C string is borrowed for the synchronous [`events_fire`] and dropped
/// afterwards, so there is no C `free` and no second copy.
pub(crate) unsafe fn cmdq_insert_hook(
    _s: *mut session,
    item: *mut cmdq_item,
    current: Option<&cmd_find_state>,
    build: impl FnOnce(&mut ByteWriter),
) {
    if cmdq_get_flags(item).contains(QueueStateFlags::NO_HOOKS) {
        return;
    }
    let name = build_c_string_or_fatal(build);
    let args: *mut Args = cmd_get_args(cmdq_get_cmd(item));
    let payload = event_payload_create();
    if let Some(current) = current {
        event_payload_set_target(payload, current);
    }
    {
        let payload_ref = &mut *payload;
        payload_ref.set_pointer(b"_cmdq_item", item, None);
        let printed_arguments = args_print(args);
        payload_ref.set(b"arguments", borrowed_c_str!(printed_arguments).to_bytes());
        free(printed_arguments.cast());
        let arguments = &*args;

        // Each argument and flag value under its own key: `argument_<n>`,
        // `flag_<letter>` and `flag_<letter>_<n>`.
        for index in 0..arguments.count() {
            let key = format!("argument_{index}");
            let value = arguments
                .string(index)
                .expect("argument index is in range");
            payload_ref.set(key.as_bytes(), value);
        }
        for flag in arguments.flags() {
            let flag_key = [b"flag_".as_slice(), &[flag]].concat();
            // A flag without a value is reported as present, not as empty.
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
    events_fire(name.as_ptr(), payload);
}
/// Lets a waiting item's queue go on: the next `cmdq_next` drops it and runs
/// what follows. An item that is not waiting is left as it is.
pub unsafe fn cmdq_continue(item: *mut cmdq_item) {
    if (*item).lifecycle == ItemLifecycle::Waiting {
        (*item).lifecycle = ItemLifecycle::Fired;
    }
}
/// Defers command completion effects until [`cmdq_complete_pending`] is called.
///
/// The queue continues to own `item`. A caller that receives `true` must return
/// [`CmdFlow::Wait`] and complete every success, failure, and cancellation path
/// exactly once before discarding its borrowed item pointer.
///
/// # Safety
/// `item` must be the live command item currently executing in `cmdq_next`.
pub(crate) unsafe fn cmdq_defer_completion(item: *mut cmdq_item) -> bool {
    let item_ref = &mut *item;
    let command = item_ref.command();
    if command.is_none()
        || item_ref
            .queue
            .is_null()
    {
        return false;
    }
    let queue = &*item_ref.queue;
    let already_deferred = item_ref
        .deferred_completion
        .is_some();
    if queue.current != item || item_ref.lifecycle != ItemLifecycle::Pending || already_deferred {
        return false;
    }

    let client = item_ref.client;
    if !client.is_null() {
        (*client).references += 1;
    }
    item_ref.deferred_completion = Some(DeferredCompletion {
        client,
    });
    true
}
/// Cancels the items after `item` in its command list group.
unsafe fn cmdq_remove_group(item: *mut cmdq_item) {
    let group = (*item).group;
    if group == 0 {
        return;
    }
    let queue = (*item).queue;
    let mut index = (*queue).position(item) + 1;
    while let Some(&later) = (*queue)
        .items
        .get(index)
    {
        if (*later).group == group {
            (*queue)
                .items
                .remove(index);
            drop(Box::from_raw(later));
        } else {
            index += 1;
        }
    }
}
fn cmdq_empty_command(_item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    Ok(CmdFlow::Normal)
}
/// An unqueued batch with one item per command of the list behind the
/// borrowed `cmdlist` handle, sharing `state` (a new one when null); an empty
/// list gives a single callback that does nothing.
pub unsafe fn cmdq_get_command(cmdlist: *mut cmd_list, state: *mut cmdq_state) -> *mut cmdq_item {
    if (*cmdlist)
        .commands()
        .is_empty()
    {
        return cmdq_get_callback1(c"cmdq_empty_command".as_ptr(), |item, io| cmdq_empty_command(item, io));
    }
    // The caller keeps its handles; each item takes a share of both.
    Rc::increment_strong_count(cmdlist);
    let list = Rc::from_raw(cmdlist);
    let state = if state.is_null() {
        Rc::new(QueueState::new(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::empty()))
    } else {
        state_from_handle(state)
    };

    let mut first: *mut cmdq_item = ptr::null_mut();
    let mut last: *mut cmdq_item = ptr::null_mut();
    for (index, command) in list
        .commands()
        .iter()
        .enumerate()
    {
        let command = (&raw const *command).cast_mut();
        let item = QueueItem::allocate(
            (*cmd_get_entry(command))
                .name
                .as_ptr(),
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
                (*item)
                    .name
                    .as_bytes()
            ),
            (*item).group,
        );
        if first.is_null() {
            first = item;
        } else {
            (*last).batch_next = item;
        }
        last = item;
    }
    first
}
/// Resolves the target an entry's `-s`/`-t` flag names into `state`, or the
/// target client's current state for an entry without that flag.
unsafe fn cmdq_find_flag(item: *mut cmdq_item, state: *mut cmd_find_state, flag: &cmd_entry_flag) -> CmdResult {
    // SAFETY: `state` is the item's source or target, which only this
    // resolution writes, and the lookup below never reaches it through the
    // item.
    let state = &mut *state;
    let Some(letter) = flag.flag else {
        cmd_find_from_client(state, (*item).target_client, FindFlags::empty());
        return Ok(CmdFlow::Normal);
    };
    let arguments = &*cmd_get_args(cmdq_get_cmd(item));
    let found = match arguments.get(letter) {
        Some(value) => cmd_find_target(
            state,
            item,
            build_c_string_or_fatal(|output| output.bytes(value)).as_ptr(),
            flag.r#type,
            flag.flags,
        ),
        None => cmd_find_target(state, item, ptr::null(), flag.r#type, flag.flags),
    };
    if found != 0 {
        cmd_find_clear_state(state, FindFlags::empty());
        return Err(CmdError);
    }
    Ok(CmdFlow::Normal)
}
/// Adds the command an item runs to the server message log, with its client,
/// the user running that client when it is not ours, and the key that ran it.
unsafe fn cmdq_add_message(item: *mut cmdq_item) {
    let c: *mut client = (*item).client;
    let key = (*cmdq_get_event(item)).key;
    let printed = cmd_print(cmdq_get_cmd(item));
    if c.is_null() {
        server_add_message(|message| {
            message.bytes(b"command: ");
            message.bytes(borrowed_c_str!(printed).to_bytes());
        });
    } else {
        // Another user's client is marked `[<user>]`, or `[unknown]` when
        // that uid has no name; (uid_t)-1 is a peer whose uid is unknown.
        let uid = proc_get_peer_uid((*c).peer);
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
        if !(*c)
            .session
            .is_null()
            && key != Key::NONE
        {
            let key = key.name(false);
            server_add_message(|message| {
                message.bytes(borrowed_c_str!((*c).name).to_bytes());
                message.bytes(user.as_bytes());
                message.bytes(b" key ");
                message.bytes(&key);
                message.bytes(b": ");
                message.bytes(borrowed_c_str!(printed).to_bytes());
            });
        } else {
            server_add_message(|message| {
                message.bytes(borrowed_c_str!((*c).name).to_bytes());
                message.bytes(user.as_bytes());
                message.bytes(b" command: ");
                message.bytes(borrowed_c_str!(printed).to_bytes());
            });
        }
    }
    free(printed.cast());
}
unsafe fn cmdq_finish_command(
    item: *mut cmdq_item,
    retval: CmdResult,
    completion_client: *mut client,
    use_stored_find_state: bool,
) {
    // SAFETY: the command has returned, so nothing else holds the item's
    // target or the queue's current state while the hooks are queued.
    let target = &(*item).target;
    let current = &*cmdq_get_current(item);
    let entry = cmd_get_entry(cmdq_get_cmd(item));
    let flags = cmdq_get_flags(item).contains(QueueStateFlags::CONTROL) as i32;
    let mut from_client = cmd_find_state::default();

    if retval.is_err() {
        let client_pointer = (*item).client;
        let client_has_session = client_pointer.is_null() || {
            let client = &*client_pointer;
            let session_pointer = client.session;
            !session_pointer.is_null()
        };
        let hook_target = if use_stored_find_state && cmd_find_valid_state(target) != 0 {
            Some(target)
        } else if use_stored_find_state && cmd_find_valid_state(current) != 0 {
            Some(current)
        } else if client_has_session
            && cmd_find_from_client(&mut from_client, client_pointer, FindFlags::empty()) == 0
        {
            Some(&from_client)
        } else {
            None
        };
        let session = match hook_target {
            Some(state) => state.session(),
            None => ptr::null_mut(),
        };
        cmdq_insert_hook(session, item, hook_target, |name| name.bytes(b"command-error"));
        cmdq_guard(item, c"error".as_ptr(), flags);
        return;
    }

    if (*entry)
        .flags
        .contains(CmdEntryFlags::AFTER_HOOK)
    {
        let saved = (*item).client;
        (*item).client = completion_client;
        let hook_target = if use_stored_find_state && cmd_find_valid_state(target) != 0 {
            Some(target)
        } else if use_stored_find_state && cmd_find_valid_state(current) != 0 {
            Some(current)
        } else if (completion_client.is_null()
            || !(*completion_client)
                .session
                .is_null())
            && cmd_find_from_client(&mut from_client, completion_client, FindFlags::empty()) == 0
        {
            Some(&from_client)
        } else {
            None
        };
        if let Some(hook_target) = hook_target {
            cmdq_insert_hook(hook_target.session(), item, Some(hook_target), |name| {
                name.bytes(b"after-");
                name.bytes(
                    (*entry)
                        .name
                        .to_bytes(),
                );
            });
        }
        (*item).client = saved;
    }
    cmdq_guard(item, c"end".as_ptr(), flags);
}
unsafe fn cmdq_fire_command(mut item: *mut cmdq_item, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    let queue_name = cmdq_name((*item).client);
    let mut cmd: *mut cmd = cmdq_get_cmd(item);
    let mut args: *mut Args = cmd_get_args(cmd);
    let mut entry: *const cmd_entry = cmd_get_entry(cmd);
    let mut tc: *mut client = ptr::null_mut();
    let mut saved: *mut client = (*item).client;
    let mut retval: CmdResult = Ok(CmdFlow::Normal);
    if cfg_finished != 0 {
        cmdq_add_message(item);
    }
    if log_get_level() > 1 {
        let printed = cmd_print(cmd);
        crate::log_debug!(
            "cmdq_fire_command {}: ({}) {}",
            LogBytes(&queue_name),
            (*item).group,
            LogBytes::new(borrowed_c_str!(printed).to_bytes()),
        );
        free(printed.cast());
    }
    let flags = cmdq_get_flags(item).contains(QueueStateFlags::CONTROL) as i32;
    cmdq_guard(item, c"begin".as_ptr(), flags);
    if (*item)
        .client
        .is_null()
    {
        (*item).client = cmd_find_client(item, ptr::null(), true);
    }
    let quiet = (*entry)
        .flags
        .contains(CmdEntryFlags::CLIENT_CAN_FAIL);
    let find_client = |target: Option<&BStr>| match target {
        Some(target) => {
            cmd_find_client(item, build_c_string_or_fatal(|output| output.bytes(target)).as_ptr(), quiet)
        }
        None => cmd_find_client(item, ptr::null(), quiet),
    };
    '_out: {
        if (*entry)
            .flags
            .contains(CmdEntryFlags::CLIENT_C_FLAG)
        {
            tc = find_client((&*args).get(b'c'));
            if tc.is_null() && !quiet {
                retval = Err(CmdError);
                break '_out;
            }
        } else if (*entry)
            .flags
            .contains(CmdEntryFlags::CLIENT_T_FLAG)
        {
            tc = find_client((&*args).get(b't'));
            if tc.is_null() && !quiet {
                retval = Err(CmdError);
                break '_out;
            }
        } else {
            tc = cmd_find_client(item, ptr::null(), true);
        }
        (*item).target_client = tc;
        retval = cmdq_find_flag(item, &raw mut (*item).source, &(*entry).source);
        if retval.is_ok() {
            retval = cmdq_find_flag(item, &raw mut (*item).target, &(*entry).target);
            if retval.is_ok() {
                retval = ((*entry).exec)(&*cmd, item, io);
            }
        }
    }
    let completion_client = (*item).client;
    (*item).client = saved;
    if retval == Ok(CmdFlow::Wait)
        && (*item)
            .deferred_completion
            .is_some()
    {
        return retval;
    }

    cmdq_finish_command(item, retval, completion_client, true);
    // A handler that deferred but finished anyway gives the completion up.
    (*item).deferred_completion = None;
    return retval;
}
/// Applies deferred command effects and makes the queue item runnable again.
///
/// This may be called from an I/O dispatch turn outside `cmdq_next`. It does
/// the normal queue drain itself, so `item` is no longer valid after a `true`
/// return. This also releases an item owned by a client that was lost while the
/// lifecycle operation was pending.
///
/// # Safety
/// `item` must still be the queue-owned waiting item previously accepted by
/// `cmdq_defer_completion`, and `io` must belong to the current role driver.
pub(crate) unsafe fn cmdq_complete_pending(
    item: *mut cmdq_item,
    retval: CmdResult,
    io: &mut crate::app::driver::IoContext<'_>,
) -> bool {
    if (*item)
        .command()
        .is_none()
        || retval == Ok(CmdFlow::Wait)
        || (*item).lifecycle != ItemLifecycle::Waiting
    {
        return false;
    }
    let Some(completion) = (*item)
        .deferred_completion
        .take()
    else {
        return false;
    };

    let queue_client = (*item).client;
    if !queue_client.is_null() {
        (*queue_client).references += 1;
    }
    // The source, target and inherited current state are borrowed model pointers.
    // A deferred lifecycle operation may have freed them, so resolve only from
    // the retained client instead of probing the stored pointers.
    cmdq_finish_command(item, retval, completion.client, false);
    if retval.is_err() {
        cmdq_remove_group(item);
    }
    drop(completion);
    cmdq_continue(item);
    cmdq_next(queue_client, io);
    io.request_core_turn();
    if !queue_client.is_null() {
        server_client_unref(queue_client);
    }
    true
}
/// An unqueued callback item that owns its captures and runs once.
pub unsafe fn cmdq_get_callback1<F>(name: *const ::core::ffi::c_char, callback: F) -> *mut cmdq_item
where
    F: for<'a> FnOnce(*mut cmdq_item, &mut crate::app::driver::IoContext<'a>) -> CmdResult + 'static,
{
    let state = QueueState::new(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::empty());
    QueueItem::allocate(name, QueueItemKind::Callback(Some(Box::new(callback))), 0, Rc::new(state))
}
/// Reports the error captured by [`cmdq_get_error`].
unsafe fn cmdq_error_callback(
    item: *mut cmdq_item,
    error: &CStr,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    cmdq_error_fmt(item, |message| message.bytes(error.to_bytes()));
    Ok(CmdFlow::Normal)
}
/// An unqueued callback that reports a copy of `error` for its client.
pub unsafe fn cmdq_get_error(error: *const ::core::ffi::c_char) -> *mut cmdq_item {
    let error = borrowed_c_str!(error).to_owned();
    cmdq_get_callback1(c"cmdq_error_callback".as_ptr(), move |item, io| cmdq_error_callback(item, &error, io))
}
/// Runs `c`'s queue (the global one for null) until it is empty or an item
/// waits, and returns how many items ran to the end.
pub unsafe fn cmdq_next(c: *mut client, io: &mut crate::app::driver::IoContext<'_>) -> u32 {
    let queue = cmdq_get(c);
    let queue_name = cmdq_name(c);
    let name = LogBytes(&queue_name);
    let mut items: u32 = 0;
    // Mutable global state until it becomes a field of the server state.
    static mut number: u32 = 0;
    let Some(&first) = (*queue)
        .items
        .front()
    else {
        crate::log_debug!("cmdq_next {name}: empty");
        return 0;
    };
    if (*first).lifecycle == ItemLifecycle::Waiting {
        crate::log_debug!("cmdq_next {name}: waiting");
        return 0;
    }
    crate::log_debug!("cmdq_next {name}: enter");
    'waiting: {
        loop {
            let item = (*queue)
                .items
                .front()
                .copied()
                .unwrap_or(ptr::null_mut());
            (*queue).current = item;
            if item.is_null() {
                break;
            }
            let (kind, flags) = (*item).log_flags();
            crate::log_debug!(
                "cmdq_next {name}: {} ({kind}), flags {flags:x}",
                LogBytes(
                    (*item)
                        .name
                        .as_bytes()
                ),
            );
            match (*item).lifecycle {
                ItemLifecycle::Waiting => break 'waiting,
                // Continued after waiting: it has already run.
                ItemLifecycle::Fired => {}
                ItemLifecycle::Pending => {
                    (*item).time = time(ptr::null_mut());
                    // A long-lived server can exhaust the u32 queue-item serial.
                    number = number.wrapping_add(1);
                    (*item).number = number;
                    let retval = match &mut (*item).kind {
                        QueueItemKind::Command {
                            ..
                        } => {
                            let retval = cmdq_fire_command(item, io);
                            if retval.is_err()
                                && (*item)
                                    .deferred_completion
                                    .is_none()
                            {
                                cmdq_remove_group(item);
                            }
                            retval
                        }
                        QueueItemKind::Callback(callback) => {
                            callback
                                .take()
                                .expect("pending callback runs once")(item, io)
                        }
                    };
                    if retval == Ok(CmdFlow::Wait) {
                        (*item).lifecycle = ItemLifecycle::Waiting;
                        break 'waiting;
                    }
                    (*item).lifecycle = ItemLifecycle::Fired;
                    items += 1;
                }
            }
            (*queue).remove(item);
        }
        crate::log_debug!("cmdq_next {name}: exit (empty)");
        return items;
    }
    crate::log_debug!("cmdq_next {name}: exit (wait)");
    items
}
/// The item `c`'s queue is running now, or null when it is idle or waiting.
pub unsafe fn cmdq_running(c: *mut client) -> *mut cmdq_item {
    let queue = cmdq_get(c);
    let current = (*queue).current;
    if current.is_null() || (*current).lifecycle == ItemLifecycle::Waiting {
        return ptr::null_mut();
    }
    current
}
pub unsafe fn cmdq_guard(item: *mut cmdq_item, guard: *const ::core::ffi::c_char, flags: i32) {
    let c: *mut client = (*item).client;
    let t: i64 = (*item).time;
    let number: u32 = (*item).number;
    if !c.is_null() && (*c).flags & CLIENT_CONTROL as u64 != 0 {
        control_write_guard(c, guard, t, number, flags);
    }
}
/// Sends raw bytes to the item's client, without any C string boundary.
pub(crate) unsafe fn cmdq_print_data(item: *mut cmdq_item, bytes: &[u8]) {
    server_client_print((*item).client, 1, bytes);
}

/// Prints the contents of a NUL-terminated string.
///
/// # Safety
/// `value` must point at a NUL-terminated string valid for this call.
pub(crate) unsafe fn cmdq_print_c_str(item: *mut cmdq_item, value: *const ::core::ffi::c_char) {
    cmdq_print_data(item, borrowed_c_str!(value).to_bytes());
}

/// Builds one message and prints it.
///
/// The message is assembled in full before anything is sent, and ends at its
/// first NUL byte because the `xvasprintf` this replaced produced a C string.
/// A failed allocation is fatal for the same reason it was there: there is no
/// partial message to fall back to, and the abandoned message never reaches
/// `item`.
///
/// The failure goes to [`crate::fatal!`], the same sink `xvasprintf` used,
/// rather than to a second diagnostic writer of its own. It names `ENOMEM`, the
/// error the only failure this can report in practice (a refused allocation)
/// left in C. Naming `xvasprintf` keeps the line comparable with the fixed C
/// tmux, which reported the same failure from there. Like the C path, the line
/// itself is best effort: writing it allocates, so a truly exhausted process
/// still only gets the exit status.
pub(crate) unsafe fn cmdq_print_fmt(item: *mut cmdq_item, build: impl FnOnce(&mut ByteWriter)) {
    match try_build_bytes(build) {
        Ok(message) => cmdq_print_data(item, c_string_bytes(&message)),
        Err(_cause) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    }
}
/// Builds one error message and reports it to whichever sink the item's client
/// selects.
///
/// Assembly and the fatal-on-failure policy match [`cmdq_print_fmt`]. The
/// message is NUL-terminated here because the sinks it reaches are still C
/// variadic formatters, each retired by its own task; the buffer stays owned by
/// this function, so no allocation is handed across that boundary.
pub(crate) unsafe fn cmdq_error_fmt(item: *mut cmdq_item, build: impl FnOnce(&mut ByteWriter)) {
    match try_build_c_string(build) {
        Ok(mut message) => cmdq_error_report(item, &mut message),
        Err(_cause) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    }
}

/// Picks the sink for one built error message.
///
/// An item with no client is reporting about the command source rather than to
/// a person; a client that cannot show a status line is written to directly;
/// everything else lands on the status line.
unsafe fn cmdq_error_report(item: *mut cmdq_item, message: &mut [u8]) {
    let text = message.as_ptr() as *const ::core::ffi::c_char;
    crate::log_debug!("cmdq_error: {}", LogBytes(c_string_bytes(message)));

    let c: *mut client = (*item).client;
    if c.is_null() {
        cmdq_error_record_for_source(cmdq_get_cmd(item), text);
        return;
    }
    if (*c)
        .session
        .is_null()
        || (*c).flags & CLIENT_CONTROL as u64 != 0
    {
        cmdq_error_write_to_client(c, text);
        return;
    }

    // The status line shows the message as a sentence, so it starts with a
    // capital. An empty message capitalises its own terminator, which leaves it
    // empty, exactly as the C path did.
    message[0] = toupper(message[0] as i32) as u8;
    status_message_set(c, -1, 1, 0, 0, |line| line.bytes(c_string_bytes(message)));
}

/// Reports an error that has no client to show it to: it becomes a config load
/// cause while the config is still running, and a server message afterwards.
/// Either way it is prefixed with the command's source position when there is
/// one.
unsafe fn cmdq_error_record_for_source(cmd: *mut cmd, text: *const ::core::ffi::c_char) {
    let command = &*cmd;
    let file = command.file();
    let line = command.line();

    if cfg_finished == 0 {
        if let Some(file) = file {
            cfg_add_cause(|cause| {
                cause.bytes(file);
                write!(cause, ":{line}: ");
                cause.bytes(borrowed_c_str!(text).to_bytes());
            });
        } else {
            cfg_add_cause(|cause| cause.bytes(borrowed_c_str!(text).to_bytes()));
        }
    } else if let Some(file) = file {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(file);
            write!(message, ":{line}: ");
            message.bytes(borrowed_c_str!(text).to_bytes());
        });
    } else {
        server_add_message(|message| {
            message.bytes(b"message: ");
            message.bytes(borrowed_c_str!(text).to_bytes());
        });
    }
}

/// Writes an error straight to a client that has no status line to put it on,
/// and makes that client exit non-zero. The server message log keeps the
/// message as built, before any sanitizing.
unsafe fn cmdq_error_write_to_client(c: *mut client, text: *const ::core::ffi::c_char) {
    server_add_message(|message| {
        message.bytes(borrowed_c_str!((*c).name).to_bytes());
        message.bytes(b" message: ");
        message.bytes(borrowed_c_str!(text).to_bytes());
    });

    // A client that never announced UTF-8 support gets a sanitized copy, which
    // `utf8_sanitize` allocates for us to free.
    let sanitized = (!(*c).flags & CLIENT_UTF8 as u64 != 0).then(|| utf8_sanitize(text));
    let text: *const ::core::ffi::c_char = match sanitized {
        Some(sanitized) => sanitized,
        None => text,
    };

    if (*c).flags & CLIENT_CONTROL as u64 != 0 {
        control_write_fmt(c, |line| line.bytes(borrowed_c_str!(text).to_bytes()));
    } else {
        file_error_fmt(c, |message| {
            message.bytes(borrowed_c_str!(text).to_bytes());
            message.bytes(b"\n");
        });
    }
    (*c).retval = 1;

    if let Some(sanitized) = sanitized {
        free(sanitized as *mut ::core::ffi::c_void);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn discarded_callback_drops_its_capture() {
        let capture = std::rc::Rc::new(());
        let owned = std::rc::Rc::clone(&capture);
        let item = unsafe {
            super::cmdq_get_callback1(c"discarded".as_ptr(), move |_, _| {
                drop(owned);
                Ok(super::CmdFlow::Normal)
            })
        };
        assert_eq!(std::rc::Rc::strong_count(&capture), 2);
        unsafe { drop(Box::from_raw(item)) };
        assert_eq!(std::rc::Rc::strong_count(&capture), 1);
    }

    mod completion_behavior_tests {
        use std::mem::MaybeUninit;
        use std::path::Path;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use super::super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::arguments::args_parse;
        use crate::command::cmd::{CmdExec, cmd_list_free};

        static FOLLOWUP_COUNT: AtomicUsize = AtomicUsize::new(0);
        static PRUNED_COUNT: AtomicUsize = AtomicUsize::new(0);
        static SURVIVOR_COUNT: AtomicUsize = AtomicUsize::new(0);
        static WAIT_COUNT: AtomicUsize = AtomicUsize::new(0);

        const DEFERRED_COMPLETION_CHILD_ENV: &str = "SOMA_WP7_CMDQ_COMPLETION_CHILD";
        const DEFERRED_COMPLETION_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::deferred_completion_queue_transitions_child";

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
        const fn test_entry(name: &'static CStr, exec: CmdExec) -> cmd_entry {
            cmd_entry {
                name,
                alias: None,
                args: args_parse {
                    template: c"",
                    lower: 0,
                    upper: 0,
                    cb: None,
                },
                usage: c"",
                source: cmd_entry_flag::NONE,
                target: cmd_entry_flag::NONE,
                flags: CmdEntryFlags::empty(),
                exec,
            }
        }

        static DEFER_ENTRY: cmd_entry = test_entry(c"test-deferred", defer_command);

        unsafe fn defer_command(
            _command: &Command,
            item: *mut cmdq_item,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> CmdResult {
            assert!(cmdq_defer_completion(item));
            Ok(CmdFlow::Wait)
        }

        fn count_followup(_item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            FOLLOWUP_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        }

        fn count_pruned(_item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            PRUNED_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        }

        fn count_survivor(_item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            SURVIVOR_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Normal)
        }

        fn wait_once(_item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            WAIT_COUNT.fetch_add(1, Ordering::SeqCst);
            Ok(CmdFlow::Wait)
        }

        unsafe fn test_client() -> *mut client {
            let mut allocation = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
            let client = Box::into_raw(allocation).cast::<client>();
            (*client).references = 100;
            (*client).queue = cmdq_new();
            (*client).environ = crate::environment::environ_create();
            client
        }

        unsafe fn assert_queue_empty(client: &client) {
            let queue = &*client.queue;
            let is_empty = queue
                .items
                .is_empty();
            assert!(is_empty);
        }

        unsafe fn free_test_client(client_pointer: *mut client) {
            let client = &*client_pointer;
            assert_eq!(client.references, 100);
            assert_queue_empty(client);
            cmdq_free(client.queue);
            crate::environment::environ_free(client.environ);
            drop(Box::from_raw(client_pointer.cast::<MaybeUninit<client>>()));
        }

        unsafe fn callback(
            name: &'static [u8],
            cb: unsafe fn(*mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> CmdResult,
            group: u32,
        ) -> *mut cmdq_item {
            let item = cmdq_get_callback1(
                name.as_ptr()
                    .cast(),
                move |item, io| cb(item, io),
            );
            (*item).group = group;
            item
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
                let mut driver = RoleDriver::start().expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();

                    let item = command_item(&DEFER_ENTRY, 1);
                    cmdq_append(client, item);
                    cmdq_append(client, callback(b"followup\0", count_followup, 0));
                    assert_eq!((*client).references, 102);
                    assert!(!cmdq_defer_completion(item), "defer is only valid during dispatch");
                    assert_eq!((*client).references, 102);

                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!((*item).lifecycle, ItemLifecycle::Waiting);
                    assert!(
                        (*item)
                            .deferred_completion
                            .is_some()
                    );
                    assert_eq!((*client).references, 103);
                    assert!(!cmdq_complete_pending(item, Ok(CmdFlow::Wait), &mut driver.io_context()));
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 0);
                    assert!(cmdq_complete_pending(item, Ok(CmdFlow::Normal), &mut driver.io_context()));
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                    assert_queue_empty(&*client);
                    assert_eq!((*client).references, 100);

                    let error_item = command_item(&DEFER_ENTRY, 7);
                    cmdq_append(client, error_item);
                    cmdq_append(client, callback(b"pruned\0", count_pruned, 7));
                    cmdq_append(client, callback(b"survivor\0", count_survivor, 8));
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert!(cmdq_complete_pending(error_item, Err(CmdError), &mut driver.io_context()));
                    assert_eq!(PRUNED_COUNT.load(Ordering::SeqCst), 0);
                    assert_eq!(SURVIVOR_COUNT.load(Ordering::SeqCst), 1);
                    assert_queue_empty(&*client);
                    assert_eq!((*client).references, 100);

                    let waiting = callback(b"ordinary-wait\0", wait_once, 0);
                    cmdq_append(client, waiting);
                    cmdq_append(client, callback(b"wait-followup\0", count_followup, 0));
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 0);
                    assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!((*waiting).lifecycle, ItemLifecycle::Waiting);
                    assert!(
                        (*waiting)
                            .deferred_completion
                            .is_none()
                    );
                    cmdq_continue(waiting);
                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 1);
                    assert_eq!(WAIT_COUNT.load(Ordering::SeqCst), 1);
                    assert_eq!(FOLLOWUP_COUNT.load(Ordering::SeqCst), 2);

                    free_test_client(client);
                }
                driver
                    .shutdown()
                    .await
                    .expect("cmdq test driver shutdown failed");
            })
            .expect("failed to create cmdq test runtime");
        }

        const EXEC_RESULT_CHILD_ENV: &str = "SOMA_B5T3_CMDQ_EXEC_RESULT_CHILD";
        const EXEC_RESULT_CHILD_TEST: &str =
            "command::cmd_queue::tests::completion_behavior_tests::exec_results_steer_the_queue_child";

        static NORMAL_ENTRY: cmd_entry = test_entry(c"test-normal", |_, _, _| Ok(CmdFlow::Normal));
        static STOP_ENTRY: cmd_entry = test_entry(c"test-stop", |_, _, _| Ok(CmdFlow::Stop));
        static ERROR_ENTRY: cmd_entry = test_entry(c"test-error", |_, _, _| Err(CmdError));

        /// An unqueued item for `entry`, without hooks, in `group`.
        unsafe fn command_item(entry: &'static cmd_entry, group: u32) -> *mut cmdq_item {
            let list = command_list(&[&[entry]]);
            let state = cmdq_new_state(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::NO_HOOKS);
            let item = cmdq_get_command(list, state);
            cmdq_free_state(state);
            cmd_list_free(list);
            (*item).group = group;
            item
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
                let mut driver = RoleDriver::start().expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();
                    let normal = command_item(&NORMAL_ENTRY, 1);
                    let error = command_item(&ERROR_ENTRY, 2);
                    let stop = command_item(&STOP_ENTRY, 4);
                    cmdq_append(client, normal);
                    cmdq_append(client, callback(b"after-normal\0", count_followup, 1));
                    cmdq_append(client, error);
                    cmdq_append(client, callback(b"pruned\0", count_pruned, 2));
                    cmdq_append(client, callback(b"survivor\0", count_survivor, 3));
                    cmdq_append(client, stop);
                    cmdq_append(client, callback(b"after-stop\0", count_followup, 4));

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

        static BOUND_ENTRY: cmd_entry = test_entry(c"test-bound", |_, _, _| {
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

            use crate::command::cmd::{CmdList, cmd_list_new};
            use crate::config::key_bindings::{
                KeyTable, key_bindings_add, key_bindings_dispatch, key_bindings_get, key_bindings_remove_table,
            };

            if std::env::var_os(REBIND_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let mut driver = RoleDriver::start().expect("failed to start cmdq test driver");
                unsafe {
                    let client = test_client();
                    let table = c"cmdq-rebind";
                    let key = Key::from_char('q');

                    let mut list = CmdList::new();
                    list.append(cmd::new(&*(&raw const BOUND_ENTRY), Box::default(), None, 0, 0));
                    let list = Rc::new(list);
                    let bound = Rc::downgrade(&list);
                    key_bindings_add(table.as_ptr(), key, ptr::null(), false, Rc::into_raw(list).cast_mut());
                    let binding = key_bindings_get(KeyTable::lookup(table.to_bytes(), false), key);
                    key_bindings_dispatch(binding, ptr::null_mut(), client, ptr::null_mut(), ptr::null_mut());
                    assert_eq!(bound.strong_count(), 2, "the binding and the queued item");

                    // Rebinding drops the old binding and its share of the list.
                    key_bindings_add(table.as_ptr(), key, ptr::null(), false, cmd_list_new());
                    assert_eq!(bound.strong_count(), 1, "the queued item keeps the list");

                    assert_eq!(cmdq_next(client, &mut driver.io_context()), 1);
                    assert_eq!(BOUND_RUNS.load(Ordering::SeqCst), 1);
                    assert_eq!(bound.strong_count(), 0, "the list went with its last item");

                    key_bindings_remove_table(table.as_ptr());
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
        /// The state handle the shared-state list was queued with.
        static SHARED_STATE: std::sync::atomic::AtomicPtr<cmdq_state> =
            std::sync::atomic::AtomicPtr::new(ptr::null_mut());

        fn record(event: impl Into<String>) {
            QUEUE_LOG
                .lock()
                .expect("queue log poisoned")
                .push(event.into());
        }

        /// An item's name without its address, which changes between runs.
        unsafe fn item_label(item: *mut cmdq_item) -> String {
            let name = borrowed_c_str!(cmdq_get_name(item))
                .to_string_lossy()
                .into_owned();
            name.split('/')
                .next()
                .unwrap_or_default()
                .to_owned()
        }

        static Q_B1: cmd_entry = test_entry(c"q-b1", record_command);
        static Q_B2: cmd_entry = test_entry(c"q-b2", record_command);
        static Q_OK1: cmd_entry = test_entry(c"q-ok1", record_command);
        static Q_FAIL: cmd_entry = test_entry(c"q-fail", record_command);
        static Q_OK2: cmd_entry = test_entry(c"q-ok2", record_command);
        static Q_OK3: cmd_entry = test_entry(c"q-ok3", record_command);
        static Q_STOP: cmd_entry = test_entry(c"q-stop", record_command);
        static Q_AFTER_STOP: cmd_entry = test_entry(c"q-after-stop", record_command);
        static Q_STATE_FIRST: cmd_entry = test_entry(c"q-state-first", record_state);
        static Q_STATE_SECOND: cmd_entry = test_entry(c"q-state-second", record_state);

        /// Records the command's name; `q-fail` and `q-stop` end as named.
        fn record_command(
            command: &Command,
            _item: *mut cmdq_item,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> CmdResult {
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
            item: *mut cmdq_item,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> CmdResult {
            let name = command
                .entry()
                .name
                .to_string_lossy()
                .into_owned();
            let current = cmdq_get_current(item);
            let key = (*cmdq_get_event(item))
                .key
                .name(false);
            let formats = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), FORMAT_NONE, 0);
            cmdq_merge_formats(item, formats);
            let command = format_value(formats, b"command");
            let shared = format_value(formats, b"queue_shared");
            format_free(formats);
            record(format!(
                "{name}: idx {} key {} flags {:#x} same-state {} command {command} shared {shared}",
                (*current).index,
                String::from_utf8_lossy(&key),
                cmdq_get_flags(item).bits(),
                cmdq_get_state(item) == SHARED_STATE.load(Ordering::SeqCst),
            ));
            (*current).index = 7;
            Ok(CmdFlow::Normal)
        }

        unsafe fn format_value(formats: *mut format_tree, wanted: &[u8]) -> String {
            let mut found = String::from("-");
            (&mut *formats).each(|key, value| {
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
            _item: *mut cmdq_item,
            label: &CStr,
            _io: &mut crate::app::driver::IoContext<'_>,
        ) -> CmdResult {
            record(label.to_string_lossy());
            Ok(CmdFlow::Normal)
        }

        fn record_and_wait(_item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            record("q-wait");
            Ok(CmdFlow::Wait)
        }

        /// Queues around itself while it runs: a command list after itself,
        /// a callback after that list's last item, one at the end of the
        /// queue and one straight after itself.
        unsafe fn spawn_nested(item: *mut cmdq_item, _io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
            record("q-spawn");
            record(format!("running is self {}", cmdq_running(cmdq_get_client(item)) == item));
            let list = command_list(&[&[&Q_B1, &Q_B2]]);
            let state = cmdq_new_state(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::NO_HOOKS);
            let last = cmdq_insert_after(item, cmdq_get_command(list, state));
            cmdq_free_state(state);
            cmd_list_free(list);
            record(format!("insert_after returned {}", item_label(last)));
            cmdq_insert_after(last, recorded(c"q-d"));
            let appended = cmdq_append(cmdq_get_client(item), recorded(c"q-c"));
            record(format!("append returned {}", item_label(appended)));
            cmdq_insert_after(item, recorded(c"q-e"));
            Ok(CmdFlow::Normal)
        }

        unsafe fn recorded(label: &'static CStr) -> *mut cmdq_item {
            cmdq_get_callback1(label.as_ptr(), move |item, io| record_callback(item, label, io))
        }

        /// A list handle with one group per slice.
        fn command_list(groups: &[&[&'static cmd_entry]]) -> *mut cmd_list {
            let mut list = crate::command::cmd::CmdList::new();
            for group in groups {
                let mut part = crate::command::cmd::CmdList::new();
                for &entry in *group {
                    part.append(cmd::new(entry, Box::default(), None, 0, 0));
                }
                list.move_from(&mut part);
            }
            std::rc::Rc::into_raw(std::rc::Rc::new(list)).cast_mut()
        }

        unsafe fn queue_list(client: *mut client, groups: &[&[&'static cmd_entry]], state: *mut cmdq_state) {
            let list = command_list(groups);
            cmdq_append(client, cmdq_get_command(list, state));
            cmd_list_free(list);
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
                let mut driver = RoleDriver::start().expect("failed to start cmdq test driver");
                unsafe {
                    // The format tree walks the builtin table, which reads this.
                    crate::app::tmux::socket_path = c"/nonexistent/soma-cmdq-order".as_ptr();
                    let client = test_client();
                    let other = test_client();
                    let no_hooks =
                        || cmdq_new_state(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::NO_HOOKS);
                    let mut next = |client: *mut client| {
                        let ran = cmdq_next(client, &mut driver.io_context());
                        record(format!("next -> {ran}"));
                    };

                    // Nested insertion around the running item.
                    cmdq_append(
                        client,
                        cmdq_get_callback1(c"q-spawn".as_ptr(), |item, io| spawn_nested(item, io)),
                    );
                    let appended = cmdq_append(client, recorded(c"q-x"));
                    record(format!("append returned {}", item_label(appended)));
                    next(client);

                    // A failure drops the rest of its group only.
                    let state = no_hooks();
                    queue_list(client, &[&[&Q_OK1, &Q_FAIL, &Q_OK2], &[&Q_OK3]], state);
                    cmdq_free_state(state);
                    next(client);

                    // A waiting item holds the queue until it is continued.
                    let waiting = cmdq_get_callback1(c"q-wait".as_ptr(), |item, io| record_and_wait(item, io));
                    cmdq_append(client, waiting);
                    cmdq_append(client, recorded(c"q-after-wait"));
                    next(client);
                    record(format!("running while waiting {}", !cmdq_running(client).is_null()));
                    next(client);
                    cmdq_continue(waiting);
                    next(client);

                    // Stop lets the queue go on.
                    let state = no_hooks();
                    queue_list(client, &[&[&Q_STOP, &Q_AFTER_STOP]], state);
                    cmdq_free_state(state);
                    next(client);

                    // One state for every item of a list, outliving its creator's handle.
                    let mut event: key_event = core::mem::zeroed();
                    event.key = Key::from_char('x');
                    let state = cmdq_new_state(ptr::null_mut(), &raw mut event, QueueStateFlags::NO_HOOKS);
                    cmdq_add_format(state, c"queue_shared".as_ptr(), |value| value.bytes(b"yes"));
                    SHARED_STATE.store(state, Ordering::SeqCst);
                    queue_list(client, &[&[&Q_STATE_FIRST], &[&Q_STATE_SECOND]], state);
                    cmdq_free_state(state);
                    next(client);

                    // Each client, and the global queue, runs on its own.
                    cmdq_append(other, recorded(c"q-other"));
                    cmdq_append(client, recorded(c"q-mine"));
                    cmdq_append(ptr::null_mut(), recorded(c"q-global"));
                    record(format!("references {} {}", (*client).references, (*other).references));
                    next(other);
                    next(client);
                    next(ptr::null_mut());
                    record(format!("references {} {}", (*client).references, (*other).references));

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
                "references 101 101",
                "q-other",
                "next -> 1",
                "q-mine",
                "next -> 1",
                "q-global",
                "next -> 1",
                "references 100 100",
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
            unsafe {
                let client = test_client();
                cmdq_append(client, recorded(c"q-pending"));
                cmdq_free((*client).queue);
            }
            println!("{PENDING_FREE_SURVIVED}");
        }
    }

    mod add_format_tests {
        use std::sync::Once;

        use super::super::*;
        /// One `(key, value)` pair as format iteration reported it.
        type Reported = (Vec<u8>, Option<Vec<u8>>);

        /// Makes the builtin table safe to walk on a bare tree. `socket_path` is
        /// the only global a tree with no client, session or window still reaches.
        fn arm_builtin_table() {
            static ARMED: Once = Once::new();
            ARMED.call_once(|| unsafe {
                crate::app::tmux::socket_path = c"/nonexistent/soma-cmdq-add-format-tests".as_ptr();
            });
        }

        fn stored_value(ft: *mut format_tree, key: &[u8]) -> Option<Vec<u8>> {
            let mut collected: Vec<Reported> = Vec::new();
            unsafe {
                (&mut *ft).each(|key, value| {
                    collected.push((key.to_vec(), value.map(|value| value.to_vec())));
                });
            }
            collected
                .into_iter()
                .find_map(|(k, v)| if k.as_slice() == key { v } else { None })
        }

        #[test]
        fn cmdq_add_format_builds_the_value_before_creating_the_tree() {
            arm_builtin_table();
            unsafe {
                let state = cmdq_new_state(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::empty());
                assert!(
                    (*state)
                        .formats
                        .get()
                        .is_null()
                );
                cmdq_add_format(state, c"cmdq_add_format_test_key".as_ptr(), |value| {
                    assert!(
                        (*state)
                            .formats
                            .get()
                            .is_null(),
                        "the tree must not exist until the value is built",
                    );
                    value.bytes(b"payload");
                });
                let ft = (*state)
                    .formats
                    .get();
                assert!(!ft.is_null());
                assert_eq!(stored_value(ft, b"cmdq_add_format_test_key"), Some(b"payload".to_vec()),);
                cmdq_free_state(state);
            }
        }

        #[test]
        fn cmdq_add_format_keeps_raw_bytes_and_stops_at_the_first_nul() {
            arm_builtin_table();
            unsafe {
                let state = cmdq_new_state(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::empty());
                cmdq_add_format(state, c"cmdq_add_format_raw".as_ptr(), |value| value.bytes(b"raw \xff\xfe"));
                cmdq_add_format(state, c"cmdq_add_format_nul".as_ptr(), |value| value.bytes(b"visible\0hidden"));
                let ft = (*state)
                    .formats
                    .get();
                assert_eq!(stored_value(ft, b"cmdq_add_format_raw"), Some(b"raw \xff\xfe".to_vec()),);
                assert_eq!(stored_value(ft, b"cmdq_add_format_nul"), Some(b"visible".to_vec()),);
                cmdq_free_state(state);
            }
        }

        #[test]
        fn cmdq_add_format_reuses_the_tree_for_later_keys() {
            arm_builtin_table();
            unsafe {
                let state = cmdq_new_state(ptr::null_mut(), ptr::null_mut(), QueueStateFlags::empty());
                cmdq_add_format(state, c"cmdq_add_format_first".as_ptr(), |value| value.bytes(b"one"));
                let first = (*state)
                    .formats
                    .get();
                cmdq_add_format(state, c"cmdq_add_format_second".as_ptr(), |value| value.bytes(b"two"));
                assert_eq!(
                    (*state)
                        .formats
                        .get(),
                    first
                );
                assert_eq!(stored_value(first, b"cmdq_add_format_first"), Some(b"one".to_vec()),);
                assert_eq!(stored_value(first, b"cmdq_add_format_second"), Some(b"two".to_vec()),);
                cmdq_free_state(state);
            }
        }
    }

    mod insert_hook_tests {
        use std::cell::Cell;
        use std::ffi::{CStr, c_char};

        use super::super::*;
        use crate::app::log::{log_add_level, log_open};
        use crate::command::arguments::Args;
        use crate::events::payload::event_payload;
        use crate::events::{events_add_sink, events_remove_sink};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        /// Bytes the child's hook name carries. Odd and unused by other allocation
        /// cases so the interposer cannot match an unrelated reservation.
        const MESSAGE_SIZE: usize = 6193;

        const CHILD_ENV: &str = "SOMA_CMDQ_INSERT_HOOK_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "command::cmd_queue::tests::insert_hook_tests::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-cmdq-insert-hook-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// An unqueued item with state `flags`, which the caller frees.
        unsafe fn hook_item(flags: QueueStateFlags) -> *mut cmdq_item {
            // The hook only reads the arguments; any real entry will do.
            let entry = &*(&raw const crate::command::cmd_new_session::cmd_new_session_entry);
            let mut list = CmdList::new();
            list.append(cmd::new(entry, Box::<Args>::default(), None, 0, 0));
            let list = Rc::into_raw(Rc::new(list)).cast_mut();
            let state = cmdq_new_state(ptr::null_mut(), ptr::null_mut(), flags);
            let item = cmdq_get_command(list, state);
            cmdq_free_state(state);
            crate::command::cmd::cmd_list_free(list);
            item
        }

        unsafe fn free_hook_item(item: *mut cmdq_item) {
            drop(Box::from_raw(item));
        }

        unsafe fn capture_name(name: *const c_char, _ep: *mut event_payload, captured: *mut Vec<Vec<u8>>) {
            let captured = unsafe { &mut *captured };
            captured.push(
                unsafe { borrowed_c_str!(name) }
                    .to_bytes()
                    .to_vec(),
            );
        }

        #[test]
        fn cmdq_insert_hook_skips_the_name_when_hooks_are_disabled() {
            let built = Cell::new(false);
            unsafe {
                let item = hook_item(QueueStateFlags::NO_HOOKS);
                cmdq_insert_hook(ptr::null_mut(), item, None, |name| {
                    built.set(true);
                    name.bytes(b"command-error");
                });
                free_hook_item(item);
            }
            assert!(!built.get(), "NO_HOOKS must return before the name is built",);
        }

        #[test]
        fn cmdq_insert_hook_fires_raw_and_dynamic_names() {
            let _registry = crate::events::tests::registry_turn();
            let mut captured: Vec<Vec<u8>> = Vec::new();
            unsafe {
                let item = hook_item(QueueStateFlags::empty());
                let captured_ptr = &raw mut captured;
                let raw = events_add_sink(
                    b"cmdq-hook-\xff\0"
                        .as_ptr()
                        .cast(),
                    move |name, ep| capture_name(name, ep, captured_ptr),
                );
                let dynamic = events_add_sink(c"after-new-session".as_ptr(), move |name, ep| {
                    capture_name(name, ep, captured_ptr)
                });
                let truncated =
                    events_add_sink(c"visible".as_ptr(), move |name, ep| capture_name(name, ep, captured_ptr));

                cmdq_insert_hook(ptr::null_mut(), item, None, |name| name.bytes(b"cmdq-hook-\xff"));
                let entry_name = b"new-session\0";
                cmdq_insert_hook(ptr::null_mut(), item, None, |name| {
                    name.bytes(b"after-");
                    name.bytes(c_string_bytes(entry_name));
                });
                cmdq_insert_hook(ptr::null_mut(), item, None, |name| name.bytes(b"visible\0hidden"));

                events_remove_sink(raw);
                events_remove_sink(dynamic);
                events_remove_sink(truncated);
                free_hook_item(item);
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
            unsafe {
                log_add_level();
                log_open(c"cmdq-insert-hook-allocation".as_ptr());
            }

            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            unsafe {
                let item = hook_item(QueueStateFlags::empty());
                arm_interposer();
                cmdq_insert_hook(ptr::null_mut(), item, None, |name| name.bytes(&text));
                std::fs::write(PROCEEDED, b"1").expect("failed to record insert-hook allocation progress");
                free_hook_item(item);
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
        use crate::command::cmd_queue::{cmdq_empty_command, cmdq_get_callback1, cmdq_print_fmt};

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
            unsafe {
                log_add_level();
                log_open(c"print-allocation".as_ptr());
            }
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
            // An unqueued item has no client, which keeps the case to the print path.
            unsafe {
                let item =
                    cmdq_get_callback1(c"print-allocation".as_ptr(), |item, io| cmdq_empty_command(item, io));
                cmdq_print_fmt(item, |writer| {
                    writer.bytes(&message);
                    write!(writer, " [{FAILURE_SIZE}]");
                });
                drop(Box::from_raw(item));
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
            unsafe { server_client_print(ptr::null_mut(), 1, &message) };
        }
    }
}
