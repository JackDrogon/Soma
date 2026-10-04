use std::collections::VecDeque;
use std::mem;

use crate::app::endpoint::{EndpointCloseError, NativeEndpoint};
use crate::app::log::LogBytes;
use crate::app::tmux::get_timer;
use crate::mux::window::PaneBufferOffset;
use crate::mux::{PaneId, WindowId};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::probe;

use super::output::{AgedOutput, OutputMessage};
use super::reply::{ControlLine, ControlReplyBuffer, control_log_precision};
use super::transport::{ControlEndpoint, ControlOutput, ControlTransportState};

pub(super) const CONTROL_MAXIMUM_REPLY_BUFFER: usize = 64 * 1024 * 1024;
const CONTROL_MAXIMUM_AGE: u64 = 300000;

/// Per-client state for control framing, pane output and endpoint flow.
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
    /// The monitor set this client's `%subscribe` requests go through, taken
    /// when it is torn down so no later teardown destroys it twice.
    subs: Option<crate::mux::model::MonitorKey>,
    replies: ControlReplyBuffer,
}

#[derive(Debug)]
pub(super) enum ControlBlockKind {
    Output {
        remaining: usize,
    },
    Reply(ControlLine),
}

#[derive(Debug)]
pub(super) struct ControlBlock {
    kind: ControlBlockKind,
    created_at: u64,
}

impl ControlBlock {
    pub(super) fn created_at(&self) -> u64 {
        self.created_at
    }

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

pub(super) type ControlBlockSequence = u64;
/// The sole owner of blocks, kept in protocol production order.
pub(super) type ControlBlocks = VecDeque<(ControlBlockSequence, ControlBlock)>;

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct ControlPaneFlags: u8 {
        const OFF = 1 << 0;
        const PAUSED = 1 << 1;
    }
}

pub(super) struct ControlPane {
    offset: PaneBufferOffset,
    queued: PaneBufferOffset,
    flags: ControlPaneFlags,
    pending: bool,
    blocks: VecDeque<ControlBlockSequence>,
}

impl ControlPane {
    pub(super) fn offset(&self) -> PaneBufferOffset {
        self.offset
    }
    pub(super) fn queued(&self) -> PaneBufferOffset {
        self.queued
    }
    pub(super) fn flags(&self) -> ControlPaneFlags {
        self.flags
    }
    pub(super) fn first_block(&self) -> Option<ControlBlockSequence> {
        self.blocks
            .front()
            .copied()
    }

    pub(super) fn reset_offset(&mut self, offset: PaneBufferOffset) {
        self.offset = offset;
        self.queued = offset;
    }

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

    pub(super) fn turn_off(&mut self, offset: PaneBufferOffset) {
        self.reset_offset(offset);
        self.flags
            .insert(ControlPaneFlags::OFF);
    }

    pub(super) fn discard_new_data(&mut self, unread: usize, queued_unread: usize) {
        self.offset
            .advance(unread, usize::MAX);
        self.queued
            .advance(queued_unread, usize::MAX);
    }
}

/// A control client's requested size for one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ControlWindowSize {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// One control client's read position and whether it currently blocks pane input.
#[derive(Clone, Copy, Default)]
pub(crate) struct PaneReadState {
    pub(crate) offset: Option<PaneBufferOffset>,
    pub(crate) blocked: bool,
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
pub(super) struct ControlRegistry<K, T> {
    entries: Vec<(K, T)>,
}

impl<K: Copy + Ord, T> ControlRegistry<K, T> {
    fn slot(&self, key: K) -> Result<usize, usize> {
        self.entries
            .binary_search_by_key(&key, |(key, _)| *key)
    }

    pub(super) fn get(&self, key: K) -> Option<&T> {
        let slot = self
            .slot(key)
            .ok()?;
        self.entries
            .get(slot)
            .map(|(_, value)| value)
    }

    pub(super) fn get_mut(&mut self, key: K) -> Option<&mut T> {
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
    pub(super) fn register(&mut self, key: K, value: T) -> &mut T {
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
    pub(super) fn forget(&mut self, key: K) {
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
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

pub(super) type ControlPanes = ControlRegistry<PaneId, Box<ControlPane>>;
pub(super) type ControlWindows = ControlRegistry<WindowId, ControlWindowSize>;

impl ControlState {
    pub(super) fn new() -> Box<Self> {
        Box::new(Self::default())
    }

    /// Writes a reply or queues it behind pane data; returns false at the reply budget boundary.
    pub(super) fn write_line(&mut self, name: &[u8], pid: i32, line: ControlLine) -> bool {
        let probe_before = probe::measure(|| self.write_queue_bytes());
        let size = self.write_queue_bytes()
            + self
                .replies
                .queued_bytes()
            + line.charge();
        if size >= CONTROL_MAXIMUM_REPLY_BUFFER {
            crate::log_debug!(
                "control_check_reply_buffer: {}: {size} bytes of replies buffered",
                LogBytes(name)
            );
            return false;
        }
        let line_bytes = line.as_bytes();
        let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
        if !self.has_blocks() {
            crate::log_debug!("control_write_line: {}: writing line: {}", LogBytes(name), LogBytes(logged_line));
            self.queue_bytes(line_bytes);
            self.queue_bytes(b"\n");
        } else {
            crate::log_debug!("control_write_line: {}: storing line: {}", LogBytes(name), LogBytes(logged_line));
            self.append_block(ControlBlockKind::Reply(line));
        }
        probe::observe_control_queue(pid, "control_write_line", probe_before, || self.write_queue_bytes());
        self.request_encode();
        true
    }

    /// Flushes only replies whose preceding pane blocks have been consumed.
    pub(super) fn flush_all_blocks(&mut self, name: &[u8], pid: i32) {
        let probe_before = probe::measure(|| self.write_queue_bytes());
        while let Some(line) = self.take_ready_reply() {
            let bytes = line.as_bytes();
            let logged_line = c_string_bytes(&bytes[..control_log_precision(bytes.len()) as usize]);
            crate::log_debug!(
                "control_flush_all_blocks: {}: flushing line: {}",
                LogBytes(name),
                LogBytes(logged_line)
            );
            self.queue_bytes(bytes);
            self.queue_bytes(b"\n");
        }
        probe::observe_control_queue(pid, "control_flush_all_blocks", probe_before, || self.write_queue_bytes());
    }

    /// Appends one complete pane-output message with its protocol newline.
    pub(super) fn write_data(&mut self, name: &[u8], pid: i32, message: OutputMessage) {
        let probe_before = probe::measure(|| self.write_queue_bytes());
        let bytes = message.as_bytes();
        let logged_message = c_string_bytes(&bytes[..control_log_precision(bytes.len()) as usize]);
        crate::log_debug!("control_write_data: {}: {}", LogBytes(name), LogBytes(logged_message));
        let mut bytes = message.into_bytes();
        bytes.push(b'\n');
        self.queue_bytes(&bytes);
        probe::observe_control_queue(pid, "control_write_data", probe_before, || self.write_queue_bytes());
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
        crate::log_debug!("control_check_age: {}: {pane} is {age} behind", LogBytes(name));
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

    pub(super) fn transport(&self) -> &ControlTransportState {
        &self.transport
    }
    pub(super) fn transport_mut(&mut self) -> &mut ControlTransportState {
        &mut self.transport
    }
    pub(super) fn replies(&self) -> &ControlReplyBuffer {
        &self.replies
    }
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
    pub(super) fn read_endpoint(&self) -> Option<&ControlEndpoint> {
        self.read_endpoint
            .as_ref()
    }
    pub(super) fn output(&self) -> &ControlOutput {
        &self.output
    }

    pub(super) fn install_endpoints(&mut self, read: Option<ControlEndpoint>, output: ControlOutput) {
        self.read_endpoint = read;
        self.output = output;
    }

    pub(super) fn monitor(&self) -> Option<crate::mux::model::MonitorKey> {
        self.subs
    }
    pub(super) fn install_monitor(&mut self, monitor: crate::mux::model::MonitorKey) {
        self.subs = Some(monitor);
    }
    pub(super) fn take_monitor(&mut self) -> Option<crate::mux::model::MonitorKey> {
        self.subs
            .take()
    }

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

    pub(super) fn take_encode_request(&mut self) -> bool {
        mem::take(&mut self.encode_requested)
    }
    pub(super) fn has_blocks(&self) -> bool {
        !self
            .blocks
            .is_empty()
    }
    pub(super) fn pending_count(&self) -> usize {
        self.pending_panes
            .len()
    }
    pub(super) fn pending_pane(&self, index: usize) -> Option<PaneId> {
        self.pending_panes
            .get(index)
            .copied()
    }

    pub(super) fn has_ready_reply(&self) -> bool {
        matches!(
            self.reply_blocks()
                .next(),
            Some(Some(_))
        )
    }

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
    pub(crate) fn visit_endpoints(&self, mut visit: impl FnMut(&mut NativeEndpoint) -> bool) -> bool {
        for endpoint in self.endpoints() {
            if visit(&mut endpoint.borrow_mut()) {
                return true;
            }
        }
        false
    }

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

    fn block_position(&self, sequence: ControlBlockSequence) -> usize {
        self.blocks
            .binary_search_by_key(&sequence, |(sequence, _)| *sequence)
            .expect("control pane refers to a missing block")
    }

    pub(super) fn block(&self, sequence: ControlBlockSequence) -> &ControlBlock {
        let position = self.block_position(sequence);
        &self.blocks[position].1
    }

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
    pub(crate) fn set_window_size(&mut self, window: WindowId, size: ControlWindowSize) {
        *self
            .windows
            .register(window, size) = size;
    }

    /// Returns this client's requested size for a window.
    pub(crate) fn window_size(&self, window: WindowId) -> Option<ControlWindowSize> {
        self.windows
            .get(window)
            .copied()
    }

    /// Clears this client's requested size for a window.
    pub(crate) fn clear_window_size(&mut self, window: WindowId) {
        self.windows
            .forget(window);
    }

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
    pub(crate) fn reset_offsets(&mut self) {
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
    pub(crate) fn discard(&mut self) {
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
    pub(crate) fn discard_all(&mut self) {
        self.discard();
        self.blocks
            .clear();
        self.replies
            .clear_queued();
    }

    /// Reports whether every control block and endpoint write has drained.
    pub(crate) fn all_done(&self) -> bool {
        if !self
            .blocks
            .is_empty()
        {
            return false;
        }
        self.write_queue_bytes() == 0
    }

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

    pub(super) fn queue_bytes(&mut self, bytes: &[u8]) {
        self.output
            .queue_bytes(bytes);
    }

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

    pub(super) fn report_close_failure(&mut self, error: &EndpointCloseError) {
        if !self.close_failure_reported {
            eprintln!("control endpoint close failed: {error:?}");
            self.close_failure_reported = true;
        }
    }
}

#[cfg(soma_internal_resource_probe)]
impl ControlState {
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

    use super::*;
    use crate::control::reply::ControlLine;
    use crate::mux::PaneId;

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
        use super::*;

        /// Given many panes and replies, when queues grow and are discarded, then charges and pending state clear.
        #[test]
        fn growing_queues_keep_blocks_and_release_reply_charges() {
            // Given
            let mut state = ControlState::new();
            let mut sequences = Vec::new();
            for id in 0..128 {
                let pane = PaneId::new(id);
                state.ensure_pane(
                    pane,
                    PaneBufferOffset {
                        used: 0,
                    },
                );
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
                .ensure_pane(
                    discarded,
                    PaneBufferOffset {
                        used: 0,
                    },
                )
                .blocks
                .push_back(first);
            let reply = push_reply(&mut state, b"%window-add @1".to_vec());
            let last = state.append_block(ControlBlockKind::Output {
                remaining: 24,
            });
            state
                .ensure_pane(
                    retained,
                    PaneBufferOffset {
                        used: 0,
                    },
                )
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
                        offset: PaneBufferOffset {
                            used: 0,
                        },
                        queued: PaneBufferOffset {
                            used: 0,
                        },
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
