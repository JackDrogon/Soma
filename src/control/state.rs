use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::mem;

use crate::app::endpoint::{EndpointCloseError, EndpointHandle, NativeEndpoint};
use crate::app::server_client::Client;
use crate::app::tmux::get_timer;
use crate::mux::model::PaneKey;
use crate::mux::window::{Pane, PaneBufferOffset};
use crate::mux::{PaneId, WindowId};
use crate::runtime::probe::{self, ControlDecisionReason};
use crate::runtime::witness::Descriptor;
use nix::errno::Errno;

use super::ControlCtx;
use super::output::CONTROL_BUFFER_LOW;
use super::reply::ControlLine;
use super::transport::{ControlLifecycle, ControlOutput};

/// Per-client state for control framing, pane output and endpoint flow.
pub struct ControlState {
    pub(super) panes: ControlPanes,
    pub(super) windows: ControlWindows,
    pub(super) pending_panes: VecDeque<PaneId>,
    pub(super) blocks: ControlBlocks,
    pub(super) next_block_sequence: u64,
    pub(super) queued_reply_bytes: usize,
    // With CLIENT_CONTROLCONTROL both handles are the same endpoint. Encoding
    // of pending pane output is demand driven: it runs
    // when output is queued while nothing is in flight, and on write progress.
    pub(super) read_endpoint: EndpointHandle,
    pub(super) output: ControlOutput,
    pub(super) encode_requested: bool,
    pub(super) read_ready: bool,
    pub(super) read_eof_pending: bool,
    pub(super) lifecycle: ControlLifecycle,
    pub(super) close_failure_reported: bool,
    /// The monitor set this client's `%subscribe` requests go through, taken
    /// when it is torn down so no later teardown destroys it twice.
    pub(super) subs: Option<crate::mux::model::MonitorKey>,
    pub(super) guard_depth: usize,
    pub(super) deferred: DeferredLines,
}

/// Notification lines held back while a `%begin`/`%end` guard block is open,
/// in the order they were produced.
pub(super) type DeferredLines = VecDeque<ControlLine>;

#[derive(Debug)]
pub(super) struct ImmediateControlOutput {
    pub(super) file: Descriptor<File>,
    pub(super) failed: bool,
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
    pub(super) kind: ControlBlockKind,
    pub(super) created_at: u64,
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
    pub(super) offset: PaneBufferOffset,
    pub(super) queued: PaneBufferOffset,
    pub(super) flags: ControlPaneFlags,
    pub(super) pending: bool,
    pub(super) blocks: VecDeque<ControlBlockSequence>,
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
/// sorted, which also keeps lookups logarithmic. Growth goes through
/// `try_reserve` so a refused registry is reported by
/// [`control_out_of_memory`] rather than aborting inside the allocator.
#[derive(Debug)]
pub(super) struct ControlRegistry<K, T> {
    pub(super) entries: Vec<(K, T)>,
}

impl<K: Copy + Ord, T> ControlRegistry<K, T> {
    pub(super) const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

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
                if self
                    .entries
                    .try_reserve(1)
                    .is_err()
                {
                    // Reporting the refusal exits and never returns to this borrow.
                    control_out_of_memory(size_of::<T>());
                }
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

pub(super) type ControlPanes = ControlRegistry<PaneId, Box<ControlPane>>;
pub(super) type ControlWindows = ControlRegistry<WindowId, ControlWindowSize>;

impl ControlState {
    pub(super) fn new() -> Box<Self> {
        control_alloc(Self {
            panes: ControlPanes::new(),
            windows: ControlWindows::new(),
            pending_panes: VecDeque::new(),
            blocks: ControlBlocks::new(),
            next_block_sequence: 0,
            queued_reply_bytes: 0,
            read_endpoint: EndpointHandle::NULL,
            output: ControlOutput::Unavailable,
            encode_requested: false,
            read_ready: false,
            read_eof_pending: false,
            lifecycle: ControlLifecycle::OpenPending,
            close_failure_reported: false,
            subs: None,
            guard_depth: 0,
            deferred: DeferredLines::new(),
        })
    }

    /// Returns the read and write endpoint handles; immediate output has no write endpoint.
    pub(crate) fn endpoint_handles(&self) -> [EndpointHandle; 2] {
        [
            self.read_endpoint,
            self.output
                .endpoint(),
        ]
    }

    pub(super) fn append_block(&mut self, kind: ControlBlockKind) -> ControlBlockSequence {
        if self
            .blocks
            .try_reserve(1)
            .is_err()
        {
            control_out_of_memory(size_of::<ControlBlock>());
        }
        let sequence = self.next_block_sequence;
        self.next_block_sequence += 1;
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

    pub(super) fn block_mut(&mut self, sequence: ControlBlockSequence) -> &mut ControlBlock {
        let position = self.block_position(sequence);
        &mut self.blocks[position].1
    }

    pub(super) fn remove_block(&mut self, sequence: ControlBlockSequence) -> ControlBlock {
        let position = self.block_position(sequence);
        let (_, block) = self
            .blocks
            .remove(position)
            .expect("the block position came from this queue");
        if let ControlBlockKind::Reply(line) = &block.kind {
            let size = line.charge();
            if self.queued_reply_bytes > size {
                self.queued_reply_bytes -= size;
            } else {
                self.queued_reply_bytes = 0;
            }
        }
        block
    }

    pub(super) fn queue_pending_pane(&mut self, pane_id: PaneId) {
        let pending = self
            .panes
            .get_mut(pane_id)
            .expect("pending pane is registered")
            .pending;
        if pending {
            return;
        }
        if self
            .pending_panes
            .try_reserve(1)
            .is_err()
        {
            control_out_of_memory(size_of::<PaneId>());
        }
        self.pending_panes
            .push_back(pane_id);
        self.panes
            .get_mut(pane_id)
            .expect("pending pane is registered")
            .pending = true;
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
            let control_pane = control_alloc(ControlPane {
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
        let read = self
            .read_endpoint
            .get();
        if !read.is_null() {
            // SAFETY: the control state owns the read endpoint until the close barrier completes.
            unsafe { (*read).set_read_enabled(false) };
        }
    }

    /// Discards pane output and every queued reply block.
    pub(crate) fn discard_all(&mut self) {
        self.discard();
        self.blocks
            .clear();
        self.queued_reply_bytes = 0;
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
        let endpoint = self
            .output
            .endpoint()
            .get();
        if endpoint.is_null() {
            0
        } else {
            // SAFETY: the control state owns its output endpoint until the close barrier completes.
            unsafe { (*endpoint).pending_write_bytes() }
        }
    }

    pub(super) fn queue_bytes(&mut self, bytes: &[u8]) {
        match &mut self.output {
            ControlOutput::Unavailable => {}
            ControlOutput::Endpoint(endpoint) => {
                // SAFETY: the control state exclusively owns this endpoint output.
                unsafe { (*endpoint.get()).write(bytes) };
            }
            ControlOutput::Immediate(output) => {
                let mut sink: &File = &output.file;
                if sink
                    .write_all(bytes)
                    .is_err()
                {
                    output.failed = true;
                }
            }
        }
    }

    pub(super) fn unique_endpoints(&self) -> Vec<*mut NativeEndpoint> {
        let [read_handle, write_handle] = self.endpoint_handles();
        let read = read_handle.get();
        let write = write_handle.get();
        let mut endpoints = Vec::with_capacity(2);
        if !read.is_null() {
            endpoints.push(read);
        }
        if !write.is_null() && write != read {
            endpoints.push(write);
        }
        endpoints
    }

    pub(super) fn report_close_failure(&mut self, error: &EndpointCloseError) {
        if !self.close_failure_reported {
            eprintln!("control endpoint close failed: {error:?}");
            self.close_failure_reported = true;
        }
    }
}

impl ControlCtx<'_> {
    fn update_pane<R>(
        &self,
        pane: PaneKey,
        update: impl FnOnce(&mut ControlState, PaneId, PaneBufferOffset) -> R,
    ) -> Option<R> {
        self.core
            .with_registry_mut(|registry| {
                let pane = registry.pane(pane)?;
                let pane_id = pane.id;
                let offset = pane.offset;
                let state = registry
                    .client_mut(self.client)?
                    .control_state_mut()?;
                Some(update(state, pane_id, offset))
            })
    }

    /// Enables output for a pane already tracked by this control client.
    pub(crate) fn set_pane_on(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            let Some(control_pane) = state.pane_mut(pane_id) else {
                return;
            };
            if control_pane
                .flags
                .contains(ControlPaneFlags::OFF)
            {
                control_pane
                    .flags
                    .remove(ControlPaneFlags::OFF);
                control_pane.offset = offset;
                control_pane.queued = offset;
            }
        });
    }

    /// Disables output for a pane and discards its queued output.
    pub(crate) fn set_pane_off(&self, pane: PaneKey) {
        let _ = self.update_pane(pane, |state, pane_id, offset| {
            state.ensure_pane(pane_id, offset);
            state.discard_pane_output(pane_id);
            let control_pane = state
                .pane_mut(pane_id)
                .expect("the control pane was just ensured");
            control_pane.offset = offset;
            control_pane.queued = offset;
            control_pane
                .flags
                .insert(ControlPaneFlags::OFF);
        });
    }

    /// Resumes an explicitly paused pane and reports the transition.
    pub(crate) fn continue_pane(&self, pane: PaneKey) {
        let resumed = self
            .update_pane(pane, |state, pane_id, offset| {
                let control_pane = state.pane_mut(pane_id)?;
                if !control_pane
                    .flags
                    .contains(ControlPaneFlags::PAUSED)
                {
                    return None;
                }
                control_pane
                    .flags
                    .remove(ControlPaneFlags::PAUSED);
                control_pane.offset = offset;
                control_pane.queued = offset;
                Some(pane_id)
            })
            .flatten();
        let Some(pane_id) = resumed else {
            return;
        };
        self.notify_fmt(|line| write!(line, "%continue {pane_id}"));
    }

    /// Pauses a pane, discards its queued output and reports the transition.
    pub(crate) fn pause_pane(&self, pane: PaneKey) {
        let paused = self
            .update_pane(pane, |state, pane_id, offset| {
                let control_pane = state.ensure_pane(pane_id, offset);
                if control_pane
                    .flags
                    .contains(ControlPaneFlags::PAUSED)
                {
                    return None;
                }
                control_pane
                    .flags
                    .insert(ControlPaneFlags::PAUSED);
                state.discard_pane_output(pane_id);
                Some(pane_id)
            })
            .flatten();
        let Some(pane_id) = paused else {
            return;
        };
        self.notify_fmt(|line| write!(line, "%pause {pane_id}"));
    }
}

impl ControlCtx<'_> {
    /// Snapshots one pane's control read cursor without exposing state-owned storage.
    pub(crate) fn pane_offset(&self, pane: PaneId) -> PaneReadState {
        let Some((no_output, has_state, queue_blocked, pane_state, client_pid, queue_bytes)) = self
            .core
            .with_registry(|registry| {
                let client = registry.client(self.client)?;
                let state = client.control_state();
                let queue_bytes = state.map_or(0, ControlState::write_queue_bytes);
                let pane_state = state
                    .and_then(|state| state.pane(pane))
                    .map(|pane| (pane.offset, pane.flags));
                Some((
                    client
                        .flags
                        .intersects(crate::app::server_client::ClientFlags::CONTROL_NO_OUTPUT),
                    state.is_some(),
                    queue_bytes >= CONTROL_BUFFER_LOW,
                    pane_state,
                    client
                        .pid
                        .as_raw(),
                    queue_bytes,
                ))
            })
        else {
            return PaneReadState::default();
        };

        let observe =
            |off, reason| probe::observe_control_decision(pane.get(), client_pid, queue_bytes, off, reason);
        if no_output {
            observe(false, ControlDecisionReason::NoOutput);
            return PaneReadState::default();
        }
        if !has_state {
            return PaneReadState::default();
        }
        let Some((offset, flags)) = pane_state else {
            observe(false, ControlDecisionReason::MissingPane);
            return PaneReadState::default();
        };
        if flags.contains(ControlPaneFlags::PAUSED) {
            observe(false, ControlDecisionReason::Paused);
            return PaneReadState::default();
        }
        if flags.contains(ControlPaneFlags::OFF) {
            observe(true, ControlDecisionReason::PaneOff);
            return PaneReadState {
                offset: None,
                blocked: true,
            };
        }

        let reason = if queue_blocked {
            ControlDecisionReason::QueueThreshold
        } else {
            ControlDecisionReason::QueueBelowThreshold
        };
        observe(queue_blocked, reason);
        PaneReadState {
            offset: Some(offset),
            blocked: queue_blocked,
        }
    }
}

pub unsafe fn control_reset_pane(client: *mut Client, pane: *mut Pane) {
    if (*client)
        .control_state
        .is_none()
    {
        return;
    }
    let pane = &*pane;
    let state = (*client)
        .control_state_mut()
        .expect("control client missing state");
    if state
        .pane(pane.id)
        .is_none()
    {
        return;
    }
    state.discard_pane_output(pane.id);
    let control_pane = state
        .pane_mut(pane.id)
        .expect("the control pane was checked above");
    control_pane.offset = pane.offset;
    control_pane.queued = pane.offset;
}

/// Reports a refused allocation the way every control object used to report
/// one, and exits.
///
/// Upstream reached the heap through `xcalloc`, which never returned NULL: it
/// logged the size it could not get and left with status 1. Rust's infallible
/// allocators abort instead, so the control objects take the fallible form and
/// end here, keeping the fixed C tmux's message and exit status.
pub(super) fn control_out_of_memory(bytes: usize) -> ! {
    crate::fatal!(Errno::ENOMEM, "xcalloc: allocating {bytes} bytes")
}

/// One heap-owned control object, allocated under [`control_out_of_memory`]'s
/// contract.
fn control_alloc<T>(value: T) -> Box<T> {
    Box::try_new(value).unwrap_or_else(|_| control_out_of_memory(size_of::<T>()))
}

pub(super) unsafe fn control_core(client: *mut Client) -> crate::app::core::CoreHandle {
    (*client)
        .core_handle
        .expect("control client missing core handle")
}

impl ControlState {
    pub(super) fn owned_payload(&self) -> (usize, usize) {
        let mut bytes = 0;
        let mut storage = 0;
        let mut count = |line: &ControlLine| {
            bytes += line
                .as_bytes()
                .len();
            storage += line.capacity();
        };

        for line in &self.deferred {
            count(line);
        }
        for (_, block) in &self.blocks {
            if let ControlBlockKind::Reply(line) = &block.kind {
                count(line);
            }
        }
        (bytes, storage)
    }
}

impl crate::app::driver::IoContext<'_> {
    /// Report what the control clients hold themselves, as opposed to what
    /// they have already handed to an endpoint.
    pub(crate) fn census_control_clients(&mut self, census: &mut crate::runtime::census::ResourceCensus) {
        // SAFETY: the registry outlives the role, and a registered client keeps its
        // control state until control_finalize clears the pointer; the census runs
        // between turns.
        unsafe {
            let clients = self
                .model_handle()
                .with_registry(|registry| registry.client_pointers());
            for client in clients {
                let Some(state) = (*client).control_state() else {
                    continue;
                };
                let (bytes, storage) = state.owned_payload();
                census.add_payload(bytes, storage);
            }
        }
        census.cover(crate::runtime::census::OwnerFamily::Control);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::mem::size_of;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    use super::*;
    use crate::app::log::{log_add_level, log_open};
    use crate::control::reply::{ControlLine, control_notify_line};
    use crate::control::tests::{OwnedControlState, control_client};
    use crate::mux::{PaneId, WindowId};
    use crate::platform::libc_bindings::setenv;

    fn control_line(bytes: &[u8]) -> ControlLine {
        ControlLine::new(|line| line.bytes(bytes))
    }

    #[test]
    fn an_output_block_carries_no_line() {
        let state = OwnedControlState::new();
        unsafe {
            let sequence = (&mut *state.0).append_block(ControlBlockKind::Output {
                remaining: 12,
            });
            let block = (&*state.0).block(sequence);
            assert!(matches!(
                &block.kind,
                ControlBlockKind::Output {
                    remaining: 12
                }
            ));
        }
    }

    #[test]
    fn a_block_gives_up_its_line_once_and_keeps_the_bytes_intact() {
        let state = OwnedControlState::new();
        unsafe {
            let sequence = state.push_reply(b"%begin 1 2 3".to_vec());
            let block = (&mut *state.0).remove_block(sequence);
            let ControlBlockKind::Reply(line) = block.kind else {
                panic!("reply was stored as output")
            };
            assert_eq!(line.as_bytes(), b"%begin 1 2 3");
        }
    }

    #[test]
    fn freeing_a_block_that_still_holds_its_line_refunds_the_charge() {
        let state = OwnedControlState::new();
        unsafe {
            let sequence = state.push_reply(b"%output %1 hi".to_vec());
            assert_eq!((*state.0).queued_reply_bytes, b"%output %1 hi".len() + 1);
            (&mut *state.0).remove_block(sequence);
            assert_eq!((*state.0).queued_reply_bytes, 0);
            assert!(
                (*state.0)
                    .blocks
                    .is_empty()
            );
        }
    }

    #[test]
    fn removing_a_middle_block_keeps_the_remaining_global_order() {
        let state = OwnedControlState::new();
        unsafe {
            let first = (&mut *state.0).append_block(ControlBlockKind::Output {
                remaining: 8,
            });
            let removed = (&mut *state.0).append_block(ControlBlockKind::Output {
                remaining: 16,
            });
            let last = (&mut *state.0).append_block(ControlBlockKind::Output {
                remaining: 32,
            });
            (&mut *state.0).remove_block(removed);
            let sequences: Vec<u64> = (*state.0)
                .blocks
                .iter()
                .map(|(sequence, _)| *sequence)
                .collect();
            assert_eq!(sequences, [first, last]);
        }
    }

    #[test]
    fn pending_pane_iteration_rechecks_the_index_after_removing_the_current_pane() {
        let state = OwnedControlState::new();
        unsafe {
            for pane in [7, 9, 11] {
                let pane_id = PaneId::new(pane);
                (*state.0)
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
            (&mut *state.0).queue_pending_pane(PaneId::new(7));
            (&mut *state.0).queue_pending_pane(PaneId::new(9));
            (&mut *state.0).queue_pending_pane(PaneId::new(11));
            (&mut *state.0).queue_pending_pane(PaneId::new(7));
            assert_eq!(
                (*state.0)
                    .pending_panes
                    .iter()
                    .copied()
                    .collect::<Vec<_>>(),
                [PaneId::new(7), PaneId::new(9), PaneId::new(11)]
            );

            let mut visited = Vec::new();
            let mut index = 0;
            while index
                < (*state.0)
                    .pending_panes
                    .len()
            {
                let control_state = &*state.0;
                let pane = control_state.pending_panes[index];
                visited.push(pane);
                if pane == PaneId::new(9) {
                    index += 1;
                } else {
                    (&mut *state.0).remove_pending_pane(index);
                }
            }
            assert_eq!(visited, [PaneId::new(7), PaneId::new(9), PaneId::new(11)]);
            assert_eq!(
                (*state.0)
                    .pending_panes
                    .iter()
                    .copied()
                    .collect::<Vec<_>>(),
                [PaneId::new(9)]
            );
            assert!(
                !(*state.0)
                    .panes
                    .get(PaneId::new(7))
                    .unwrap()
                    .pending
            );
            assert!(
                (*state.0)
                    .panes
                    .get(PaneId::new(9))
                    .unwrap()
                    .pending
            );
            assert!(
                !(*state.0)
                    .panes
                    .get(PaneId::new(11))
                    .unwrap()
                    .pending
            );
            (&mut *state.0).remove_pending_pane(0);
            assert!(
                (*state.0)
                    .pending_panes
                    .is_empty()
            );
            assert!(
                !(*state.0)
                    .panes
                    .get(PaneId::new(9))
                    .unwrap()
                    .pending
            );
        }
    }

    #[test]
    fn deferred_notifications_are_released_with_the_state_that_owns_them() {
        let state = OwnedControlState::new();
        unsafe {
            (*state.0)
                .deferred
                .push_back(control_line(b"%window-add @1"));
            (*state.0)
                .deferred
                .push_back(control_line(b"%unlinked-window-add @2"));
            let flushed: Vec<ControlLine> = mem::take(&mut (*state.0).deferred)
                .into_iter()
                .collect();
            assert_eq!(flushed[0].as_bytes(), b"%window-add @1");
            assert_eq!(flushed[1].as_bytes(), b"%unlinked-window-add @2");
            assert!(
                (*state.0)
                    .deferred
                    .is_empty()
            );
        }
    }

    #[test]
    fn every_line_a_control_client_still_holds_is_counted_once_with_its_storage() {
        let state = OwnedControlState::new();
        unsafe {
            assert_eq!((&*state.0).owned_payload(), (0, 0));
            let deferred = control_line(b"%window-add @1");
            let queued = b"%begin 1 2 3".to_vec();
            let expected = (
                deferred
                    .as_bytes()
                    .len()
                    + queued.len(),
                deferred.capacity() + queued.capacity(),
            );
            (*state.0)
                .deferred
                .push_back(deferred);
            state.push_reply(queued);
            assert_eq!((&*state.0).owned_payload(), expected);
        }
    }

    #[test]
    fn a_deferred_line_handed_to_a_block_is_not_counted_on_both_sides() {
        let state = OwnedControlState::new();
        unsafe {
            (*state.0)
                .deferred
                .push_back(control_line(b"%window-add @1"));
            let held = (&*state.0).owned_payload();
            let line = (*state.0)
                .deferred
                .pop_front()
                .expect("line was deferred");
            state.push_control_line(line);
            assert_eq!((&*state.0).owned_payload(), held);
        }
    }

    #[test]
    fn an_output_block_leaves_its_bytes_to_the_pane_that_still_holds_them() {
        let state = OwnedControlState::new();
        unsafe {
            (&mut *state.0).append_block(ControlBlockKind::Output {
                remaining: 4096,
            });
            assert_eq!((&*state.0).owned_payload(), (0, 0));
        }
    }

    #[test]
    fn flushing_and_finalising_release_every_line_the_client_held() {
        let state = OwnedControlState::new();
        unsafe {
            (*state.0)
                .deferred
                .push_back(control_line(b"%window-add @1"));
            let sequence = state.push_reply(b"%begin 1 2 3".to_vec());
            (&mut *state.0).remove_block(sequence);
            assert_eq!((*state.0).queued_reply_bytes, 0);
            assert_eq!((&*state.0).owned_payload(), (14, 14));
        }
    }

    const CHILD_ENV: &str = "SOMA_CONTROL_ALLOC_FAILURE_CHILD";
    const SITE_ENV: &str = "SOMA_CONTROL_ALLOC_SITE";
    const FAIL_SIZE_ENV: &str = "SOMA_CONTROL_ALLOC_FAIL_SIZE";
    const CHILD_TEST: &str = "control::state::tests::allocation_failure_child";
    const MARKER: &str = "control-allocation-marker";
    const PROCEEDED: &str = "proceeded";

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Site {
        State,
        Block,
        Reserve,
        Pane,
        PaneRegistry,
        WindowRegistry,
    }

    const SITES: [Site; 6] =
        [Site::State, Site::Block, Site::Reserve, Site::Pane, Site::PaneRegistry, Site::WindowRegistry];

    impl Site {
        fn name(self) -> &'static str {
            match self {
                Self::State => "state",
                Self::Block => "block",
                Self::Reserve => "reserve",
                Self::Pane => "pane",
                Self::PaneRegistry => "pane-registry",
                Self::WindowRegistry => "window-registry",
            }
        }

        fn parse(name: &str) -> Option<Self> {
            SITES
                .into_iter()
                .find(|site| site.name() == name)
        }

        fn fail_size(self) -> usize {
            match self {
                Self::State => size_of::<ControlState>(),
                Self::Block => block_queue_reserve_malloc_size(),
                Self::Reserve => deferred_reserve_malloc_size(),
                Self::Pane => size_of::<ControlPane>(),
                Self::PaneRegistry => registry_reserve_malloc_size::<(PaneId, Box<ControlPane>)>(),
                Self::WindowRegistry => registry_reserve_malloc_size::<(WindowId, ControlWindowSize)>(),
            }
        }

        fn diagnostic_bytes(self) -> usize {
            match self {
                Self::State => size_of::<ControlState>(),
                Self::Reserve => size_of::<ControlLine>(),
                Self::Block => size_of::<ControlBlock>(),
                Self::Pane => size_of::<ControlPane>(),
                Self::PaneRegistry => size_of::<Box<ControlPane>>(),
                Self::WindowRegistry => size_of::<ControlWindowSize>(),
            }
        }
    }

    #[test]
    fn a_forced_try_reserve_error_is_not_the_allocation_path() {
        let mut deferred = DeferredLines::new();
        assert!(
            deferred
                .try_reserve(usize::MAX)
                .is_err()
        );
        assert!(deferred.is_empty());
    }

    #[test]
    fn state_allocation_failure_exits_like_fatal() {
        prove_fatal(Site::State);
    }

    #[test]
    fn block_allocation_failure_exits_like_fatal() {
        prove_fatal(Site::Block);
    }

    #[test]
    fn deferred_queue_reserve_failure_exits_like_fatal() {
        prove_fatal(Site::Reserve);
    }

    #[test]
    fn pane_allocation_failure_exits_like_fatal() {
        prove_fatal(Site::Pane);
    }

    #[test]
    fn pane_registry_growth_failure_exits_like_fatal() {
        prove_fatal(Site::PaneRegistry);
    }

    #[test]
    fn window_registry_growth_failure_exits_like_fatal() {
        prove_fatal(Site::WindowRegistry);
    }

    #[test]
    fn control_allocation_paths_proceed_without_the_injected_failure() {
        for site in SITES {
            let run_root = new_run_root(&format!("control-{}", site.name()));
            let output = run_child(&run_root, site, None);
            let log = child_log(&run_root);
            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "{} control child failed: {log}",
                site.name()
            );
            assert!(!log.contains("fatal:"));
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file()
            );
            std::fs::remove_dir_all(&run_root).expect("failed to clean control allocation control directory");
        }
    }

    fn prove_fatal(site: Site) {
        let run_root = new_run_root(site.name());
        let preload = compile_interposer(&run_root);
        let output = run_child(&run_root, site, Some(&preload));
        let log = child_log(&run_root);
        assert_fatal_exit(&output, &log, site);
        assert_timestamped_fatal(
            &log,
            &format!("fatal: Cannot allocate memory: xcalloc: allocating {} bytes", site.diagnostic_bytes()),
        );
        assert_nothing_reached_a_sink(&output, &log, site);
        assert!(
            !run_root
                .join(PROCEEDED)
                .exists()
        );
        std::fs::remove_dir_all(&run_root).expect("failed to clean control allocation failure directory");
    }

    fn assert_fatal_exit(output: &Output, log: &str, site: Site) {
        assert_eq!(
            output
                .status
                .code(),
            Some(1),
            "{} refused allocation failed: {log}",
            site.name()
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("memory allocation of"));
    }

    fn assert_timestamped_fatal(log: &str, expected: &str) {
        let line = log
            .lines()
            .find(|line| line.ends_with(expected))
            .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
        let (timestamp, text) = line
            .split_once(' ')
            .expect("fatal line has no timestamp");
        let (seconds, microseconds) = timestamp
            .split_once('.')
            .expect("invalid fatal timestamp");
        assert!(
            !seconds.is_empty()
                && seconds
                    .bytes()
                    .all(|byte| byte.is_ascii_digit())
        );
        assert!(
            microseconds.len() == 6
                && microseconds
                    .bytes()
                    .all(|byte| byte.is_ascii_digit())
        );
        assert_eq!(text, expected);
    }

    fn assert_nothing_reached_a_sink(output: &Output, log: &str, site: Site) {
        assert!(!log.contains("writing line:") && !log.contains("storing line:"));
        for bytes in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains(MARKER), "{} leaked a line", site.name());
        }
    }

    fn new_run_root(case: &str) -> PathBuf {
        let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("control-allocation-failure-{case}-{}", std::process::id()));
        std::fs::create_dir_all(&run_root).expect("failed to create control allocation test directory");
        run_root
    }

    fn compile_interposer(run_root: &Path) -> PathBuf {
        let preload = run_root.join("control-allocation-failure.so");
        let compile = Command::new("/usr/bin/timeout")
            .args(["--kill-after=1s", "10s", "cc", "-shared", "-fPIC", "-Werror"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/control_allocation_failure.c"))
            .arg("-o")
            .arg(&preload)
            .output()
            .expect("failed to launch cc for the control allocation interposer");
        assert!(
            compile
                .status
                .success(),
            "failed to compile interposer: {}",
            String::from_utf8_lossy(&compile.stderr)
        );
        preload
    }

    fn run_child(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        let mut child = Command::new("/usr/bin/timeout");
        child
            .args(["--signal=TERM", "--kill-after=1s", "5s"])
            .arg(executable)
            .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, "1")
            .env(SITE_ENV, site.name())
            .env(
                FAIL_SIZE_ENV,
                site.fail_size()
                    .to_string(),
            )
            .env("LC_ALL", "C")
            .current_dir(run_root);
        if let Some(preload) = preload {
            child.env("LD_PRELOAD", preload);
        }
        child
            .output()
            .expect("failed to launch control allocation child")
    }

    fn child_log(run_root: &Path) -> String {
        std::fs::read_dir(run_root)
            .expect("failed to inspect control allocation test directory")
            .map(|entry| {
                entry
                    .expect("failed to inspect control allocation artifact")
                    .path()
            })
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("tmux-control-allocation-"))
            })
            .map(|path| std::fs::read_to_string(path).expect("failed to read control allocation log"))
            .unwrap_or_default()
    }

    fn open_child_log() {
        log_add_level();
        log_open(b"control-allocation");
    }

    fn current_site() -> Option<Site> {
        std::env::var(SITE_ENV)
            .ok()
            .as_deref()
            .and_then(Site::parse)
    }

    fn arm_interposer() {
        unsafe {
            setenv(
                b"SOMA_CONTROL_ALLOC_ARMED\0"
                    .as_ptr()
                    .cast(),
                b"1\0"
                    .as_ptr()
                    .cast(),
                1,
            );
        }
    }

    fn deferred_reserve_malloc_size() -> usize {
        let mut probe = DeferredLines::new();
        probe
            .try_reserve(1)
            .expect("probe deferred reserve");
        probe.capacity() * size_of::<ControlLine>()
    }

    fn block_queue_reserve_malloc_size() -> usize {
        let mut probe = ControlBlocks::new();
        probe
            .try_reserve(1)
            .expect("probe block reserve");
        probe.capacity() * size_of::<(u64, ControlBlock)>()
    }

    fn registry_reserve_malloc_size<T>() -> usize {
        let mut probe = Vec::<T>::new();
        probe
            .try_reserve(1)
            .expect("probe registry reserve");
        probe.capacity() * size_of::<T>()
    }

    fn mark_proceeded() {
        std::fs::write(PROCEEDED, b"1").expect("failed to record control allocation progress");
    }

    #[test]
    fn allocation_failure_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        let site = current_site().expect("control allocation child missing site");
        open_child_log();
        match site {
            Site::State => {
                arm_interposer();
                let state = Box::into_raw(ControlState::new());
                assert!(!state.is_null());
                mark_proceeded();
            }
            Site::Block => {
                let state = Box::into_raw(ControlState::new());
                arm_interposer();
                let sequence = unsafe {
                    (&mut *state).append_block(ControlBlockKind::Output {
                        remaining: 12,
                    })
                };
                assert_eq!(
                    unsafe {
                        (*state)
                            .blocks
                            .front()
                            .map(|(sequence, _)| *sequence)
                    },
                    Some(sequence)
                );
                mark_proceeded();
            }
            Site::Reserve => {
                let state = Box::into_raw(ControlState::new());
                let client = control_client(state);
                unsafe {
                    (*state).guard_depth = 1;
                    let line = ControlLine::new(|line| line.bytes(MARKER.as_bytes()));
                    control_notify_line(&mut *client, line);
                    assert_eq!(
                        (*state)
                            .deferred
                            .len(),
                        1
                    );
                }
                mark_proceeded();
            }
            Site::Pane | Site::PaneRegistry => {
                let mut state = ControlState::new();
                arm_interposer();
                state.ensure_pane(
                    PaneId::new(7),
                    PaneBufferOffset {
                        used: 0,
                    },
                );
                assert!(
                    state
                        .pane(PaneId::new(7))
                        .is_some()
                );
                mark_proceeded();
            }
            Site::WindowRegistry => {
                let mut state = ControlState::new();
                arm_interposer();
                state.set_window_size(
                    WindowId::new(3),
                    ControlWindowSize {
                        width: 80,
                        height: 24,
                    },
                );
                assert_eq!(
                    state.window_size(WindowId::new(3)),
                    Some(ControlWindowSize {
                        width: 80,
                        height: 24,
                    })
                );
                mark_proceeded();
            }
        }
    }
}
