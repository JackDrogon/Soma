use std::io::Write;

use bstr::BString;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_client::{Client, ClientFlags};
use crate::app::tmux::get_timer;
use crate::mux::PaneId;
use crate::mux::model::{ClientKey, PaneKey};
use crate::mux::window::{Pane, PaneBufferOffset};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::probe;

use super::reply::{ControlReplies, control_log_precision};
use super::state::{ControlBlock, ControlBlockKind, ControlPaneFlags, control_out_of_memory};

pub(super) const CONTROL_BUFFER_LOW: usize = 512;
const CONTROL_BUFFER_HIGH: usize = 8192;
const CONTROL_WRITE_MINIMUM: usize = 32;
const CONTROL_MAXIMUM_AGE: u64 = 300000;
pub const CONTROL_IGNORE_FLAGS: ClientFlags = ClientFlags::CONTROL_NO_OUTPUT.union(ClientFlags::UNATTACHED);

enum AgedOutput {
    Paused,
    Exiting,
}

fn control_check_age(client: &mut Client, pane_id: PaneId) -> Option<AgedOutput> {
    let sequence = client
        .control_state()
        .and_then(|state| state.pane(pane_id))
        .and_then(|control_pane| {
            control_pane
                .blocks
                .front()
                .copied()
        })?;
    let block_time = client
        .control_state()
        .expect("control client missing state")
        .block(sequence)
        .created_at;
    let now = get_timer();
    if block_time >= now {
        return None;
    }
    let age = now - block_time;
    crate::log_debug!("control_check_age: {}: {pane_id} is {age} behind", LogBytes(client.name()));
    if client
        .flags
        .intersects(ClientFlags::CONTROL_PAUSE_AFTER)
    {
        if age < u64::from(client.pause_age) {
            return None;
        }
        client
            .control_state_mut()
            .expect("control client missing state")
            .pane_mut(pane_id)
            .expect("aged control pane is registered")
            .flags
            .insert(ControlPaneFlags::PAUSED);
        let state = client
            .control_state_mut()
            .expect("control client missing state");
        state.discard_pane_output(pane_id);
        Some(AgedOutput::Paused)
    } else {
        if age < CONTROL_MAXIMUM_AGE {
            return None;
        }
        client.exit_message = Some(BString::from(b"too far behind"));
        client
            .flags
            .insert(ClientFlags::EXIT);
        client
            .control_state_mut()
            .expect("control client missing state")
            .discard();
        Some(AgedOutput::Exiting)
    }
}

fn control_write_output(core: &CoreState, client_key: ClientKey, pane_key: PaneKey) {
    let snapshot = core.with_registry(|registry| {
        let client = registry.client(client_key)?;
        let pane = registry.pane(pane_key)?;
        let state = client
            .control_state()
            .expect("control client missing state");
        let queued = state
            .pane(pane.id)
            .map_or(pane.offset, |pane| pane.queued);
        let offset = state
            .pane(pane.id)
            .map_or(pane.offset, |pane| pane.offset);
        Some((
            pane.id,
            pane.offset,
            pane.new_data(queued)
                .len(),
            pane.unread_len(queued),
            pane.unread_len(offset),
        ))
    });
    let Some((pane_id, pane_offset, new_size, queued_unread, offset_unread)) = snapshot else {
        return;
    };
    let aged = core.with_registry_mut(|registry| {
        let client = registry.client_mut(client_key)?;
        if client
            .flags
            .intersects(CONTROL_IGNORE_FLAGS | ClientFlags::EXIT)
        {
            let registered = client
                .control_state()
                .is_some_and(|state| {
                    state
                        .pane(pane_id)
                        .is_some()
                });
            if !registered {
                return None;
            }
        } else {
            let state = client
                .control_state_mut()
                .expect("control client missing state");
            state.ensure_pane(pane_id, pane_offset);
            if state
                .pane(pane_id)
                .expect("the control pane was just ensured")
                .flags
                .is_empty()
            {
                if let Some(aged) = control_check_age(client, pane_id) {
                    return Some(aged);
                }
                let new_size = {
                    let state = client
                        .control_state_mut()
                        .expect("control client missing state");
                    let control_pane = state
                        .pane_mut(pane_id)
                        .expect("the control pane was just ensured");
                    if new_size == 0 {
                        return None;
                    }
                    control_pane
                        .queued
                        .advance(queued_unread, new_size);
                    if control_pane
                        .blocks
                        .try_reserve(1)
                        .is_err()
                    {
                        control_out_of_memory(size_of::<ControlBlock>());
                    }
                    new_size
                };
                let became_pending = {
                    let state = client
                        .control_state_mut()
                        .expect("control client missing state");
                    let sequence = state.append_block(ControlBlockKind::Output {
                        remaining: new_size,
                    });
                    let control_pane = state
                        .pane_mut(pane_id)
                        .expect("the control pane was just ensured");
                    control_pane
                        .blocks
                        .push_back(sequence);
                    let became_pending = !control_pane.pending;
                    if became_pending {
                        state.queue_pending_pane(pane_id);
                    }
                    became_pending
                };
                crate::log_debug!(
                    "control_write_output: {}: new output block of {new_size} for {}",
                    LogBytes(client.name()),
                    pane_id,
                );
                if became_pending {
                    crate::log_debug!(
                        "control_write_output: {}: {pane_id} now pending",
                        LogBytes(client.name())
                    );
                }
                control_request_encode(client);
                return None;
            }
        }
        crate::log_debug!("control_write_output: {}: ignoring pane {pane_id}", LogBytes(client.name()));
        let state = client
            .control_state_mut()
            .expect("control client missing state");
        let control_pane = state
            .pane_mut(pane_id)
            .expect("ignored output has a registered control pane");
        control_pane
            .offset
            .advance(offset_unread, usize::MAX);
        control_pane
            .queued
            .advance(queued_unread, usize::MAX);
        None
    });
    if matches!(aged, Some(AgedOutput::Paused)) {
        ControlReplies::new(core, client_key).notify_fmt(|line| write!(line, "%pause {pane_id}"));
    }
}

pub(super) fn control_request_encode(client: &mut Client) {
    let Some(state) = client.control_state_mut() else {
        return;
    };
    match state
        .output
        .endpoint()
    {
        Some(endpoint) => endpoint
            .borrow_mut()
            .request_writable(),
        None => state.encode_requested = true,
    }
}

fn control_at_low_watermark(client: &Client) -> bool {
    client
        .control_state()
        .is_some_and(|state| state.write_queue_bytes() <= CONTROL_BUFFER_LOW)
}

/// Pane-output production and backpressure for one registered control client.
#[derive(Clone, Copy)]
pub(super) struct ControlOutputQueue<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> ControlOutputQueue<'a> {
    /// Borrows the output queue without extending the client's lifetime.
    pub(super) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Tops up output only at the upstream write callback's low watermark.
    /// Topping up a fuller queue would drain aged blocks early and delay `%pause`.
    pub(super) fn encode_at_low_watermark(&self) {
        let ready = self
            .core
            .with_registry(|registry| {
                registry
                    .client(self.client)
                    .is_some_and(control_at_low_watermark)
            });
        if ready {
            control_encode(self.core, self.client);
        }
    }

    /// Queues newly produced pane bytes for this control client.
    pub(crate) fn write_output(&self, pane: PaneKey) {
        let linked = self
            .core
            .with_registry(|registry| {
                let Some(session) = registry.client_session(self.client) else {
                    return false;
                };
                let Some(window) = registry
                    .pane(pane)
                    .and_then(Pane::window_key)
                else {
                    return false;
                };
                session
                    .windows
                    .values()
                    .any(|key| {
                        registry
                            .winlink(*key)
                            .is_some_and(|winlink| winlink.window_key() == Some(window))
                    })
            });
        if !linked {
            return;
        }
        control_write_output(self.core, self.client, pane);
    }
}

fn control_flush_all_blocks(client: &mut Client) {
    let client_name = BString::from(client.name());
    let client_pid = client
        .pid
        .as_raw();
    let state = client
        .control_state_mut()
        .expect("control client missing state");
    let probe_before = probe::measure(|| state.write_queue_bytes());
    while let Some((sequence, block)) = state
        .blocks
        .front()
    {
        if !matches!(&block.kind, ControlBlockKind::Reply(_)) {
            break;
        }
        let sequence = *sequence;
        let block = state.remove_block(sequence);
        let ControlBlockKind::Reply(line) = block.kind else {
            unreachable!("the first block was checked as a reply")
        };
        let line_bytes = line.as_bytes();
        let logged_line = c_string_bytes(&line_bytes[..control_log_precision(line_bytes.len()) as usize]);
        crate::log_debug!(
            "control_flush_all_blocks: {}: flushing line: {}",
            LogBytes(&client_name),
            LogBytes(logged_line),
        );
        state.queue_bytes(line_bytes);
        state.queue_bytes(b"\n");
    }
    probe::observe_control_queue(client_pid, "control_flush_all_blocks", probe_before, || {
        state.write_queue_bytes()
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OutputMessage {
    bytes: Vec<u8>,
}

impl OutputMessage {
    fn new(pane: PaneId, age: u64, extended: bool) -> Self {
        let mut bytes = Vec::new();
        if extended {
            write!(&mut bytes, "%extended-output {pane} {age} : ")
                .expect("writing to a byte vector cannot fail");
        } else {
            write!(&mut bytes, "%output {pane} ").expect("writing to a byte vector cannot fail");
        }
        Self {
            bytes,
        }
    }

    fn extend(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte < b' ' || byte == b'\\' {
                self.bytes
                    .extend_from_slice(&[
                        b'\\',
                        b'0' + ((byte >> 6) & 0o7),
                        b'0' + ((byte >> 3) & 0o7),
                        b'0' + (byte & 0o7),
                    ]);
            } else {
                self.bytes
                    .push(byte);
            }
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

fn control_append_data(
    extended: bool,
    mut offset: PaneBufferOffset,
    age: u64,
    message: Option<OutputMessage>,
    pane: &Pane,
    size: usize,
) -> (OutputMessage, PaneBufferOffset) {
    let mut message = message.unwrap_or_else(|| OutputMessage::new(pane.id, age, extended));
    let new_data = pane.new_data(offset);
    let new_size = new_data.len();
    if new_size < size {
        crate::fatalx!("not enough data: {new_size} < {size}");
    }
    message.extend(&new_data[..size]);
    let unread = pane.unread_len(offset);
    offset.advance(unread, size);
    (message, offset)
}

fn control_write_data(client: &mut Client, message: OutputMessage) {
    let client_name = BString::from(client.name());
    let client_pid = client
        .pid
        .as_raw();
    let state = client
        .control_state_mut()
        .expect("control client missing state");
    let probe_before = probe::measure(|| state.write_queue_bytes());
    let message_bytes = message.as_bytes();
    let logged_message = c_string_bytes(&message_bytes[..control_log_precision(message_bytes.len()) as usize]);
    crate::log_debug!("control_write_data: {}: {}", LogBytes(&client_name), LogBytes(logged_message),);
    let mut bytes = message.into_bytes();
    bytes.push(b'\n');
    state.queue_bytes(&bytes);
    probe::observe_control_queue(client_pid, "control_write_data", probe_before, || state.write_queue_bytes());
}

fn control_write_pending(core: &CoreState, client_key: ClientKey, pane_id: PaneId, limit: usize) -> bool {
    let now = get_timer();
    let pane = core.with_registry(|registry| {
        let key = registry.client_pane_key(client_key, pane_id)?;
        registry
            .pane(key)?
            .descriptor()?;
        Some(key)
    });
    let Some(pane) = pane else {
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("encoding client is registered");
            client
                .control_state_mut()
                .expect("control client missing state")
                .discard_pane_output(pane_id);
            control_flush_all_blocks(client);
        });
        return false;
    };
    let mut message = None;
    let mut used = 0;
    while used != limit {
        let next = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            let state = client.control_state()?;
            let control_pane = state.pane(pane_id)?;
            let sequence = *control_pane
                .blocks
                .front()?;
            let block = state.block(sequence);
            let ControlBlockKind::Output {
                remaining,
            } = block.kind
            else {
                unreachable!("a pane block always refers to output")
            };
            Some((
                sequence,
                remaining,
                block.created_at,
                control_pane.offset,
                client
                    .flags
                    .intersects(ClientFlags::CONTROL_PAUSE_AFTER),
            ))
        });
        let Some((sequence, block_size, created_at, offset, extended)) = next else {
            break;
        };
        let aged = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("encoding client is registered");
            control_check_age(client, pane_id)
        });
        if let Some(aged) = aged {
            if matches!(aged, AgedOutput::Paused) {
                ControlReplies::new(core, client_key).notify_fmt(|line| write!(line, "%pause {pane_id}"));
            }
            message = None;
            break;
        }
        let age = now.saturating_sub(created_at);
        core.with_registry(|registry| {
            let client = registry.client(client_key).expect("encoding client is registered");
            crate::log_debug!(
                "control_write_pending: {}: output block {block_size} (age {age}) for {pane_id} (used {used}/{limit})",
                LogBytes(client.name()),
            );
        });
        let size = block_size.min(limit - used);
        used += size;
        let (output, offset) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("pending output pane is registered");
            control_append_data(extended, offset, age, message.take(), pane, size)
        });
        message = Some(output);
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("encoding client is registered");
            let state = client
                .control_state_mut()
                .expect("control client missing state");
            state
                .pane_mut(pane_id)
                .expect("pending control pane is registered")
                .offset = offset;
            let ControlBlockKind::Output {
                remaining,
            } = &mut state
                .block_mut(sequence)
                .kind
            else {
                unreachable!("a pane block always refers to output")
            };
            *remaining -= size;
            if *remaining != 0 {
                return;
            }
            state
                .pane_mut(pane_id)
                .expect("pending control pane is registered")
                .blocks
                .pop_front()
                .expect("the completed block is first for its pane");
            state.remove_block(sequence);
            if state
                .blocks
                .front()
                .is_some_and(|(_, block)| matches!(block.kind, ControlBlockKind::Reply(_)))
            {
                // Replies still follow all pane bytes produced before their block.
                if let Some(message) = message.take() {
                    control_write_data(client, message);
                }
                control_flush_all_blocks(client);
            }
        });
    }
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("encoding client is registered");
        if let Some(message) = message {
            control_write_data(client, message);
        }
        client
            .control_state()
            .and_then(|state| state.pane(pane_id))
            .is_some_and(|pane| {
                !pane
                    .blocks
                    .is_empty()
            })
    })
}

/// Encode pending pane output up to CONTROL_BUFFER_HIGH bytes in flight
/// (upstream control_write_callback, minus the EV_WRITE enable/disable).
fn control_encode(core: &CoreState, client_key: ClientKey) {
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("encoding client is registered");
        control_flush_all_blocks(client);
    });
    loop {
        let limit = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            let state = client.control_state()?;
            let queued = state.write_queue_bytes();
            let pending_count = state
                .pending_panes
                .len();
            if queued >= CONTROL_BUFFER_HIGH || pending_count == 0 {
                return None;
            }
            let space = CONTROL_BUFFER_HIGH - queued;
            crate::log_debug!(
                "control_write_callback: {}: {space} bytes available, {pending_count} panes",
                LogBytes(client.name()),
            );
            Some((space / pending_count / 3).max(CONTROL_WRITE_MINIMUM))
        });
        let Some(limit) = limit else { break };
        let mut index = 0;
        loop {
            let pane = core.with_registry(|registry| {
                let state = registry
                    .client(client_key)?
                    .control_state()?;
                if state.write_queue_bytes() >= CONTROL_BUFFER_HIGH {
                    return None;
                }
                state
                    .pending_panes
                    .get(index)
                    .copied()
            });
            let Some(pane_id) = pane else { break };
            if !control_write_pending(core, client_key, pane_id, limit) {
                core.with_registry_mut(|registry| {
                    let state = registry
                        .client_mut(client_key)?
                        .control_state_mut()?;
                    state.remove_pending_pane(index);
                    Some(())
                });
            } else {
                index += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::{CONTROL_BUFFER_LOW, OutputMessage, control_at_low_watermark, control_flush_all_blocks};
    use crate::control::reply::ControlLine;
    use crate::control::state::ControlBlockKind;
    use crate::control::state::ControlState;
    use crate::control::tests::control_client;
    use crate::control::transport::control_create_write_target;
    use crate::mux::PaneId;
    use crate::runtime::io::ModelLink;

    mod backpressure {
        use super::*;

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
        let output = control_create_write_target(stream.into(), ModelLink::Role);
        let endpoint = output
            .endpoint()
            .expect("a socket must use the pollable endpoint");
        endpoint
            .borrow_mut()
            .write(&vec![b'o'; queued]);
        let mut state = ControlState::new();
        state.output = output;
        let line = ControlLine::new(|writer| writer.bytes(b"%pause %7"));
        state.append_block(ControlBlockKind::Reply(line));
        let mut client = control_client(state);
        if control_at_low_watermark(&client) {
            control_flush_all_blocks(&mut client);
        }
        let state = client
            .control_state()
            .expect("test client lost control state");
        (
            !state
                .blocks
                .is_empty(),
            state.write_queue_bytes(),
        )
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

    #[test]
    fn output_encoding_preserves_binary_bytes_and_octal_escaping() {
        let mut message = OutputMessage::new(PaneId::new(7), 0, false);
        message.extend(b"A\0\n\\\x1f \x7f\xff");
        assert_eq!(message.into_bytes(), b"%output %7 A\\000\\012\\134\\037 \x7f\xff");
    }

    #[test]
    fn extended_output_accumulates_chunks_under_one_header() {
        let mut message = OutputMessage::new(PaneId::new(42), 1234, true);
        message.extend(b"first");
        message.extend(b"\nsecond");
        assert_eq!(message.into_bytes(), b"%extended-output %42 1234 : first\\012second");
    }
}
