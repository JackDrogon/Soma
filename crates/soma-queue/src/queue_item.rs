use std::mem;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bstr::BString;
use soma_error::error::bytes::build_bytes;
use soma_id::model_key::{ClientKey, ClientPin};
use soma_id::queue_item::QueueItemId;
use soma_id::resolved_target::ResolvedTarget;
use soma_language::cmd_list::CmdList;
use soma_language::command::Command;
use soma_language::target::FindFlags;

use crate::continuation::Continuation;
use crate::queue_owner::QueueOwner;
use crate::queue_state::QueueState;

/// One entry of a command queue: a command from a parsed list, or a callback,
/// with the clients and target state it runs with.
///
/// A pending batch owns each item until it is queued. [`super::QueueStore`] then
/// owns it until the queue has finished with it.
/// Mirrors tmux's `struct cmdq_item`; callbacks run once and waiting items keep
/// their queue position until explicitly continued.
pub struct QueueItem {
    id: QueueItemId,
    /// `[<name>/<address>]`, as the log shows it.
    name: Arc<BString>,
    queue_owner: Option<QueueOwner>,
    /// The client whose queue holds the item, counted while it is queued.
    client: Option<ClientKey>,
    target_client: Option<ClientKey>,
    retained_client: Option<ClientPin>,
    kind: QueueItemKind,
    /// The command list group; 0 for callbacks, which belong to none.
    group: u32,
    number: u32,
    time: i64,
    lifecycle: ItemLifecycle,
    /// Set while a lifecycle operation owns the command's later completion.
    deferred_completion: Option<DeferredCompletion>,
    state: Rc<QueueState>,
    source: ResolvedTarget,
    source_flags: FindFlags,
    target: ResolvedTarget,
    target_flags: FindFlags,
}

/// Work owned by an item: a retained command list or a once-only continuation.
/// Mirrors tmux's `enum cmdq_type`; a continuation is taken before dispatch.
pub enum QueueItemKind {
    /// Command `index` of `list`; the item's share keeps the command alive.
    Command {
        /// Shared parsed list keeping the selected command and its arguments alive.
        list: Rc<CmdList>,
        /// Zero-based position of the command to execute within the retained list.
        index: usize,
    },
    /// Once-only work, replaced with `None` before dispatch to prevent replay.
    Continuation(Option<Continuation>),
}

/// Where an item is in its run.
/// Encodes tmux's `CMDQ_FIRED` and `CMDQ_WAITING` flags without permitting a
/// waiting item that has never fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemLifecycle {
    /// Not run yet.
    Pending,
    /// Run; the queue drops it when it next reaches it.
    Fired,
    /// Run and returned [`crate::kernel::queue_item::QueueFlow::Wait`]: it holds its queue until
    /// explicitly continued.
    Waiting,
}

/// Retains the client of a command whose lifecycle operation completes it later.
/// The optional extra pin is independent of the queue's pin and is released first.
pub struct DeferredCompletion {
    retained_client: Option<ClientPin>,
}

impl DeferredCompletion {
    /// Copies the deferred operation's client identity without extending its pin.
    /// Clientless operations have no retained client and return `None`.
    pub fn client(&self) -> Option<ClientKey> {
        self.retained_client
            .as_ref()
            .map(ClientPin::client)
    }

    /// Transfers the deferred pin for explicit release outside queue storage borrows.
    pub fn take_pin(&mut self) -> Option<ClientPin> {
        self.retained_client
            .take()
    }
}

impl QueueItem {
    /// Copies the item's stable queue identity.
    pub fn id(&self) -> QueueItemId {
        self.id
    }

    /// Borrows the shared log name without copying its bytes.
    pub fn name(&self) -> &Arc<BString> {
        &self.name
    }

    /// Copies the queue owner, or none before admission.
    pub fn queue_owner(&self) -> Option<QueueOwner> {
        self.queue_owner
    }

    /// Copies the invoking client identity without retaining another pin.
    pub fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Sets the invoking client used while dispatching this item.
    pub fn set_client(&mut self, client: Option<ClientKey>) {
        self.client = client;
    }

    /// Replaces the invoking client and returns the identity to restore after dispatch.
    pub fn replace_client(&mut self, client: Option<ClientKey>) -> Option<ClientKey> {
        mem::replace(&mut self.client, client)
    }

    /// Copies the independently selected target client.
    pub fn target_client(&self) -> Option<ClientKey> {
        self.target_client
    }

    /// Stores the target client resolved for this dispatch.
    pub fn set_target_client(&mut self, target_client: Option<ClientKey>) {
        self.target_client = target_client;
    }

    /// Borrows the command or once-only continuation owned by this item.
    pub fn kind(&self) -> &QueueItemKind {
        &self.kind
    }

    /// Mutably borrows the work so dispatch or cancellation can take its continuation.
    pub fn kind_mut(&mut self) -> &mut QueueItemKind {
        &mut self.kind
    }

    /// Copies the command-list group, with zero reserved for callbacks.
    pub fn group(&self) -> u32 {
        self.group
    }

    /// Copies the execution serial used by logging and control framing.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// Stores the execution serial assigned when the item fires.
    pub fn set_number(&mut self, number: u32) {
        self.number = number;
    }

    /// Copies the recorded dispatch time.
    pub fn time(&self) -> i64 {
        self.time
    }

    /// Stores the dispatch time used by control framing.
    pub fn set_time(&mut self, time: i64) {
        self.time = time;
    }

    /// Copies the item's pending, fired or waiting state.
    pub fn lifecycle(&self) -> ItemLifecycle {
        self.lifecycle
    }

    /// Records the lifecycle selected by queue dispatch.
    pub fn set_lifecycle(&mut self, lifecycle: ItemLifecycle) {
        self.lifecycle = lifecycle;
    }

    /// Borrows the shared state without extending its lifetime.
    pub fn state(&self) -> &Rc<QueueState> {
        &self.state
    }

    /// Copies the resolved source identities.
    pub fn source(&self) -> ResolvedTarget {
        self.source
    }

    /// Stores the source identities resolved for dispatch.
    pub fn set_source(&mut self, source: ResolvedTarget) {
        self.source = source;
    }

    /// Copies the source lookup policy.
    pub fn source_flags(&self) -> FindFlags {
        self.source_flags
    }

    /// Stores the source lookup policy independently of its identities.
    pub fn set_source_flags(&mut self, source_flags: FindFlags) {
        self.source_flags = source_flags;
    }

    /// Copies the resolved destination identities.
    pub fn target(&self) -> ResolvedTarget {
        self.target
    }

    /// Stores the destination identities resolved for dispatch.
    pub fn set_target(&mut self, target: ResolvedTarget) {
        self.target = target;
    }

    /// Copies the destination lookup policy.
    pub fn target_flags(&self) -> FindFlags {
        self.target_flags
    }

    /// Stores the destination lookup policy independently of its identities.
    pub fn set_target_flags(&mut self, target_flags: FindFlags) {
        self.target_flags = target_flags;
    }

    /// A new unqueued item, named for the log after `name` and its address.
    /// The batch initially owns its list/state shares; no client pin is taken yet.
    pub(crate) fn allocate(
        name: &[u8],
        kind: QueueItemKind,
        group: u32,
        state: Rc<QueueState>,
    ) -> Box<QueueItem> {
        let mut item = Box::new(QueueItem {
            id: allocate_queue_item_id(),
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
            source: ResolvedTarget::EMPTY,
            source_flags: FindFlags::empty(),
            target: ResolvedTarget::EMPTY,
            target_flags: FindFlags::empty(),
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
    pub(crate) fn command(&self) -> Option<&Command> {
        match &self.kind {
            QueueItemKind::Command {
                list,
                index,
            } => Some(&list.commands()[*index]),
            QueueItemKind::Continuation(_) => None,
        }
    }

    /// Ordered entries for `cmdq_merge_formats()`: command name first, then overriding state formats.
    /// Copies bytes so the caller can install them after releasing queue and state borrows.
    pub fn format_entries(&self) -> Vec<(BString, BString)> {
        let mut entries = Vec::new();
        if let Some(command) = self.command() {
            let name = command
                .entry()
                .name
                .as_bytes();
            entries.push((BString::from(b"command"), BString::from(name)));
        }
        let formats = self
            .state
            .formats();
        entries.extend(
            formats
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        entries
    }

    /// Whether this already-fired item blocks its queue until an explicit continuation.
    pub(crate) fn is_waiting(&self) -> bool {
        self.lifecycle == ItemLifecycle::Waiting
    }

    /// Whether a lifecycle operation still owns completion and its optional extra client pin.
    pub fn has_deferred_completion(&self) -> bool {
        self.deferred_completion
            .is_some()
    }

    /// Copies the insertion anchor before queue storage is mutated.
    pub fn insertion_anchor(&self) -> (Option<ClientKey>, QueueOwner, Arc<BString>) {
        let owner = self
            .queue_owner
            .expect("item is not queued");
        (self.client, owner, Arc::clone(&self.name))
    }

    /// Copies the queue and client only for a pending command without a deferred completion.
    /// The item must already be queued; callbacks, fired/waiting and deferred items return `None`.
    pub fn deferred_queue(&self) -> Option<(QueueOwner, Option<ClientKey>)> {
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

    /// tmux's `CMDQ_FIRED`/`CMDQ_WAITING`/`CMDQ_COMPLETION_PENDING` bits and
    /// item type number, which the `-v` log still prints.
    pub fn log_snapshot(&self) -> (i32, i32, ItemLifecycle, Arc<BString>) {
        let lifecycle = match self.lifecycle {
            ItemLifecycle::Pending => 0,
            ItemLifecycle::Fired => 0x1,
            ItemLifecycle::Waiting => 0x1 | 0x2,
        };
        let completion = if self.has_deferred_completion() { 0x4 } else { 0 };
        let kind = i32::from(matches!(self.kind, QueueItemKind::Continuation(_)));
        (kind, lifecycle | completion, self.lifecycle, Arc::clone(&self.name))
    }

    /// Attaches an unqueued item to a queue whose client pin has already been retained.
    pub fn attach_queue(
        &mut self,
        retained: Option<ClientPin>,
        client: Option<ClientKey>,
        owner: QueueOwner,
    ) -> (QueueItemId, Arc<BString>) {
        self.client = client;
        self.retained_client = retained;
        self.queue_owner = Some(owner);
        (self.id, Arc::clone(&self.name))
    }

    /// Releases only a wait; pending work must still run, and fired work must not repeat.
    /// Port of `cmdq_continue()` with the fired/waiting invariant kept explicit.
    pub(crate) fn continue_item(&mut self) {
        if self.is_waiting() {
            self.lifecycle = ItemLifecycle::Fired;
        }
    }

    /// Owns the extra client pin already taken for a deferred completion.
    pub fn defer_completion(&mut self, retained: Option<ClientPin>) {
        self.deferred_completion = Some(DeferredCompletion {
            retained_client: retained,
        });
    }

    /// Transfers deferred ownership to the completion path while preserving the queue's client.
    /// Returns `None` unless this is a waiting command with a completion still attached.
    pub fn take_deferred_completion(&mut self) -> Option<(DeferredCompletion, Option<ClientKey>)> {
        if !matches!(self.kind, QueueItemKind::Command { .. }) || !self.is_waiting() {
            return None;
        }
        self.deferred_completion
            .take()
            .map(|completion| (completion, self.client))
    }

    /// Abandons deferred ownership and transfers its pin without releasing client storage.
    pub fn take_deferred_pin(&mut self) -> Option<ClientPin> {
        self.deferred_completion
            .take()
            .and_then(|mut completion| completion.take_pin())
    }

    /// Transfers deferred then queue pins; the caller releases them before cancelling work or dropping fields.
    pub fn take_pins(&mut self) -> (Option<ClientPin>, Option<ClientPin>) {
        let deferred = self.take_deferred_pin();
        (
            deferred,
            self.retained_client
                .take(),
        )
    }
}

/// Reserves an identity independently of queue borrows; exhaustion is fatal
/// rather than allowing an old retained identity to name a new item.
pub(crate) fn allocate_queue_item_id() -> QueueItemId {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    let raw = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let Some(id) = NonZeroU64::new(raw) else {
        soma_log::fatalx!("queue item ID exhausted");
    };
    QueueItemId::from_raw(id)
}
