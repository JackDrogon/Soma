use std::ptr;
use std::rc::Rc;

use crate::app::driver::IoContext;
use crate::app::log::LogBytes;
use crate::command::cmd::{CmdFlow, CmdResult};
use crate::command::cmd_parse::cmd_parse_and_append;
use crate::command::cmd_queue::{QueueItemId, QueueState, QueueStateFlags, cmdq_get_callback};
use crate::mux::model::ClientKey;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};

use super::reply::ControlGuard;

unsafe fn control_error(item: QueueItemId, error: &std::ffi::CStr, io: &mut IoContext<'_>) -> CmdResult {
    let client = io
        .core()
        .queue_item(item)
        .client();
    io.core()
        .queue_item(item)
        .guard(ControlGuard::Begin, 1);
    let client_key = (*client)
        .model_key
        .expect("control queue client is not registered");
    io.core()
        .control(client_key)
        .write_fmt(|line| {
            line.bytes(b"parse error: ");
            line.bytes(error.to_bytes());
        });
    io.core()
        .queue_item(item)
        .guard(ControlGuard::Error, 1);
    Ok(CmdFlow::Normal)
}

/// Parse complete lines from the read endpoint (upstream control_read_callback
/// with evbuffer_readln EOL_LF); a trailing partial line stays buffered.
pub(super) unsafe fn control_read_lines(io: &mut IoContext<'_>, client_key: ClientKey) {
    // Only the cfg-gated resource probe reads the context; keep it borrowed so
    // ordinary builds do not report the parameter as unused.
    let _ = &io;
    let Some(read) = io
        .core()
        .with_registry(|registry| {
            let client = registry.client(client_key)?;
            Some(
                client
                    .control_state()?
                    .read_endpoint
                    .get(),
            )
        })
    else {
        return;
    };
    loop {
        let Some(newline) = (*read)
            .ingress
            .iter()
            .position(|byte| *byte == b'\n')
        else {
            break;
        };
        let raw: Vec<u8> = (*read)
            .ingress
            .drain(..=newline)
            .collect();
        let mut text = &raw[..newline];
        if text.ends_with(b"\r") {
            text = &text[..text.len() - 1];
        }
        let text = c_string_bytes(text);
        let Some(client) = io
            .core()
            .with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .map(ptr::from_mut)
            })
        else {
            break;
        };
        crate::log_debug!("control_read_callback: {}: {}", LogBytes((*client).name()), LogBytes(text),);
        if text.is_empty() {
            (*client)
                .flags
                .insert(crate::app::server_client::ClientFlags::EXIT);
            break;
        }
        if let Some(response) = crate::runtime::probe::answer_request(io, text, &mut (*read).ingress) {
            let response = response.as_bytes();
            assert!(!response.contains(&0), "internal resource probe response contains NUL");
            io.core()
                .control(client_key)
                .write_fmt(|line| line.bytes(response));
            continue;
        }
        let command = build_c_string_or_fatal(|command| command.bytes(text));
        let queue_state = Rc::new(QueueState::new(None, None, QueueStateFlags::CONTROL));
        if let Err(error) = cmd_parse_and_append(command.as_ptr(), ptr::null_mut(), client, Some(queue_state)) {
            let error = error
                .message()
                .to_owned();
            let item =
                cmdq_get_callback(c"control_error".as_ptr(), move |item, io| control_error(item, &error, io));
            if let Some(client) = io
                .core()
                .with_registry_mut(|registry| {
                    registry
                        .client_mut(client_key)
                        .map(ptr::from_mut)
                })
            {
                io.core()
                    .append(client, item);
            }
        }
    }
}
