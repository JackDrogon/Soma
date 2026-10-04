use std::io::Write;

use bstr::BString;

use super::reply::ControlReplies;
use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_client::{Client, ClientFlags};
use crate::app::tmux::get_timer;
use crate::mux::PaneId;
use crate::mux::model::{ClientKey, PaneKey};
use crate::mux::window::Pane;
pub(super) const CONTROL_BUFFER_LOW: usize = 512;
const CONTROL_BUFFER_HIGH: usize = 8192;
const CONTROL_WRITE_MINIMUM: usize = 32;
pub const CONTROL_IGNORE_FLAGS: ClientFlags = ClientFlags::CONTROL_NO_OUTPUT.union(ClientFlags::UNATTACHED);

pub(super) enum AgedOutput {
    Paused,
    Exiting,
}

fn check_output_age(client: &mut Client, pane_id: PaneId) -> Option<AgedOutput> {
    let pause_age = client
        .flags()
        .contains(ClientFlags::CONTROL_PAUSE_AFTER)
        .then(|| client.pause_age());
    let (state, name, _) = client.control_state_with_identity()?;
    let aged = state.check_age(pane_id, name, pause_age)?;
    if matches!(aged, AgedOutput::Exiting) {
        client.exit_with_message(BString::from(b"too far behind"));
        client
            .control_state_mut()
            .expect("control client missing state")
            .discard();
    }
    Some(aged)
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
                    .and_then(Client::control_state)
                    .is_some_and(|state| state.write_queue_bytes() <= CONTROL_BUFFER_LOW)
            });
        if ready {
            self.encode();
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
                    .windows()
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
        let snapshot = self
            .core
            .with_registry(|registry| {
                let client = registry.client(self.client)?;
                let pane = registry.pane(pane)?;
                let state = client
                    .control_state()
                    .expect("control client missing state");
                let control_pane = state.pane(pane.id());
                let queued = control_pane.map_or(*pane.output_offset(), |pane| pane.queued());
                let offset = control_pane.map_or(*pane.output_offset(), |pane| pane.offset());
                Some((
                    pane.id(),
                    *pane.output_offset(),
                    pane.new_data(queued)
                        .len(),
                    pane.unread_len(queued),
                    pane.unread_len(offset),
                ))
            });
        let Some((pane_id, pane_offset, new_size, queued_unread, offset_unread)) = snapshot else {
            return;
        };
        let aged = self
            .core
            .with_registry_mut(|registry| {
                let client = registry.client_mut(self.client)?;
                let ignored = client
                    .flags()
                    .intersects(CONTROL_IGNORE_FLAGS | ClientFlags::EXIT);
                if ignored
                    && !client
                        .control_state()
                        .is_some_and(|state| {
                            state
                                .pane(pane_id)
                                .is_some()
                        })
                {
                    return None;
                }
                let state = client
                    .control_state_mut()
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
                        LogBytes(client.name())
                    );
                    return None;
                }
                if let Some(aged) = check_output_age(client, pane_id) {
                    return Some(aged);
                }
                if new_size == 0 {
                    return None;
                }
                let became_pending = client
                    .control_state_mut()
                    .expect("control client missing state")
                    .queue_pane_output(pane_id, queued_unread, new_size);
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
                client
                    .control_state_mut()
                    .expect("control client missing state")
                    .request_encode();
                None
            });
        if matches!(aged, Some(AgedOutput::Paused)) {
            ControlReplies::new(self.core, self.client).notify_fmt(|line| write!(line, "%pause {pane_id}"));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OutputMessage {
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

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

impl ControlOutputQueue<'_> {
    // One pane's budgeted turn preserves reply ordering between output blocks.
    fn write_pending(&self, pane_id: PaneId, limit: usize) -> bool {
        let core = self.core;
        let client_key = self.client;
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
                let (state, name, pid) = client
                    .control_state_with_identity()
                    .expect("control client missing state");
                state.discard_pane_output(pane_id);
                state.flush_all_blocks(name, pid.as_raw());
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
            });
            let Some((sequence, block_size, created_at, offset, extended)) = next else {
                break;
            };
            let aged = core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client_key)
                    .expect("encoding client is registered");
                check_output_age(client, pane_id)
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
                let mut output = message
                    .take()
                    .unwrap_or_else(|| OutputMessage::new(pane.id(), age, extended));
                let new_data = pane.new_data(offset);
                let new_size = new_data.len();
                if new_size < size {
                    crate::fatalx!("not enough data: {new_size} < {size}");
                }
                output.extend(&new_data[..size]);
                let mut offset = offset;
                offset.advance(pane.unread_len(offset), size);
                (output, offset)
            });
            message = Some(output);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client_key)
                    .expect("encoding client is registered");
                let (state, name, pid) = client
                    .control_state_with_identity()
                    .expect("control client missing state");
                if !state.consume_pane_output(pane_id, sequence, offset, size) {
                    return;
                }
                if state.has_ready_reply() {
                    // Replies still follow all pane bytes produced before their block.
                    if let Some(message) = message.take() {
                        state.write_data(name, pid.as_raw(), message);
                    }
                    state.flush_all_blocks(name, pid.as_raw());
                }
            });
        }
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("encoding client is registered");
            if let Some(message) = message {
                let (state, name, pid) = client
                    .control_state_with_identity()
                    .expect("control client missing state");
                state.write_data(name, pid.as_raw(), message);
            }
            client
                .control_state()
                .and_then(|state| state.pane(pane_id))
                .is_some_and(|pane| {
                    pane.first_block()
                        .is_some()
                })
        })
    }

    /// Encodes pending pane output up to CONTROL_BUFFER_HIGH bytes in flight.
    /// This is the upstream write callback without EV_WRITE enable/disable.
    fn encode(&self) {
        let core = self.core;
        let client_key = self.client;
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(client_key)
                .expect("encoding client is registered");
            let (state, name, pid) = client
                .control_state_with_identity()
                .expect("control client missing state");
            state.flush_all_blocks(name, pid.as_raw());
        });
        loop {
            let limit = core.with_registry(|registry| {
                let client = registry.client(client_key)?;
                let state = client.control_state()?;
                let queued = state.write_queue_bytes();
                let pending_count = state.pending_count();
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
                    state.pending_pane(index)
                });
                let Some(pane_id) = pane else { break };
                if !self.write_pending(pane_id, limit) {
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
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::{CONTROL_BUFFER_LOW, ControlOutputQueue, OutputMessage};
    use crate::control::reply::ControlLine;
    use crate::control::state::ControlBlockKind;
    use crate::control::state::ControlState;
    use crate::control::transport::ControlOutput;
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
        let output = ControlOutput::from_descriptor(stream.into(), ModelLink::Role);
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
        let core = crate::app::core::test_support::test_core();
        let key = crate::app::server_client::test_support::register_test_client(&core, b"control-alloc");
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .unwrap();
            client.install_control_state(state);
        });
        ControlOutputQueue::new(&core, key).encode_at_low_watermark();
        core.with_registry(|registry| {
            let client = registry
                .client(key)
                .unwrap();
            let state = client
                .control_state()
                .expect("test client lost control state");
            (state.has_blocks(), state.write_queue_bytes())
        })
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

    mod binary_output {
        use super::*;

        /// Given every byte value, when chunks are encoded, then only control bytes and backslash are escaped.
        #[test]
        fn chunk_boundaries_preserve_every_byte() {
            // Given
            let bytes: Vec<u8> = (0..=u8::MAX).collect();
            let mut expected = b"%output %7 ".to_vec();
            for &byte in &bytes {
                if byte < b' ' || byte == b'\\' {
                    expected.extend_from_slice(format!("\\{byte:03o}").as_bytes());
                } else {
                    expected.push(byte);
                }
            }

            // When / Then
            for split in [0, 1, 31, 32, 92, 128, 255, 256] {
                let mut message = OutputMessage::new(PaneId::new(7), 0, false);
                message.extend(&bytes[..split]);
                message.extend(&bytes[split..]);
                assert_eq!(message.into_bytes(), expected, "split {split}");
            }
        }
    }
}
