use std::collections::VecDeque;
use std::mem;

use soma_kernel::model_key::MonitorKey;
use soma_kernel::mux_id::WindowId;
use soma_kernel::pane_buffer_offset::PaneBufferOffset;
use soma_kernel::pane_id::PaneId;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::osdep_linux::get_timer;
use soma_resource_probe::recorder::imp;
use soma_runtime::native_endpoint::native_endpoint::{EndpointCloseError, NativeEndpoint};
use soma_text::c_string::c_string_bytes;

use super::CONTROL_MAXIMUM_REPLY_BUFFER;
use super::control_replies::{ControlLine, control_log_precision};
use super::output_message::OutputMessage;
use super::transport::control_endpoint::ControlEndpoint;
use super::transport::control_output::ControlOutput;
use super::transport::control_transport_state::ControlLifecycle;
const CONTROL_MAXIMUM_AGE: u64 = 300000;

/// Per-client state for control framing, pane output and endpoint flow.
/// Mirrors `struct control_state`: owns blocks and pane cursors, while pane
/// queues reference blocks by sequence. Replies cannot overtake older pane
/// blocks; endpoints and the subscription monitor survive until close completes.
#[derive(Default)]
pub struct ControlState {
    panes: ControlPanes,
    windows: ControlWindows,
    pending_panes: VecDeque<PaneId>,
    blocks: ControlBlocks,
    next_block_sequence: u64,
    // With CLIENT_CONTROLCONTROL both handles are the same endpoint. Encoding
    // of pending pane output is demand driven: it runs
    // when output is queued while nothing is in flight, and on write progress.
    read_endpoint: Option<ControlEndpoint>,
    output: ControlOutput,
    encode_requested: bool,
    transport: ControlTransportState,
    close_failure_reported: bool,
    /// The monitor set this client's `refresh-client -B` subscriptions use, taken
    /// when it is torn down so no later teardown destroys it twice.
    subs: Option<MonitorKey>,
    replies: ControlReplyBuffer,
}

bitflags::bitflags! {
    /// Independent OFF and PAUSED gates from `struct control_pane`.
    /// OFF blocks pane reads; PAUSED releases its cursor from retention accounting.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct ControlPaneFlags: u8 {
        const OFF = 1 << 0;
        const PAUSED = 1 << 1;
    }
}

/// One control client's read and queued cursors for a pane's shared buffer.
/// Mirrors `struct control_pane`: block sequences refer to client-owned output
/// blocks, and `pending` matches membership in the client's scheduling queue.
pub(super) struct ControlPane {
    /// Source bytes already encoded into the endpoint output queue.
    offset: PaneBufferOffset,
    /// Source bytes admitted to blocks, possibly not yet encoded.
    queued: PaneBufferOffset,
    flags: ControlPaneFlags,
    pending: bool,
    blocks: VecDeque<ControlBlockSequence>,
}

impl ControlPane {
    /// Source-buffer cursor through bytes already encoded for this client, not endpoint bytes written.
    pub(super) fn offset(&self) -> PaneBufferOffset {
        self.offset
    }
    /// Source-buffer cursor through bytes admitted to output blocks, including unencoded data.
    pub(super) fn queued(&self) -> PaneBufferOffset {
        self.queued
    }
    /// Independent OFF and PAUSED gates controlling read blocking and cursor retention.
    pub(super) fn flags(&self) -> ControlPaneFlags {
        self.flags
    }
    /// Borrows the oldest pane-output barrier's identity, or `None` when drained.
    pub(super) fn first_block(&self) -> Option<ControlBlockSequence> {
        self.blocks
            .front()
            .copied()
    }

    /// Catches both cursors up to the live pane position; callers discard obsolete blocks first.
    pub(super) fn reset_offset(&mut self, offset: PaneBufferOffset) {
        self.offset = offset;
        self.queued = offset;
    }

    /// Clears the requested pause/off gate and catches both cursors up to the
    /// live buffer. Returns false without changing cursors if that gate was absent.
    pub(super) fn resume(&mut self, flag: ControlPaneFlags, offset: PaneBufferOffset) -> bool {
        if !self
            .flags
            .contains(flag)
        {
            return false;
        }
        self.flags
            .remove(flag);
        self.reset_offset(offset);
        true
    }

    /// Commits PAUSED once without moving cursors; returns whether this was a
    /// transition. The caller discards blocks and emits the notification.
    pub(super) fn pause(&mut self) -> bool {
        if self
            .flags
            .contains(ControlPaneFlags::PAUSED)
        {
            return false;
        }
        self.flags
            .insert(ControlPaneFlags::PAUSED);
        true
    }

    /// Disables output at the live cursor without clearing PAUSED; queued blocks must already be discarded.
    pub(super) fn turn_off(&mut self, offset: PaneBufferOffset) {
        self.reset_offset(offset);
        self.flags
            .insert(ControlPaneFlags::OFF);
    }

    /// Advances both cursors past newly unread bytes while output is ignored.
    /// Each unread count must be measured against its corresponding cursor.
    pub(super) fn discard_new_data(&mut self, unread: usize, queued_unread: usize) {
        self.offset
            .advance(unread, usize::MAX);
        self.queued
            .advance(queued_unread, usize::MAX);
    }
}

/// The control objects one client owns, in id order.
///
/// Upstream embedded an RB node in each object and released it by hand. Here
/// the registry is the only owner: the pending queue holds pane ids, while
/// callers borrow a pane only for the turn in which they found it.
///
/// Id order is what the discard and teardown walks used to get from the tree,
/// and nothing beyond those walks depends on it. Entries are therefore kept
/// sorted, which also keeps lookups logarithmic.
#[derive(Debug)]
struct ControlRegistry<K, T> {
    entries: Vec<(K, T)>,
}

impl<K: Copy + Ord, T> ControlRegistry<K, T> {
    fn slot(&self, key: K) -> Result<usize, usize> {
        self.entries
            .binary_search_by_key(&key, |(key, _)| *key)
    }

    /// Borrows a registered entry without extending its lifetime, or `None`
    /// when the key has not been registered or has been forgotten.
    fn get(&self, key: K) -> Option<&T> {
        let slot = self
            .slot(key)
            .ok()?;
        self.entries
            .get(slot)
            .map(|(_, value)| value)
    }

    /// Mutably borrows one entry while preserving sorted key order; absent
    /// keys return `None` and never create an object.
    fn get_mut(&mut self, key: K) -> Option<&mut T> {
        let slot = self
            .slot(key)
            .ok()?;
        self.entries
            .get_mut(slot)
            .map(|(_, value)| value)
    }

    /// Takes ownership of `value` under its own id.
    ///
    /// An id that is already registered keeps and returns its existing entry.
    fn register(&mut self, key: K, value: T) -> &mut T {
        let slot = match self.slot(key) {
            Ok(slot) => slot,
            Err(slot) => {
                self.entries
                    .insert(slot, (key, value));
                slot
            }
        };
        &mut self.entries[slot].1
    }

    /// Releases the entry held under `id`, if there is one.
    fn forget(&mut self, key: K) {
        if let Ok(slot) = self.slot(key) {
            drop(
                self.entries
                    .remove(slot),
            );
        }
    }

    /// Hands every entry to the caller and leaves the registry empty, so the
    /// objects can be taken apart in a definite order before they are released.
    fn take_all(&mut self) -> Vec<(K, T)> {
        mem::take(&mut self.entries)
    }
}

impl<K, T> Default for ControlRegistry<K, T> {
    /// Starts an empty owner table with no registered pane/window objects.
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

/// Owned notifications in arrival order, held until the outer command guard closes.
/// Mirrors the deferred `struct control_line` queue in `control.c`.
type DeferredLines = VecDeque<ControlLine>;

/// Guard-scoped notifications and the budget charged by queued reply blocks.
/// Owns the deferred FIFO and the guard depth from `struct control_state`;
/// queued-byte accounting is separate from endpoint-buffered bytes and changes
/// only when reply blocks are admitted or retired.
#[derive(Default)]
pub(super) struct ControlReplyBuffer {
    guard_depth: usize,
    deferred: DeferredLines,
    queued_reply_bytes: usize,
}

impl ControlReplyBuffer {
    /// Budget bytes charged by queued reply blocks, excluding deferred notifications and endpoint bytes.
    pub(super) fn queued_bytes(&self) -> usize {
        self.queued_reply_bytes
    }
    fn charge(&mut self, line: &ControlLine) {
        self.queued_reply_bytes += line.charge();
    }
    /// Releases a retired block's charge, flooring the budget at zero as in
    /// `control_free_block()`; it does not release the line itself.
    fn refund(&mut self, line: &ControlLine) {
        self.queued_reply_bytes = self
            .queued_reply_bytes
            .saturating_sub(line.charge());
    }
    fn clear_queued(&mut self) {
        self.queued_reply_bytes = 0;
    }
    /// Whether notifications must remain deferred until all nested command guards close.
    pub(super) fn guard_open(&self) -> bool {
        self.guard_depth != 0
    }
    /// Opens another guard level after its `%begin` line is written; does not flush deferred lines.
    pub(super) fn begin_guard(&mut self) {
        self.guard_depth += 1;
    }
    /// Closes one guard level and reports whether deferred notifications may
    /// flush. An unmatched close leaves the depth at zero.
    pub(super) fn end_guard(&mut self) -> bool {
        if self.guard_depth > 0 {
            self.guard_depth -= 1;
        }
        !self.guard_open()
    }
    /// Takes ownership of a notification at the FIFO tail while a command guard prevents delivery.
    pub(super) fn defer(&mut self, line: ControlLine) {
        self.deferred
            .push_back(line);
    }
    /// Transfers the deferred FIFO for delivery after the outer closing guard; leaves it empty.
    pub(super) fn take_deferred(&mut self) -> DeferredLines {
        mem::take(&mut self.deferred)
    }
    #[cfg(soma_internal_resource_probe)]
    fn deferred_lines(&self) -> impl Iterator<Item = &ControlLine> {
        self.deferred
            .iter()
    }
}

/// Lifecycle state advanced only by the control transport's owning turn.
#[derive(Default)]
pub(super) struct ControlTransportState {
    read_ready: bool,
    read_eof_pending: bool,
    lifecycle: ControlLifecycle,
}

impl ControlTransportState {
    /// Whether the initial command has enabled endpoint reads.
    pub(crate) fn read_ready(&self) -> bool {
        self.read_ready
    }

    /// Records whether the transport may begin reading its endpoint.
    pub(crate) fn set_read_ready(&mut self, read_ready: bool) {
        self.read_ready = read_ready;
    }

    /// Records an EOF request for the next transport dispatch.
    pub(crate) fn set_read_eof_pending(&mut self, read_eof_pending: bool) {
        self.read_eof_pending = read_eof_pending;
    }

    /// Consumes the deferred EOF request, leaving no pending exit.
    pub(crate) fn take_read_eof_pending(&mut self) -> bool {
        mem::take(&mut self.read_eof_pending)
    }

    /// Admission/close stage advanced only on the endpoint owner's turn.
    pub(super) fn lifecycle(&self) -> ControlLifecycle {
        self.lifecycle
    }

    /// Records the admission or close stage committed by the transport owner.
    pub(crate) fn set_lifecycle(&mut self, lifecycle: ControlLifecycle) {
        self.lifecycle = lifecycle;
    }

    /// Records the first close request, distinguishing pending admission from active endpoints.
    /// Returns false once closing was already requested, so monitor removal and read gating run once.
    pub(super) fn request_close(&mut self) -> bool {
        if matches!(
            self.lifecycle,
            ControlLifecycle::CloseRequested | ControlLifecycle::Closing | ControlLifecycle::CloseUnopened
        ) {
            return false;
        }
        self.lifecycle = if self.lifecycle == ControlLifecycle::OpenPending {
            ControlLifecycle::CloseUnopened
        } else {
            ControlLifecycle::CloseRequested
        };
        true
    }
}

/// One production-order barrier: source bytes still held by a pane, or an
/// owned reply line. Mirrors the size/line alternatives of `struct control_block`.
#[derive(Debug)]
pub(super) enum ControlBlockKind {
    Output {
        remaining: usize,
    },
    Reply(ControlLine),
}

/// Monotonically allocated block identity, stable across removals from the
/// client queue and shared with the owning pane's queue.
pub(super) type ControlBlockSequence = u64;
/// The sole owner of blocks, kept in protocol production order.
type ControlBlocks = VecDeque<(ControlBlockSequence, ControlBlock)>;

/// A control client's requested size for one window.
/// Mirrors `struct control_window` dimensions in character cells; the registry
/// supplies the window ID and owns the request for the client's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlWindowSize {
    /// Requested window width in character cells.
    pub width: u32,
    /// Requested window height in character cells.
    pub height: u32,
}

/// Sole owner of this client's pane cursors, replacing upstream `control_panes`.
type ControlPanes = ControlRegistry<PaneId, Box<ControlPane>>;
/// Per-client window-size requests, replacing upstream `control_windows`.
type ControlWindows = ControlRegistry<WindowId, ControlWindowSize>;

/// The age check's committed pause or requested client exit; the caller emits
/// `%pause %pane` only for the former. Mirrors `control_check_age()` outcomes.
pub(super) enum AgedOutput {
    Paused,
    Exiting,
}

/// A client-owned output barrier timestamped in monotonic milliseconds.
/// Mirrors `struct control_block`; pane queues borrow its sequence, not ownership.
#[derive(Debug)]
pub(super) struct ControlBlock {
    kind: ControlBlockKind,
    created_at: u64,
}

impl ControlBlock {
    /// Monotonic creation time in milliseconds, used for oldest-block age backpressure.
    pub(super) fn created_at(&self) -> u64 {
        self.created_at
    }

    /// Reads remaining source bytes from a pane-output block; passing a reply
    /// violates the invariant that pane queues contain only output sequences.
    pub(super) fn output_size(&self) -> usize {
        let ControlBlockKind::Output {
            remaining,
        } = self.kind
        else {
            unreachable!("a pane block always refers to output")
        };
        remaining
    }
}

impl ControlState {
    /// Allocates empty client-owned protocol state; transport installs descriptors and the monitor separately.
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Writes a reply or queues it behind pane data; returns false at the reply budget boundary.
    pub(super) fn write_line(&mut self, name: &[u8], pid: i32, line: ControlLine) -> bool {
        let probe_before = imp::measure(|| self.write_queue_bytes());
        let size = self.write_queue_bytes()
            + self
                .replies
                .queued_bytes()
            + line.charge();
        if size >= CONTROL_MAXIMUM_REPLY_BUFFER {
            soma_platform::log_debug!(
                "control_check_reply_buffer: {}: {size} bytes of replies buffered",
                LogBytes::new(name)
            );
            return false;
        }
        let line_bytes = line.as_bytes();
        let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
        if !self.has_blocks() {
            soma_platform::log_debug!(
                "control_write_line: {}: writing line: {}",
                LogBytes::new(name),
                LogBytes::new(logged_line)
            );
            self.queue_bytes(line_bytes);
            self.queue_bytes(b"\n");
        } else {
            soma_platform::log_debug!(
                "control_write_line: {}: storing line: {}",
                LogBytes::new(name),
                LogBytes::new(logged_line)
            );
            self.append_block(ControlBlockKind::Reply(line));
        }
        imp::observe_control_queue(pid, "control_write_line", probe_before, || self.write_queue_bytes());
        self.request_encode();
        true
    }

    /// Flushes only replies whose preceding pane blocks have been consumed.
    pub(super) fn flush_all_blocks(&mut self, name: &[u8], pid: i32) {
        let probe_before = imp::measure(|| self.write_queue_bytes());
        while let Some(line) = self.take_ready_reply() {
            let bytes = line.as_bytes();
            let logged_line = c_string_bytes(&bytes[..control_log_precision(bytes.len()) as usize]);
            soma_platform::log_debug!(
                "control_flush_all_blocks: {}: flushing line: {}",
                LogBytes::new(name),
                LogBytes::new(logged_line)
            );
            self.queue_bytes(bytes);
            self.queue_bytes(b"\n");
        }
        imp::observe_control_queue(pid, "control_flush_all_blocks", probe_before, || self.write_queue_bytes());
    }

    /// Appends one complete pane-output message with its protocol newline.
    pub(super) fn write_data(&mut self, name: &[u8], pid: i32, message: OutputMessage) {
        let probe_before = imp::measure(|| self.write_queue_bytes());
        let bytes = message.as_bytes();
        let logged_message = c_string_bytes(&bytes[..control_log_precision(bytes.len()) as usize]);
        soma_platform::log_debug!(
            "control_write_data: {}: {}",
            LogBytes::new(name),
            LogBytes::new(logged_message)
        );
        let mut bytes = message.into_bytes();
        bytes.push(b'\n');
        self.queue_bytes(&bytes);
        imp::observe_control_queue(pid, "control_write_data", probe_before, || self.write_queue_bytes());
    }

    /// Applies age backpressure to the oldest block; the caller commits any client exit.
    pub(super) fn check_age(&mut self, pane: PaneId, name: &[u8], pause_age: Option<u32>) -> Option<AgedOutput> {
        let sequence = self
            .pane(pane)?
            .first_block()?;
        let block_time = self
            .block(sequence)
            .created_at();
        let now = get_timer();
        if block_time >= now {
            return None;
        }
        let age = now - block_time;
        soma_platform::log_debug!("control_check_age: {}: {pane} is {age} behind", LogBytes::new(name));
        if let Some(pause_age) = pause_age {
            if age < u64::from(pause_age) {
                return None;
            }
            self.pane_mut(pane)
                .expect("aged control pane is registered")
                .pause();
            self.discard_pane_output(pane);
            return Some(AgedOutput::Paused);
        }
        if age < CONTROL_MAXIMUM_AGE {
            return None;
        }
        Some(AgedOutput::Exiting)
    }

    /// Borrows the owning turn's admission, read-ready and deferred EOF state.
    pub(super) fn transport(&self) -> &ControlTransportState {
        &self.transport
    }
    /// Mutably borrows lifecycle flags; the transport alone advances admission and close stages.
    pub(super) fn transport_mut(&mut self) -> &mut ControlTransportState {
        &mut self.transport
    }
    /// Borrows guard depth, deferred notifications and the queued-reply budget for this client.
    pub(super) fn replies(&self) -> &ControlReplyBuffer {
        &self.replies
    }
    /// Exclusively borrows reply accounting without changing endpoint or pane-output queues.
    pub(super) fn replies_mut(&mut self) -> &mut ControlReplyBuffer {
        &mut self.replies
    }
    /// Reply lines in block order; `None` marks a pane-output barrier.
    pub(super) fn reply_blocks(&self) -> impl Iterator<Item = Option<&ControlLine>> {
        self.blocks
            .iter()
            .map(|(_, block)| match &block.kind {
                ControlBlockKind::Reply(line) => Some(line),
                ControlBlockKind::Output {
                    ..
                } => None,
            })
    }
    /// Borrowed read owner, absent for an unidentified direction; `-CC` shares it with output.
    pub(super) fn read_endpoint(&self) -> Option<&ControlEndpoint> {
        self.read_endpoint
            .as_ref()
    }
    /// Borrowed output sink, which may be pollable, immediate, or unavailable.
    pub(super) fn output(&self) -> &ControlOutput {
        &self.output
    }

    /// Takes endpoint ownership during startup, assigning read before output as in `control_start()`.
    pub(super) fn install_endpoints(&mut self, read: Option<ControlEndpoint>, output: ControlOutput) {
        self.read_endpoint = read;
        self.output = output;
    }

    /// Non-owning identity of the subscription monitor whose teardown belongs to this state.
    pub(super) fn monitor(&self) -> Option<MonitorKey> {
        self.subs
    }
    /// Records a newly created subscription monitor before the client starts receiving control commands.
    pub(super) fn install_monitor(&mut self, monitor: MonitorKey) {
        self.subs = Some(monitor);
    }
    /// Transfers monitor teardown responsibility once, so destruction runs outside client registry borrows.
    pub(super) fn take_monitor(&mut self) -> Option<MonitorKey> {
        self.subs
            .take()
    }

    /// Requests writable endpoint service, or records deferred encoding when
    /// no pollable output endpoint exists. It does not encode data inline.
    pub(super) fn request_encode(&mut self) {
        match self
            .output
            .endpoint()
        {
            Some(endpoint) => endpoint
                .borrow_mut()
                .request_writable(),
            None => self.encode_requested = true,
        }
    }

    /// Consumes the deferred encoding request for an output sink without a pollable endpoint.
    pub(super) fn take_encode_request(&mut self) -> bool {
        mem::take(&mut self.encode_requested)
    }
    /// Whether production-order barriers still retain pane source bytes or owned replies.
    pub(super) fn has_blocks(&self) -> bool {
        !self
            .blocks
            .is_empty()
    }
    /// Number of panes in the encoding schedule, used to divide the available write budget.
    pub(super) fn pending_count(&self) -> usize {
        self.pending_panes
            .len()
    }
    /// Snapshots a scheduling entry; returns `None` past the current queue.
    /// Removing an entry shifts later panes into its index.
    pub(super) fn pending_pane(&self, index: usize) -> Option<PaneId> {
        self.pending_panes
            .get(index)
            .copied()
    }

    /// Reports whether the global queue starts with a reply rather than an
    /// output barrier; only that prefix can be flushed without reordering.
    pub(super) fn has_ready_reply(&self) -> bool {
        matches!(
            self.reply_blocks()
                .next(),
            Some(Some(_))
        )
    }

    /// Removes and refunds the first reply only if no earlier pane block
    /// remains. Returns `None` at an output barrier or an empty queue.
    pub(super) fn take_ready_reply(&mut self) -> Option<ControlLine> {
        if !self.has_ready_reply() {
            return None;
        }
        let sequence = self
            .blocks
            .front()
            .expect("ready reply is first")
            .0;
        let ControlBlockKind::Reply(line) = self
            .remove_block(sequence)
            .kind
        else {
            unreachable!()
        };
        Some(line)
    }

    /// Commits newly queued bytes and their block to both production-order queues.
    /// The pane must be registered. Returns whether it newly joined the pending
    /// queue; `unread` is measured at its queued cursor, `size` is admitted bytes.
    pub(super) fn queue_pane_output(&mut self, pane: PaneId, unread: usize, size: usize) -> bool {
        let control_pane = self
            .pane_mut(pane)
            .expect("output pane is registered");
        control_pane
            .queued
            .advance(unread, size);
        let sequence = self.append_block(ControlBlockKind::Output {
            remaining: size,
        });
        let control_pane = self
            .pane_mut(pane)
            .expect("output pane is registered");
        control_pane
            .blocks
            .push_back(sequence);
        let became_pending = !control_pane.pending;
        self.queue_pending_pane(pane);
        became_pending
    }

    /// Advances the sent cursor, retiring the pane and global block together when fully consumed.
    /// `sequence` must be the pane's first output block and `size` must not
    /// exceed its remaining bytes. Returns true only when the block retires.
    pub(super) fn consume_pane_output(
        &mut self,
        pane: PaneId,
        sequence: ControlBlockSequence,
        offset: PaneBufferOffset,
        size: usize,
    ) -> bool {
        self.pane_mut(pane)
            .expect("pending pane is registered")
            .offset = offset;
        let position = self.block_position(sequence);
        let block = &mut self.blocks[position].1;
        let ControlBlockKind::Output {
            remaining,
        } = &mut block.kind
        else {
            unreachable!("a pane block always refers to output")
        };
        *remaining -= size;
        if *remaining != 0 {
            return false;
        }
        self.pane_mut(pane)
            .expect("pending pane is registered")
            .blocks
            .pop_front()
            .expect("completed block is first for its pane");
        self.remove_block(sequence);
        true
    }

    /// Visits each owned endpoint once; the callback may touch only that endpoint.
    pub fn visit_endpoints(&self, mut visit: impl FnMut(&mut NativeEndpoint) -> bool) -> bool {
        for endpoint in self.endpoints() {
            if visit(&mut endpoint.borrow_mut()) {
                return true;
            }
        }
        false
    }

    /// Owns a new barrier at the tail, assigning its sequence and creation
    /// time and charging reply bytes once. Pane callers separately link the ID.
    pub(super) fn append_block(&mut self, kind: ControlBlockKind) -> ControlBlockSequence {
        let sequence = self.next_block_sequence;
        self.next_block_sequence += 1;
        if let ControlBlockKind::Reply(line) = &kind {
            self.replies
                .charge(line);
        }
        self.blocks
            .push_back((
                sequence,
                ControlBlock {
                    kind,
                    created_at: get_timer(),
                },
            ));
        sequence
    }

    /// Finds a live sequence in the sorted queue; pane-held identities must
    /// remain registered until their pane queue entry is retired.
    fn block_position(&self, sequence: ControlBlockSequence) -> usize {
        self.blocks
            .binary_search_by_key(&sequence, |(sequence, _)| *sequence)
            .expect("control pane refers to a missing block")
    }

    /// Borrows a client-owned block while its sequence remains referenced by a pane queue.
    ///
    /// # Panics
    /// Panics if the sequence has already retired or belongs to another client.
    pub(super) fn block(&self, sequence: ControlBlockSequence) -> &ControlBlock {
        let position = self.block_position(sequence);
        &self.blocks[position].1
    }

    /// Transfers a live block out of the global owner and refunds its reply
    /// charge, if any. The caller must also retire any pane reference to it.
    /// Port of the ownership/budget portion of `control_free_block()`.
    pub(super) fn remove_block(&mut self, sequence: ControlBlockSequence) -> ControlBlock {
        let position = self.block_position(sequence);
        let (_, block) = self
            .blocks
            .remove(position)
            .expect("the block position came from this queue");
        if let ControlBlockKind::Reply(line) = &block.kind {
            self.replies
                .refund(line);
        }
        block
    }

    /// Adds a registered pane to the scheduling tail exactly once, committing
    /// its pending flag with queue membership.
    pub(super) fn queue_pending_pane(&mut self, pane_id: PaneId) {
        let pane = self
            .panes
            .get_mut(pane_id)
            .expect("pending pane is registered");
        if pane.pending {
            return;
        }
        self.pending_panes
            .push_back(pane_id);
        pane.pending = true;
    }

    /// Removes a known pending index and clears its registered pane's flag.
    /// Later entries shift left, so a scheduling walk must recheck this index.
    pub(super) fn remove_pending_pane(&mut self, index: usize) {
        let pane_id = self
            .pending_panes
            .remove(index)
            .expect("pending pane index came from this queue");
        self.panes
            .get_mut(pane_id)
            .expect("pending pane is registered")
            .pending = false;
    }

    /// Borrows a pane tracked by this control client.
    pub(super) fn pane(&self, pane: PaneId) -> Option<&ControlPane> {
        self.panes
            .get(pane)
            .map(Box::as_ref)
    }

    /// Mutably borrows a pane tracked by this control client.
    pub(super) fn pane_mut(&mut self, pane: PaneId) -> Option<&mut ControlPane> {
        self.panes
            .get_mut(pane)
            .map(Box::as_mut)
    }

    /// Returns the tracked pane, creating it at the pane's current buffer offset when absent.
    pub(super) fn ensure_pane(&mut self, pane: PaneId, offset: PaneBufferOffset) -> &mut ControlPane {
        if self
            .panes
            .get(pane)
            .is_none()
        {
            let control_pane = Box::new(ControlPane {
                offset,
                queued: offset,
                flags: ControlPaneFlags::empty(),
                pending: false,
                blocks: VecDeque::new(),
            });
            self.panes
                .register(pane, control_pane);
        }
        self.pane_mut(pane)
            .expect("the control pane was just ensured")
    }

    /// Records this client's requested size for a window.
    pub fn set_window_size(&mut self, window: WindowId, size: ControlWindowSize) {
        *self
            .windows
            .register(window, size) = size;
    }

    /// Returns this client's requested size for a window.
    pub fn window_size(&self, window: WindowId) -> Option<ControlWindowSize> {
        self.windows
            .get(window)
            .copied()
    }

    /// Clears this client's requested size for a window.
    pub fn clear_window_size(&mut self, window: WindowId) {
        self.windows
            .forget(window);
    }

    /// Retires all output barriers owned by this pane from both queues without
    /// touching other panes or replies. Missing panes are a no-op; cursors and
    /// pending membership are unchanged. Port of `control_discard_pane()`.
    pub(super) fn discard_pane_output(&mut self, pane: PaneId) {
        while let Some(sequence) = self
            .pane_mut(pane)
            .and_then(|control_pane| {
                control_pane
                    .blocks
                    .pop_front()
            })
        {
            self.remove_block(sequence);
        }
    }

    /// Removes every tracked pane cursor after releasing its queued output blocks.
    pub fn reset_offsets(&mut self) {
        // Pane queues hold ids into the client-owned block queue, so their blocks
        // are removed from the owner before each pane is released.
        let panes = self
            .panes
            .take_all();
        for (_, mut pane) in panes {
            while let Some(sequence) = pane
                .blocks
                .pop_front()
            {
                self.remove_block(sequence);
            }
        }
        self.pending_panes
            .clear();
    }

    /// Discards queued pane output and stops further endpoint reads.
    pub fn discard(&mut self) {
        // The panes stay registered; only the output they have queued goes.
        let pane_ids: Vec<PaneId> = self
            .panes
            .entries
            .iter()
            .map(|(pane, _)| *pane)
            .collect();
        for pane in pane_ids {
            self.discard_pane_output(pane);
        }
        if let Some(read) = &self.read_endpoint {
            read.borrow_mut()
                .set_read_enabled(false);
        }
    }

    /// Discards pane output and every queued reply block.
    pub fn discard_all(&mut self) {
        self.discard();
        self.blocks
            .clear();
        self.replies
            .clear_queued();
    }

    /// Reports whether every control block and endpoint write has drained.
    pub fn all_done(&self) -> bool {
        if !self
            .blocks
            .is_empty()
        {
            return false;
        }
        self.write_queue_bytes() == 0
    }

    /// Counts encoded bytes still buffered by the pollable endpoint, not
    /// source bytes in pane blocks. Immediate output has no endpoint queue.
    pub(super) fn write_queue_bytes(&self) -> usize {
        match self
            .output
            .endpoint()
        {
            Some(endpoint) => endpoint
                .borrow()
                .pending_write_bytes(),
            None => 0,
        }
    }

    /// Sends borrowed protocol bytes unchanged to the owned sink; immediate failures are reported on dispatch.
    pub(super) fn queue_bytes(&mut self, bytes: &[u8]) {
        self.output
            .queue_bytes(bytes);
    }

    /// Visits read then write ownership, omitting a duplicate write handle
    /// when `-CC` shares the same endpoint between both directions.
    pub(super) fn endpoints(&self) -> impl Iterator<Item = &ControlEndpoint> {
        let read = self
            .read_endpoint
            .as_ref();
        let write = self
            .output
            .endpoint()
            .filter(|write| !read.is_some_and(|read| read.shares_owner(write)));
        read.into_iter()
            .chain(write)
    }

    /// Reports the first close failure to stderr once per control state;
    /// later close attempts do not duplicate the diagnostic.
    pub(super) fn report_close_failure(&mut self, error: &EndpointCloseError) {
        if !self.close_failure_reported {
            eprintln!("control endpoint close failed: {error:?}");
            self.close_failure_reported = true;
        }
    }
}

#[cfg(soma_internal_resource_probe)]
impl ControlState {
    /// Counts deferred and queued reply payload/storage once each, excluding
    /// pane-owned bytes and payload already handed to an endpoint.
    pub(super) fn owned_payload(&self) -> (usize, usize) {
        self.replies
            .deferred_lines()
            .chain(
                self.reply_blocks()
                    .flatten(),
            )
            .fold((0, 0), |(bytes, storage), line| {
                (
                    bytes
                        + line
                            .as_bytes()
                            .len(),
                    storage + line.capacity(),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use soma_kernel::pane_id::PaneId;

    use super::{ControlBlockKind, ControlPane, ControlPaneFlags, ControlState, PaneBufferOffset};
    use crate::control_replies::ControlLine;

    fn control_line(bytes: &[u8]) -> ControlLine {
        ControlLine::new(|line| line.bytes(bytes))
    }

    fn push_reply(state: &mut ControlState, bytes: Vec<u8>) -> u64 {
        push_control_line(state, control_line(&bytes))
    }

    fn push_control_line(state: &mut ControlState, line: ControlLine) -> u64 {
        state.append_block(ControlBlockKind::Reply(line))
    }

    mod output_order {
        use super::{ControlBlockKind, ControlState, PaneBufferOffset, PaneId, push_reply};

        /// Given many panes and replies, when queues grow and are discarded, then charges and pending state clear.
        #[test]
        fn growing_queues_keep_blocks_and_release_reply_charges() {
            // Given
            let mut state = ControlState::new();
            let mut sequences = Vec::new();
            for id in 0..128 {
                let pane = PaneId::new(id);
                state.ensure_pane(pane, PaneBufferOffset::new(0));
                assert!(state.queue_pane_output(pane, 3, 3));
                sequences.push(push_reply(&mut state, b"reply-\xff".to_vec()));
            }

            // When / Then
            assert_eq!(
                state
                    .pending_panes
                    .len(),
                128
            );
            assert_eq!(
                state
                    .replies()
                    .queued_bytes(),
                128 * (b"reply-\xff".len() + 1)
            );
            for sequence in sequences {
                let block = state.remove_block(sequence);
                let ControlBlockKind::Reply(line) = block.kind else {
                    panic!("reply changed block kind");
                };
                assert_eq!(line.as_bytes(), b"reply-\xff");
            }
            assert_eq!(
                state
                    .replies()
                    .queued_bytes(),
                0
            );
            state.discard_all();
            assert!(state.all_done());
        }

        /// Given two pending panes and intervening replies, when one pane is discarded, then other blocks keep their order.
        #[test]
        fn discarding_one_pane_preserves_other_output_and_reply_charges() {
            // Given
            let mut state = ControlState::new();
            let discarded = PaneId::new(7);
            let retained = PaneId::new(9);
            let first = state.append_block(ControlBlockKind::Output {
                remaining: 12,
            });
            state
                .ensure_pane(discarded, PaneBufferOffset::new(0))
                .blocks
                .push_back(first);
            let reply = push_reply(&mut state, b"%window-add @1".to_vec());
            let last = state.append_block(ControlBlockKind::Output {
                remaining: 24,
            });
            state
                .ensure_pane(retained, PaneBufferOffset::new(0))
                .blocks
                .push_back(last);
            state.queue_pending_pane(discarded);
            state.queue_pending_pane(retained);

            // When
            state.discard_pane_output(discarded);

            // Then
            assert_eq!(
                state
                    .blocks
                    .iter()
                    .map(|(sequence, _)| *sequence)
                    .collect::<Vec<_>>(),
                [reply, last]
            );
            assert_eq!(
                state
                    .replies()
                    .queued_bytes(),
                b"%window-add @1".len() + 1
            );
            assert!(
                state
                    .pane(discarded)
                    .unwrap()
                    .blocks
                    .is_empty()
            );
            assert_eq!(
                state
                    .pane(retained)
                    .unwrap()
                    .blocks
                    .front(),
                Some(&last)
            );
            assert_eq!(state.pending_panes, [discarded, retained]);
            state.discard_all();
            assert!(state.all_done());
            assert_eq!(
                state
                    .replies()
                    .queued_bytes(),
                0
            );
        }
    }

    #[test]
    fn an_output_block_carries_no_line() {
        let mut state = ControlState::new();
        let sequence = state.append_block(ControlBlockKind::Output {
            remaining: 12,
        });
        let block = state.block(sequence);
        assert!(matches!(
            &block.kind,
            ControlBlockKind::Output {
                remaining: 12
            }
        ));
    }

    #[test]
    fn a_block_gives_up_its_line_once_and_keeps_the_bytes_intact() {
        let mut state = ControlState::new();
        let sequence = push_reply(&mut state, b"%begin 1 2 3".to_vec());
        let block = state.remove_block(sequence);
        let ControlBlockKind::Reply(line) = block.kind else {
            panic!("reply was stored as output")
        };
        assert_eq!(line.as_bytes(), b"%begin 1 2 3");
    }

    #[test]
    fn freeing_a_block_that_still_holds_its_line_refunds_the_charge() {
        let mut state = ControlState::new();
        let sequence = push_reply(&mut state, b"%output %1 hi".to_vec());
        assert_eq!(
            state
                .replies()
                .queued_bytes(),
            b"%output %1 hi".len() + 1
        );
        state.remove_block(sequence);
        assert_eq!(
            state
                .replies()
                .queued_bytes(),
            0
        );
        assert!(
            state
                .blocks
                .is_empty()
        );
    }

    #[test]
    fn removing_a_middle_block_keeps_the_remaining_global_order() {
        let mut state = ControlState::new();
        let first = state.append_block(ControlBlockKind::Output {
            remaining: 8,
        });
        let removed = state.append_block(ControlBlockKind::Output {
            remaining: 16,
        });
        let last = state.append_block(ControlBlockKind::Output {
            remaining: 32,
        });
        state.remove_block(removed);
        let sequences: Vec<u64> = state
            .blocks
            .iter()
            .map(|(sequence, _)| *sequence)
            .collect();
        assert_eq!(sequences, [first, last]);
    }

    #[test]
    fn pending_pane_iteration_rechecks_the_index_after_removing_the_current_pane() {
        let mut state = ControlState::new();
        for pane in [7, 9, 11] {
            let pane_id = PaneId::new(pane);
            state
                .panes
                .register(
                    pane_id,
                    Box::new(ControlPane {
                        offset: PaneBufferOffset::new(0),
                        queued: PaneBufferOffset::new(0),
                        flags: ControlPaneFlags::empty(),
                        pending: false,
                        blocks: VecDeque::new(),
                    }),
                );
        }
        state.queue_pending_pane(PaneId::new(7));
        state.queue_pending_pane(PaneId::new(9));
        state.queue_pending_pane(PaneId::new(11));
        state.queue_pending_pane(PaneId::new(7));
        assert_eq!(
            state
                .pending_panes
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            [PaneId::new(7), PaneId::new(9), PaneId::new(11)]
        );

        let mut visited = Vec::new();
        let mut index = 0;
        while index
            < state
                .pending_panes
                .len()
        {
            let pane = state.pending_panes[index];
            visited.push(pane);
            if pane == PaneId::new(9) {
                index += 1;
            } else {
                state.remove_pending_pane(index);
            }
        }
        assert_eq!(visited, [PaneId::new(7), PaneId::new(9), PaneId::new(11)]);
        assert_eq!(
            state
                .pending_panes
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            [PaneId::new(9)]
        );
        assert!(
            !state
                .panes
                .get(PaneId::new(7))
                .unwrap()
                .pending
        );
        assert!(
            state
                .panes
                .get(PaneId::new(9))
                .unwrap()
                .pending
        );
        assert!(
            !state
                .panes
                .get(PaneId::new(11))
                .unwrap()
                .pending
        );
        state.remove_pending_pane(0);
        assert!(
            state
                .pending_panes
                .is_empty()
        );
        assert!(
            !state
                .panes
                .get(PaneId::new(9))
                .unwrap()
                .pending
        );
    }

    #[test]
    fn deferred_notifications_are_released_with_the_state_that_owns_them() {
        let mut state = ControlState::new();
        state
            .replies_mut()
            .defer(control_line(b"%window-add @1"));
        state
            .replies_mut()
            .defer(control_line(b"%unlinked-window-add @2"));
        let flushed: Vec<ControlLine> = state
            .replies_mut()
            .take_deferred()
            .into_iter()
            .collect();
        assert_eq!(flushed[0].as_bytes(), b"%window-add @1");
        assert_eq!(flushed[1].as_bytes(), b"%unlinked-window-add @2");
        assert!(
            state
                .replies_mut()
                .take_deferred()
                .is_empty()
        );
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn every_line_a_control_client_still_holds_is_counted_once_with_its_storage() {
        let mut state = ControlState::new();
        assert_eq!(state.owned_payload(), (0, 0));
        let deferred = control_line(b"%window-add @1");
        let queued = b"%begin 1 2 3".to_vec();
        let expected = (
            deferred
                .as_bytes()
                .len()
                + queued.len(),
            deferred.capacity() + queued.capacity(),
        );
        state
            .replies_mut()
            .defer(deferred);
        push_reply(&mut state, queued);
        assert_eq!(state.owned_payload(), expected);
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_deferred_line_handed_to_a_block_is_not_counted_on_both_sides() {
        let mut state = ControlState::new();
        state
            .replies_mut()
            .defer(control_line(b"%window-add @1"));
        let held = state.owned_payload();
        let line = state
            .replies_mut()
            .take_deferred()
            .pop_front()
            .expect("line was deferred");
        push_control_line(&mut state, line);
        assert_eq!(state.owned_payload(), held);
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn an_output_block_leaves_its_bytes_to_the_pane_that_still_holds_them() {
        let mut state = ControlState::new();
        state.append_block(ControlBlockKind::Output {
            remaining: 4096,
        });
        assert_eq!(state.owned_payload(), (0, 0));
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn flushing_and_finalising_release_every_line_the_client_held() {
        let mut state = ControlState::new();
        state
            .replies_mut()
            .defer(control_line(b"%window-add @1"));
        let sequence = push_reply(&mut state, b"%begin 1 2 3".to_vec());
        state.remove_block(sequence);
        assert_eq!(
            state
                .replies()
                .queued_bytes(),
            0
        );
        assert_eq!(state.owned_payload(), (14, 14));
    }
}
