use std::io::Write;
use std::ptr;

use bstr::BString;

use crate::app::log::LogBytes;
use crate::app::server_client::{Client, ClientFlags};
use crate::app::tmux::get_timer;
use crate::mux::PaneId;
use crate::mux::window::{
    Pane, window_pane_fd, window_pane_find_by_id, window_pane_get_new_data, window_pane_update_used_data,
    winlink_find_by_window,
};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::probe;

use super::reply::control_log_precision;
use super::state::{ControlBlock, ControlBlockKind, ControlPane, ControlPaneFlags, control_out_of_memory};

pub(super) const CONTROL_BUFFER_LOW: usize = 512;
const CONTROL_BUFFER_HIGH: usize = 8192;
const CONTROL_WRITE_MINIMUM: usize = 32;
const CONTROL_MAXIMUM_AGE: u64 = 300000;
pub const CONTROL_IGNORE_FLAGS: ClientFlags = ClientFlags::CONTROL_NO_OUTPUT.union(ClientFlags::UNATTACHED);

unsafe fn control_check_age(client: *mut Client, pane: *mut Pane) -> i32 {
    let pane_id = (*pane).id;
    let Some(sequence) = (*client)
        .control_state()
        .and_then(|state| state.pane(pane_id))
        .and_then(|control_pane| {
            control_pane
                .blocks
                .front()
                .copied()
        })
    else {
        return 0 as i32;
    };
    let block_time = (*client)
        .control_state()
        .expect("control client missing state")
        .block(sequence)
        .created_at;
    let now = get_timer();
    if block_time >= now {
        return 0 as i32;
    }
    let age = now - block_time;
    crate::log_debug!("control_check_age: {}: {} is {age} behind", LogBytes((*client).name()), (*pane).id);
    if (*client)
        .flags
        .intersects(ClientFlags::CONTROL_PAUSE_AFTER)
    {
        if age < u64::from((*client).pause_age) {
            return 0 as i32;
        }
        (*client)
            .control_state_mut()
            .expect("control client missing state")
            .pane_mut(pane_id)
            .expect("aged control pane is registered")
            .flags
            .insert(ControlPaneFlags::PAUSED);
        let state = (*client)
            .control_state_mut()
            .expect("control client missing state");
        state.discard_pane_output(pane_id);
        let (core, client_key) = (*client).registry_identity();
        core.state()
            .control(client_key)
            .notify_fmt(|line| write!(line, "%pause {pane_id}"));
    } else {
        if age < CONTROL_MAXIMUM_AGE {
            return 0 as i32;
        }
        (*client).exit_message = Some(BString::from(b"too far behind"));
        (*client)
            .flags
            .insert(ClientFlags::EXIT);
        (*client)
            .control_state_mut()
            .expect("control client missing state")
            .discard();
    }
    return 1 as i32;
}

pub unsafe fn control_write_output(client: *mut Client, pane_pointer: *mut Pane) {
    let mut new_size: usize = 0;
    let session = (*client).session();
    let pane = &*pane_pointer;
    if winlink_find_by_window(&raw mut (*session).windows, pane.window()).is_null() {
        return;
    }
    if (*client)
        .flags
        .intersects(CONTROL_IGNORE_FLAGS | ClientFlags::EXIT)
    {
        let registered = (*client)
            .control_state()
            .is_some_and(|state| {
                state
                    .pane(pane.id)
                    .is_some()
            });
        if !registered {
            return;
        }
    } else {
        let state = (*client)
            .control_state_mut()
            .expect("control client missing state");
        state.ensure_pane(pane.id, pane.offset);
        if state
            .pane(pane.id)
            .expect("the control pane was just ensured")
            .flags
            .is_empty()
        {
            if control_check_age(client, pane_pointer) != 0 {
                return;
            }
            {
                let state = (*client)
                    .control_state_mut()
                    .expect("control client missing state");
                let control_pane = state
                    .pane_mut(pane.id)
                    .expect("the control pane was just ensured");
                window_pane_get_new_data(pane_pointer, &raw mut control_pane.queued, &raw mut new_size);
                if new_size == 0 {
                    return;
                }
                window_pane_update_used_data(pane_pointer, &raw mut control_pane.queued, new_size);
                if control_pane
                    .blocks
                    .try_reserve(1)
                    .is_err()
                {
                    control_out_of_memory(size_of::<ControlBlock>());
                }
            }
            let state = (*client)
                .control_state_mut()
                .expect("control client missing state");
            let sequence = state.append_block(ControlBlockKind::Output {
                remaining: new_size,
            });
            let control_pane = state
                .pane_mut(pane.id)
                .expect("the control pane was just ensured");
            control_pane
                .blocks
                .push_back(sequence);
            crate::log_debug!(
                "control_write_output: {}: new output block of {new_size} for {}",
                LogBytes((*client).name()),
                pane.id,
            );
            if !control_pane.pending {
                crate::log_debug!(
                    "control_write_output: {}: {} now pending",
                    LogBytes((*client).name()),
                    pane.id,
                );
                state.queue_pending_pane(pane.id);
            }
            control_request_encode(client);
            return;
        }
    }
    crate::log_debug!("control_write_output: {}: ignoring pane {}", LogBytes((*client).name()), pane.id,);
    let state = (*client)
        .control_state_mut()
        .expect("control client missing state");
    let control_pane = state
        .pane_mut(pane.id)
        .expect("ignored output has a registered control pane");
    window_pane_update_used_data(pane_pointer, &raw mut control_pane.offset, usize::MAX);
    window_pane_update_used_data(pane_pointer, &raw mut control_pane.queued, usize::MAX);
}

pub(super) unsafe fn control_request_encode(client: *mut Client) {
    let Some(state) = (*client).control_state_mut() else {
        return;
    };
    let endpoint = state
        .output
        .endpoint()
        .get();
    if endpoint.is_null() {
        state.encode_requested = true;
    } else {
        (*endpoint).request_writable();
    }
}

/// When upstream's write callback would run: libevent called it only with the
/// output buffer at or below CONTROL_BUFFER_LOW. Topping up a fuller queue
/// keeps it near CONTROL_BUFFER_HIGH, moves a pane's oldest blocks out before
/// their age is checked, and delays or skips `%pause`.
pub(super) unsafe fn control_encode_at_low_watermark(client: *mut Client) {
    let Some(state) = (*client).control_state() else {
        return;
    };
    if state.write_queue_bytes() <= CONTROL_BUFFER_LOW {
        control_encode(client);
    }
}

unsafe fn control_flush_all_blocks(client: *mut Client) {
    let client_name = BString::from((*client).name());
    let client_pid = (*client)
        .pid
        .as_raw();
    let state = (*client)
        .control_state_mut()
        .expect("control client missing state");
    let probe_before = probe::measure(|| state.write_queue_bytes());
    loop {
        let Some((sequence, block)) = state
            .blocks
            .front()
        else {
            break;
        };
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

unsafe fn control_append_data(
    extended: bool,
    control_pane: &mut ControlPane,
    age: u64,
    message: Option<OutputMessage>,
    pane: *mut Pane,
    size: usize,
) -> OutputMessage {
    let mut new_size: usize = 0;
    let mut message = message.unwrap_or_else(|| OutputMessage::new((*pane).id, age, extended));
    let new_data = window_pane_get_new_data(pane, &raw mut control_pane.offset, &raw mut new_size);
    if new_size < size {
        crate::fatalx!("not enough data: {new_size} < {size}");
    }
    message.extend(::core::slice::from_raw_parts(new_data, size));
    window_pane_update_used_data(pane, &raw mut control_pane.offset, size);
    message
}

unsafe fn control_write_data(client: *mut Client, message: OutputMessage) {
    let client_name = BString::from((*client).name());
    let client_pid = (*client)
        .pid
        .as_raw();
    let state = (*client)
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

unsafe fn control_write_pending(client: *mut Client, pane_id: PaneId, limit: usize) -> i32 {
    let now = get_timer();
    let (core, client_key) = (*client).registry_identity();
    let core = core.state();
    let belongs_to_client = core.with_registry(|registry| {
        registry
            .client_pane_key(client_key, pane_id)
            .is_some()
    });
    let pane = if belongs_to_client {
        window_pane_find_by_id(core, pane_id)
    } else {
        ptr::null_mut()
    };
    let mut message: Option<OutputMessage> = None;
    let mut used: usize = 0;
    if pane.is_null() || window_pane_fd(pane).is_none() {
        (*client)
            .control_state_mut()
            .expect("control client missing state")
            .discard_pane_output(pane_id);
        control_flush_all_blocks(client);
        return 0;
    }
    while used != limit
        && (*client)
            .control_state()
            .and_then(|state| state.pane(pane_id))
            .is_some_and(|control_pane| {
                !control_pane
                    .blocks
                    .is_empty()
            })
    {
        if control_check_age(client, pane) != 0 {
            message = None;
            break;
        } else {
            let sequence = (*client)
                .control_state()
                .and_then(|state| state.pane(pane_id))
                .and_then(|control_pane| {
                    control_pane
                        .blocks
                        .front()
                        .copied()
                })
                .expect("the pane block queue is not empty");
            let (block_size, created_at) = {
                let state = (*client)
                    .control_state()
                    .expect("control client missing state");
                let block = state.block(sequence);
                let ControlBlockKind::Output {
                    remaining,
                } = &block.kind
                else {
                    unreachable!("a pane block always refers to output")
                };
                (*remaining, block.created_at)
            };
            let age = if created_at < now { now - created_at } else { 0 };
            crate::log_debug!(
                "control_write_pending: {}: output block {block_size} (age {age}) for {pane_id} (used {used}/{limit})",
                LogBytes((*client).name()),
            );
            let room = limit - used;
            let size = block_size.min(room);
            used += size;
            let extended = (*client)
                .flags
                .intersects(ClientFlags::CONTROL_PAUSE_AFTER);
            let state = (*client)
                .control_state_mut()
                .expect("control client missing state");
            let control_pane = state
                .pane_mut(pane_id)
                .expect("pending control pane is registered");
            message = Some(control_append_data(extended, control_pane, age, message, pane, size));
            let remaining = {
                let state = (*client)
                    .control_state_mut()
                    .expect("control client missing state");
                let block = state.block_mut(sequence);
                let ControlBlockKind::Output {
                    remaining,
                } = &mut block.kind
                else {
                    unreachable!("a pane block always refers to output")
                };
                *remaining -= size;
                *remaining
            };
            if remaining == 0 {
                let sequence = (*client)
                    .control_state_mut()
                    .and_then(|state| state.pane_mut(pane_id))
                    .expect("pending control pane is registered")
                    .blocks
                    .pop_front()
                    .expect("the completed block is first for its pane");
                let reply_is_first = {
                    let state = (*client)
                        .control_state_mut()
                        .expect("control client missing state");
                    state.remove_block(sequence);
                    state
                        .blocks
                        .front()
                        .is_some_and(|(_, block)| matches!(&block.kind, ControlBlockKind::Reply(_)))
                };
                if reply_is_first {
                    if !pane.is_null() {
                        if let Some(message) = message.take() {
                            control_write_data(client, message);
                        }
                    }
                    control_flush_all_blocks(client);
                }
            }
        }
    }
    if let Some(message) = message {
        control_write_data(client, message);
    }
    (*client)
        .control_state()
        .and_then(|state| state.pane(pane_id))
        .is_some_and(|control_pane| {
            !control_pane
                .blocks
                .is_empty()
        }) as i32
}

/// Encode pending pane output up to CONTROL_BUFFER_HIGH bytes in flight
/// (upstream control_write_callback, minus the EV_WRITE enable/disable).
unsafe fn control_encode(client: *mut Client) {
    if (*client)
        .control_state()
        .is_none()
    {
        return;
    }
    control_flush_all_blocks(client);
    loop {
        let state = (*client)
            .control_state()
            .expect("control client missing state");
        let queued = state.write_queue_bytes();
        if queued >= CONTROL_BUFFER_HIGH {
            break;
        }
        let pending_count = state
            .pending_panes
            .len();
        if pending_count == 0 {
            break;
        }
        let space = CONTROL_BUFFER_HIGH - queued;
        crate::log_debug!(
            "control_write_callback: {}: {space} bytes available, {pending_count} panes",
            LogBytes((*client).name()),
        );
        let mut limit = space / pending_count / 3;
        if limit < CONTROL_WRITE_MINIMUM {
            limit = CONTROL_WRITE_MINIMUM;
        }
        let mut index = 0;
        loop {
            let Some(state) = (*client).control_state_mut() else {
                break;
            };
            if state.write_queue_bytes() >= CONTROL_BUFFER_HIGH {
                break;
            }
            let Some(pane_id) = state
                .pending_panes
                .get(index)
                .copied()
            else {
                break;
            };
            if control_write_pending(client, pane_id, limit) == 0 {
                if let Some(state) = (*client).control_state_mut() {
                    state.remove_pending_pane(index);
                }
            } else {
                index += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::{CONTROL_BUFFER_LOW, OutputMessage, control_encode_at_low_watermark};
    use crate::control::reply::ControlLine;
    use crate::control::state::ControlBlockKind;
    use crate::control::tests::{OwnedControlState, control_client, release_control_client};
    use crate::control::transport::{ControlOutput, control_create_write_target};
    use crate::mux::PaneId;
    use crate::runtime::io::ModelLink;

    fn encode_with_queued(queued: usize) -> (bool, usize) {
        let (stream, _peer) = UnixStream::pair().expect("failed to create control output");
        let output = control_create_write_target(stream.into(), ModelLink::Role);
        let endpoint = output.endpoint();
        assert!(!endpoint.is_null(), "a socket must use the pollable endpoint");
        let state = OwnedControlState::new();
        unsafe {
            (*state.0).output = output;
            (*endpoint.get()).write(&vec![b'o'; queued]);
            let line = ControlLine::new(|writer| writer.bytes(b"%pause %7"));
            (&mut *state.0).append_block(ControlBlockKind::Reply(line));
            let client = control_client(state.0);
            control_encode_at_low_watermark(client);
            release_control_client(client);
            let result = (
                !(*state.0)
                    .blocks
                    .is_empty(),
                (&*state.0).write_queue_bytes(),
            );
            (*state.0).output = ControlOutput::Unavailable;
            drop(Box::from_raw(endpoint.get()));
            result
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
