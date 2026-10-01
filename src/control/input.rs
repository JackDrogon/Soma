use std::rc::Rc;

use crate::app::driver::IoContext;
use crate::app::log::LogBytes;
use crate::command::cmd::{CmdFlow, CmdResult};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{QueueItemBatch, QueueItemId, QueueState, QueueStateFlags};
use crate::mux::model::ClientKey;
use crate::platform::bytes::c_string_bytes;

use super::reply::{ControlGuard, ControlReplies};

fn control_error(item: QueueItemId, error: &std::ffi::CStr, io: &mut IoContext<'_>) -> CmdResult {
    let core = io.core();
    let client_key = core
        .command_queues()
        .item(item)
        .client_key();
    let client_key = core
        .with_registry(|registry| {
            client_key.filter(|key| {
                registry
                    .client(*key)
                    .is_some()
            })
        })
        .expect("control queue client is not registered");
    io.core()
        .command_queues()
        .item(item)
        .guard(ControlGuard::Begin, 1);
    ControlReplies::new(io.core(), client_key).write_fmt(|line| {
        line.bytes(b"parse error: ");
        line.bytes(error.to_bytes());
    });
    io.core()
        .command_queues()
        .item(item)
        .guard(ControlGuard::Error, 1);
    Ok(CmdFlow::Normal)
}

/// Parse complete lines from the read endpoint (upstream control_read_callback
/// with evbuffer_readln EOL_LF); a trailing partial line stays buffered.
pub(super) fn control_read_lines(io: &mut IoContext<'_>, client_key: ClientKey) {
    let Some(read) = io
        .core()
        .with_registry(|registry| {
            let client = registry.client(client_key)?;
            client
                .control_state()?
                .read_endpoint
                .clone()
        })
    else {
        return;
    };
    loop {
        // Command parsing and probe census may borrow this endpoint again.
        let raw: Vec<u8> = {
            let ingress = &mut read
                .borrow_mut()
                .ingress;
            let Some(newline) = ingress
                .iter()
                .position(|byte| *byte == b'\n')
            else {
                break;
            };
            ingress
                .drain(..=newline)
                .collect()
        };
        let mut text = &raw[..raw.len() - 1];
        if text.ends_with(b"\r") {
            text = &text[..text.len() - 1];
        }
        let text = c_string_bytes(text);
        let Some(client_name) = io
            .core()
            .with_registry_mut(|registry| {
                let client = registry.client_mut(client_key)?;
                if text.is_empty() {
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::EXIT);
                }
                Some(Vec::from(client.name()))
            })
        else {
            break;
        };
        crate::log_debug!("control_read_callback: {}: {}", LogBytes(&client_name), LogBytes(text));
        if text.is_empty() {
            break;
        }
        if let Some(response) = crate::runtime::probe::answer_request(io, text, || {
            let ingress = &mut read
                .borrow_mut()
                .ingress;
            if ingress.is_empty() {
                ingress.shrink_to_fit();
            }
        }) {
            let response = response.as_bytes();
            assert!(!response.contains(&0), "internal resource probe response contains NUL");
            ControlReplies::new(io.core(), client_key).write_fmt(|line| line.bytes(response));
            continue;
        }
        let queue_state = Rc::new(QueueState::new(io.core(), None, None, QueueStateFlags::CONTROL));
        if let Err(error) = cmd_parse_and_append(io.core(), text, None, Some(client_key), Some(queue_state)) {
            let error = error
                .message()
                .to_owned();
            let item =
                QueueItemBatch::callback(b"control_error", move |item, io| control_error(item, &error, io));
            if io
                .core()
                .with_registry(|registry| {
                    registry
                        .client(client_key)
                        .is_some()
                })
            {
                io.core()
                    .command_queues()
                    .append(Some(client_key), item);
            }
        }
    }
}
