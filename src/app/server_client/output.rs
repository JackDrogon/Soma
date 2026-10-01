use super::*;
use crate::app::file::{ClientFiles, FileOutput};
use crate::platform::bytes::try_build_bytes;

pub(crate) fn server_client_print(core: &CoreState, client: Option<ClientKey>, parse: bool, bytes: &[u8]) {
    let mut terminated = Vec::new();
    let escaped = if !parse {
        Some(strvis_bytes(bytes, VIS_OCTAL | VIS_CSTYLE | VIS_NOSLASH))
    } else {
        // Everything below reads `msg` as a C string, so the message needs its
        // own terminated copy. Reserve before writing: a refused allocation has
        // to end the process the way tmux's `fatal` does, not abort on an
        // infallible append.
        terminated
            .try_reserve_exact(bytes.len() + 1)
            .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
        terminated.extend_from_slice(bytes);
        if terminated
            .last()
            .copied()
            != Some(0)
        {
            terminated.push(0);
        }
        None
    };
    let msg_bytes = match escaped.as_ref() {
        Some(escaped) => escaped.as_slice(),
        None => c_string_bytes(&terminated),
    };
    crate::log_debug!("server_client_print: {}", LogBytes(msg_bytes));
    let Some(client) = client else { return };
    let Some((flags, session)) = core.with_registry(|registry| {
        let client = registry.client(client)?;
        Some((client.flags, client.session_key()))
    }) else {
        return;
    };
    if session.is_none() || flags.contains(ClientFlags::CONTROL) {
        let sanitized = (!flags.contains(ClientFlags::UTF8)).then(|| {
            core.utf8()
                .sanitize(msg_bytes)
        });
        let message = sanitized
            .as_deref()
            .unwrap_or(msg_bytes);
        if flags.contains(ClientFlags::CONTROL) {
            core.control_clients()
                .context(client)
                .write_fmt(|line| line.bytes(message));
        } else if !flags.intersects(ClientFlags::ATTACHED | ClientFlags::DEAD) {
            let line = match try_build_bytes(|line| {
                line.bytes(message);
                line.bytes(b"\n");
            }) {
                Ok(line) => line,
                Err(_) => crate::fatal!(nix::errno::Errno::last(), "xvasprintf"),
            };
            ClientFiles::new(core).print_file_bytes(client, FileOutput::Stdout, c_string_bytes(&line));
        }
        return;
    }
    let (pane, view_mode_active) = core.with_registry(|registry| {
        let window = registry
            .client_current_window(client)
            .expect("output client has no current window");
        let pane_key = window
            .active_key()
            .expect("output window has no active pane");
        let pane = registry
            .pane(pane_key)
            .expect("output pane disappeared");
        let view_mode_active = match pane.current_mode_descriptor() {
            Some(descriptor) => ptr::eq(descriptor, &window_view_mode),
            None => false,
        };
        (pane.model_key(), view_mode_active)
    });
    if !view_mode_active {
        window_pane_set_mode(core, pane, None, &window_view_mode, None, None, None);
    }
    if !parse {
        window_copy_add(core, pane, 0, |added| added.bytes(msg_bytes));
        return;
    }
    let mut buffer = Buffer::new();
    let printable = if bytes.is_empty() { bytes } else { terminated.as_slice() };
    buffer
        .append(printable)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
    while let Some(line) = buffer
        .take_line_bytes(crate::runtime::BufferLineEnding::EVBUFFER_EOL_LF)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"))
    {
        window_copy_add(core, pane, 1, |added| added.bytes(&line));
    }
    let remaining = buffer.as_bytes();
    if !remaining.is_empty() {
        window_copy_add(core, pane, 1, |added| added.bytes(remaining));
    }
}
