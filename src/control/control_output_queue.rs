use bstr::BString;
use std::cell::Ref;

use super::control_replies::ControlReplies;
use super::control_state::{AgedOutput, ControlBlockSequence};
use super::output_message::OutputMessage;
use super::{ControlState, ControlStore};
use crate::client::client_state::ClientState;
use crate::client::{Client, ClientRegistry};
use crate::kernel::PaneBufferOffset;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, PaneKey};
use crate::kernel::pane_id::PaneId;
use crate::mux::ModelRegistry;
use crate::mux::mux_state::MuxState;
use crate::mux::window::Pane;
use crate::platform::get_timer;
use crate::platform::log::LogBytes;
use crate::process::process_state::ProcessState;
use crate::process::{PaneIo, PaneProcessRegistry};
pub(super) const CONTROL_BUFFER_LOW: usize = 512;
const CONTROL_BUFFER_HIGH: usize = 8192;
const CONTROL_WRITE_MINIMUM: usize = 32;
pub const CONTROL_IGNORE_FLAGS: ClientFlags = ClientFlags::CONTROL_NO_OUTPUT.union(ClientFlags::UNATTACHED);

/// Applies `control_check_age()` to a tracked pane. Returns `None` below the
/// threshold or without pending output; an overdue non-pause client exits
/// with `too far behind` and discards pane output before returning `Exiting`.
fn check_output_age(client: &mut Client, state: &mut ControlState, pane_id: PaneId) -> Option<AgedOutput> {
    let pause_age = client
        .flags()
        .contains(ClientFlags::CONTROL_PAUSE_AFTER)
        .then(|| client.pause_age());
    let aged = state.check_age(pane_id, client.name(), pause_age)?;
    if matches!(aged, AgedOutput::Exiting) {
        client.exit_with_message(BString::from(b"too far behind"));
        state.discard();
    }
    Some(aged)
}

/// Checks both stores before borrowing models then clients. Callers destructure
/// the guards in this order so scope exit releases clients before models.
pub(super) fn borrow_models_and_clients<'a>(
    mux: &'a MuxState,
    clients: &'a ClientState,
) -> (Ref<'a, ModelRegistry>, Ref<'a, ClientRegistry>) {
    mux.assert_registry_unborrowed();
    clients.assert_registry_unborrowed();
    let models = mux
        .registry()
        .borrow();
    let clients = clients
        .registry()
        .borrow();
    (models, clients)
}

/// Retains the shared client access check at each control operation.
pub(super) fn borrow_clients(clients: &ClientState) -> Ref<'_, ClientRegistry> {
    clients.assert_registry_unborrowed();
    clients
        .registry()
        .borrow()
}

/// Retains the companion access check even for nested shared reads.
pub(super) fn borrow_pane_process(process: &ProcessState) -> Ref<'_, PaneProcessRegistry> {
    process.assert_pane_process_unborrowed();
    process
        .pane_process()
        .borrow()
}

/// Pane-output production and backpressure for one registered control client.
#[derive(Clone, Copy)]
pub(super) struct ControlOutputQueue<'a> {
    clients: &'a ClientState,
    store: &'a ControlStore,
    mux: &'a MuxState,
    process: &'a ProcessState,
    client: ClientKey,
}

impl<'a> ControlOutputQueue<'a> {
    /// Borrows the output queue without extending the client's lifetime.
    pub(super) fn new(
        clients: &'a ClientState,
        store: &'a ControlStore,
        mux: &'a MuxState,
        process: &'a ProcessState,
        client: ClientKey,
    ) -> Self {
        Self {
            clients,
            store,
            mux,
            process,
            client,
        }
    }

    /// Tops up output only at the upstream write callback's low watermark.
    /// Topping up a fuller queue would drain aged blocks early and delay `%pause`.
    pub(super) fn encode_at_low_watermark(&self) {
        let ready = {
            let clients = borrow_clients(self.clients);
            clients
                .client(self.client)
                .and_then(|_| {
                    self.store
                        .state(self.client)
                })
                .is_some_and(|state| state.write_queue_bytes() <= CONTROL_BUFFER_LOW)
        };
        if ready {
            self.encode();
        }
    }

    /// Queues newly produced pane bytes for this control client.
    /// Port of `control_write_output()`. Only session-linked panes qualify;
    /// off, paused or ignored clients advance past new data without queuing it.
    /// Age checks precede admission and may emit `%pause %pane` or request exit.
    ///
    /// # Panics
    /// Panics on conflicting registry borrows or if an eligible registered client has no control state.
    pub(crate) fn write_output(&self, pane: PaneKey) {
        // Step 1: reject panes outside the attached session before inspecting or creating control cursors.
        let linked = {
            let (models, clients) = borrow_models_and_clients(self.mux, self.clients);
            let Some(session) = clients.client_session(&models, self.client) else {
                return;
            };
            let Some(window) = models
                .pane(pane)
                .and_then(Pane::window_key)
            else {
                return;
            };
            session
                .windows()
                .values()
                .any(|key| {
                    models
                        .winlink(*key)
                        .is_some_and(|winlink| winlink.window_key() == Some(window))
                })
        };
        if !linked {
            return;
        }
        // Step 2: snapshot source and queued cursors under the original short model/client/process borrows.
        let snapshot = {
            let (models, clients) = borrow_models_and_clients(self.mux, self.clients);
            let Some(_client) = clients.client(self.client) else {
                return;
            };
            let Some(pane) = models.pane(pane) else { return };
            let state = self
                .store
                .state(self.client)
                .expect("control client missing state");
            let control_pane = state.pane(pane.id());
            let snapshot = |io: &PaneIo| {
                let queued = control_pane.map_or(*io.output_offset(), |pane| pane.queued());
                let offset = control_pane.map_or(*io.output_offset(), |pane| pane.offset());
                (
                    pane.id(),
                    *io.output_offset(),
                    io.new_data(queued)
                        .len(),
                    io.unread_len(queued),
                    io.unread_len(offset),
                )
            };
            let live = {
                let processes = borrow_pane_process(self.process);
                processes
                    .get(pane.model_key())
                    .map(|record| snapshot(record.io()))
            };
            live.unwrap_or_else(|| snapshot(&PaneIo::default()))
        };
        let (pane_id, pane_offset, new_size, queued_unread, offset_unread) = snapshot;
        // Step 3: admit or discard data before emitting a pause notification outside the client borrow.
        let aged = self.admit_pane_output(pane_id, pane_offset, new_size, queued_unread, offset_unread);
        if matches!(aged, Some(AgedOutput::Paused)) {
            ControlReplies::new(self.clients, self.store, self.client)
                .notify_fmt(|line| write!(line, "%pause {pane_id}"));
        }
    }

    /// Commits `control_write_output()` admission under one exclusive client borrow.
    /// Unread counts belong to their respective snapshotted cursors; no callbacks may change them before admission.
    /// Returns a committed age transition so the caller can notify after releasing the borrow.
    ///
    /// # Panics
    /// Panics if a registered eligible control client has no protocol state.
    fn admit_pane_output(
        &self,
        pane_id: PaneId,
        pane_offset: PaneBufferOffset,
        new_size: usize,
        queued_unread: usize,
        offset_unread: usize,
    ) -> Option<AgedOutput> {
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        clients
            .client_mut(self.client)
            .and_then(|client| {
                let mut state = self
                    .store
                    .state_mut(self.client);
                let ignored = client
                    .flags()
                    .intersects(CONTROL_IGNORE_FLAGS | ClientFlags::EXIT);
                if ignored
                    && !state
                        .as_deref()
                        .is_some_and(|state| {
                            state
                                .pane(pane_id)
                                .is_some()
                        })
                {
                    return None;
                }
                let state = state
                    .as_deref_mut()
                    .expect("control client missing state");
                let control_pane = state.ensure_pane(pane_id, pane_offset);
                if ignored
                    || !control_pane
                        .flags()
                        .is_empty()
                {
                    control_pane.discard_new_data(offset_unread, queued_unread);
                    crate::log_debug!(
                        "control_write_output: {}: ignoring pane {pane_id}",
                        LogBytes::new(client.name())
                    );
                    return None;
                }
                if let Some(aged) = check_output_age(client, state, pane_id) {
                    return Some(aged);
                }
                if new_size == 0 {
                    return None;
                }
                let became_pending = state.queue_pane_output(pane_id, queued_unread, new_size);
                crate::log_debug!(
                    "control_write_output: {}: new output block of {new_size} for {}",
                    LogBytes::new(client.name()),
                    pane_id,
                );
                if became_pending {
                    crate::log_debug!(
                        "control_write_output: {}: {pane_id} now pending",
                        LogBytes::new(client.name())
                    );
                }
                state.request_encode();
                None
            })
    }

    /// Encodes at most `limit` source bytes for one registered pending pane,
    /// flushing replies only after their preceding output blocks retire.
    /// Port of `control_write_pending()`. Missing/closed panes discard their
    /// blocks; age checks may pause or exit. Returns whether pane blocks remain.
    ///
    /// # Panics
    /// Panics if registered client/state, pane process or block invariants are broken while encoding.
    fn write_pending(&self, pane_id: PaneId, limit: usize) -> bool {
        let client_key = self.client;
        let now = get_timer();
        // Step 1: discard closed-pane barriers before any encoding so blocked replies can advance.
        let Some(pane) = self.pending_pane(pane_id) else {
            self.discard_missing_pane(pane_id);
            return false;
        };
        // Step 2: encode bounded chunks, retiring each barrier before releasing replies behind it.
        let mut message = None;
        let mut used = 0;
        while used != limit {
            let Some((sequence, block_size, created_at, offset, extended)) = self.next_pending_block(pane_id)
            else {
                break;
            };
            let aged = {
                let mut clients = self
                    .clients
                    .registry()
                    .borrow_mut();
                let client = clients
                    .client_mut(client_key)
                    .expect("encoding client is registered");
                self.store
                    .state_mut(client_key)
                    .and_then(|mut state| check_output_age(client, &mut state, pane_id))
            };
            if let Some(aged) = aged {
                if matches!(aged, AgedOutput::Paused) {
                    ControlReplies::new(self.clients, self.store, client_key)
                        .notify_fmt(|line| write!(line, "%pause {pane_id}"));
                }
                message = None;
                break;
            }
            let age = now.saturating_sub(created_at);
            {
                let clients = borrow_clients(self.clients);
                let client = clients
                    .client(client_key)
                    .expect("encoding client is registered");
                crate::log_debug!(
                    "control_write_pending: {}: output block {block_size} (age {age}) for {pane_id} (used {used}/{limit})",
                    LogBytes::new(client.name()),
                );
            }
            let size = block_size.min(limit - used);
            used += size;
            let pending = {
                let processes = borrow_pane_process(self.process);
                processes
                    .get(pane)
                    .map(|record| {
                        let io = record.io();
                        let mut output = message
                            .take()
                            .unwrap_or_else(|| OutputMessage::new(pane_id, age, extended));
                        let new_data = io.new_data(offset);
                        let new_size = new_data.len();
                        if new_size < size {
                            crate::fatalx!("not enough data: {new_size} < {size}");
                        }
                        output.extend(&new_data[..size]);
                        let mut offset = offset;
                        offset.advance(io.unread_len(offset), size);
                        (output, offset)
                    })
            };
            let (output, offset) = pending.expect("pending output pane is registered");
            message = Some(output);
            self.commit_pending_output(pane_id, sequence, offset, size, &mut message);
        }
        // Step 3: publish any trailing message before reporting whether this pane remains scheduled.
        self.finish_pending_output(pane_id, message)
    }

    /// Snapshots the next `control_write_pending()` barrier without holding a client borrow during encoding.
    /// Fields are sequence, remaining source bytes, monotonic creation milliseconds, sent cursor and extended mode.
    /// Missing client/state/pane or an empty pane queue stops encoding without creating state.
    ///
    /// # Panics
    /// Panics if a pane queue refers to a retired block or a reply rather than output.
    fn next_pending_block(
        &self,
        pane_id: PaneId,
    ) -> Option<(ControlBlockSequence, usize, u64, PaneBufferOffset, bool)> {
        let clients = borrow_clients(self.clients);
        let client = clients.client(self.client)?;
        let state = self
            .store
            .state(self.client)?;
        let control_pane = state.pane(pane_id)?;
        let sequence = control_pane.first_block()?;
        let block = state.block(sequence);
        Some((
            sequence,
            block.output_size(),
            block.created_at(),
            control_pane.offset(),
            client
                .flags()
                .intersects(ClientFlags::CONTROL_PAUSE_AFTER),
        ))
    }

    /// Resolves a session-linked pane with an open descriptor for `control_write_pending()`.
    /// Model/client guards release in their original order before the caller can mutate output state.
    fn pending_pane(&self, pane_id: PaneId) -> Option<PaneKey> {
        let client_key = self.client;
        let (models, clients) = borrow_models_and_clients(self.mux, self.clients);
        let key = clients.client_pane_key(&models, client_key, pane_id);
        key.filter(|key| {
            let processes = borrow_pane_process(self.process);
            processes
                .get(*key)
                .is_some_and(|record| {
                    record
                        .io()
                        .descriptor()
                        .is_some()
                })
        })
    }

    /// Retires a missing pane's barriers and flushes newly unblocked replies without moving other pane cursors.
    /// Port of `control_write_pending()`'s missing/closed-pane branch.
    ///
    /// # Panics
    /// Panics if the encoding client or its control state is no longer registered.
    fn discard_missing_pane(&self, pane_id: PaneId) {
        let client_key = self.client;
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(client_key)
            .expect("encoding client is registered");
        let mut state = self
            .store
            .state_mut(client_key)
            .expect("control client missing state");
        state.discard_pane_output(pane_id);
        state.flush_all_blocks(
            client.name(),
            client
                .pid()
                .as_raw(),
        );
    }

    /// Advances one output barrier and writes accumulated pane bytes before any reply it releases.
    /// `sequence` must be this pane's first block; `size` cannot exceed its remaining source bytes.
    ///
    /// # Panics
    /// Panics if the client/state or referenced output block is no longer registered.
    fn commit_pending_output(
        &self,
        pane_id: PaneId,
        sequence: ControlBlockSequence,
        offset: PaneBufferOffset,
        size: usize,
        message: &mut Option<OutputMessage>,
    ) {
        let client_key = self.client;
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(client_key)
            .expect("encoding client is registered");
        let mut state = self
            .store
            .state_mut(client_key)
            .expect("control client missing state");
        if state.consume_pane_output(pane_id, sequence, offset, size) && state.has_ready_reply() {
            // Replies still follow all pane bytes produced before their block.
            if let Some(message) = message.take() {
                state.write_data(
                    client.name(),
                    client
                        .pid()
                        .as_raw(),
                    message,
                );
            }
            state.flush_all_blocks(
                client.name(),
                client
                    .pid()
                    .as_raw(),
            );
        }
    }

    /// Writes a trailing `control_write_pending()` message and rechecks pending blocks under the same client borrow.
    /// A discarded age-limited message is `None`; no header or newline is emitted for it.
    ///
    /// # Panics
    /// Panics if the encoding client or the state needed to write its message has disappeared.
    fn finish_pending_output(&self, pane_id: PaneId, message: Option<OutputMessage>) -> bool {
        let client_key = self.client;
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(client_key)
            .expect("encoding client is registered");
        let mut state = self
            .store
            .state_mut(client_key);
        if let Some(message) = message {
            state
                .as_deref_mut()
                .expect("control client missing state")
                .write_data(
                    client.name(),
                    client
                        .pid()
                        .as_raw(),
                    message,
                );
        }
        state
            .as_deref()
            .and_then(|state| state.pane(pane_id))
            .is_some_and(|pane| {
                pane.first_block()
                    .is_some()
            })
    }

    /// Encodes pending pane output up to CONTROL_BUFFER_HIGH bytes in flight.
    /// This is the upstream write callback without EV_WRITE enable/disable.
    /// Port of `control_write_callback()`; the client must be registered.
    /// Divides available space among pending panes and removes drained entries
    /// without skipping the next pane. Escaping can grow the encoded byte count.
    fn encode(&self) {
        let client_key = self.client;
        let store = self.store;
        {
            let mut clients = self
                .clients
                .registry()
                .borrow_mut();
            let client = clients
                .client_mut(client_key)
                .expect("encoding client is registered");
            let mut state = store
                .state_mut(client_key)
                .expect("control client missing state");
            state.flush_all_blocks(
                client.name(),
                client
                    .pid()
                    .as_raw(),
            );
        }
        loop {
            let limit = {
                let clients = borrow_clients(self.clients);
                let Some(client) = clients.client(client_key) else {
                    break;
                };
                let Some(state) = store.state(client_key) else {
                    break;
                };
                let queued = state.write_queue_bytes();
                let pending_count = state.pending_count();
                if queued >= CONTROL_BUFFER_HIGH || pending_count == 0 {
                    break;
                }
                let space = CONTROL_BUFFER_HIGH - queued;
                crate::log_debug!(
                    "control_write_callback: {}: {space} bytes available, {pending_count} panes",
                    LogBytes::new(client.name()),
                );
                (space / pending_count / 3).max(CONTROL_WRITE_MINIMUM)
            };
            let mut index = 0;
            loop {
                let pane = {
                    let clients = borrow_clients(self.clients);
                    let Some(_client) = clients.client(client_key) else {
                        break;
                    };
                    let Some(state) = store.state(client_key) else {
                        break;
                    };
                    if state.write_queue_bytes() >= CONTROL_BUFFER_HIGH {
                        break;
                    }
                    state.pending_pane(index)
                };
                let Some(pane_id) = pane else { break };
                if !self.write_pending(pane_id, limit) {
                    let mut clients = self
                        .clients
                        .registry()
                        .borrow_mut();
                    if let Some(mut state) = clients
                        .client_mut(client_key)
                        .and_then(|_| store.state_mut(client_key))
                    {
                        state.remove_pending_pane(index);
                    }
                } else {
                    index += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::{CONTROL_BUFFER_LOW, ControlOutputQueue};
    use crate::control::ControlState;
    use crate::control::control_replies::ControlLine;
    use crate::control::control_state::ControlBlockKind;
    use crate::control::test_support::ControlFixture;
    use crate::control::transport::ControlOutput;

    mod backpressure {
        use super::{CONTROL_BUFFER_LOW, encode_with_queued};

        /// Given write queues straddling 512 bytes, when encoding is considered, then only low queues drain replies.
        #[test]
        fn low_watermark_is_inclusive() {
            // Given
            for queued in [CONTROL_BUFFER_LOW - 1, CONTROL_BUFFER_LOW, CONTROL_BUFFER_LOW + 1] {
                // When
                let (pending, bytes) = encode_with_queued(queued);
                // Then
                assert_eq!(pending, queued > CONTROL_BUFFER_LOW, "queued {queued}");
                let expected = if pending { queued } else { queued + b"%pause %7\n".len() };
                assert_eq!(bytes, expected, "queued {queued}");
            }
        }
    }

    fn encode_with_queued(queued: usize) -> (bool, usize) {
        let (stream, _peer) = UnixStream::pair().expect("failed to create control output");
        let output = ControlOutput::from_descriptor(stream.into());
        let endpoint = output
            .endpoint()
            .expect("a socket must use the pollable endpoint");
        endpoint
            .borrow_mut()
            .write(&vec![b'o'; queued]);
        let mut state = ControlState::new();
        state.install_endpoints(None, output);
        let line = ControlLine::new(|writer| writer.bytes(b"%pause %7"));
        state.append_block(ControlBlockKind::Reply(line));
        let fixture = ControlFixture::new();
        let key = fixture.client(b"control-alloc");
        let store = fixture
            .borrow()
            .store();
        store.install(key, state);
        ControlOutputQueue::new(
            fixture
                .borrow()
                .clients()
                .clients(),
            store,
            fixture
                .borrow()
                .mux()
                .mux(),
            fixture
                .borrow()
                .mux()
                .process(),
            key,
        )
        .encode_at_low_watermark();
        {
            let state = store
                .state(key)
                .expect("test client lost control state");
            (state.has_blocks(), state.write_queue_bytes())
        }
    }

    #[test]
    fn a_stored_line_waits_while_the_write_queue_is_above_the_low_watermark() {
        let queued = CONTROL_BUFFER_LOW + 1;
        assert_eq!(encode_with_queued(queued), (true, queued));
    }

    #[test]
    fn a_stored_line_is_flushed_once_the_write_queue_is_at_the_low_watermark() {
        let queued = CONTROL_BUFFER_LOW;
        assert_eq!(encode_with_queued(queued), (false, queued + b"%pause %7\n".len()));
    }
}
