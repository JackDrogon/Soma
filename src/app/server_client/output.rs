use super::*;

pub(crate) unsafe fn server_client_print(client_pointer: *mut Client, parse: bool, bytes: &[u8]) {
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
    if !client_pointer.is_null() {
        if (*client_pointer)
            .session()
            .is_null()
            || (*client_pointer)
                .flags
                .contains(ClientFlags::CONTROL)
        {
            if !(*client_pointer)
                .flags
                .contains(ClientFlags::UTF8)
            {
                let sanitized = utf8_sanitize(msg_bytes);
                if (*client_pointer)
                    .flags
                    .contains(ClientFlags::CONTROL)
                {
                    let (core, client_key) = server_client_core(&*client_pointer);
                    core.state()
                        .control(client_key)
                        .write_fmt(|line| line.bytes(&sanitized));
                } else {
                    file_print_fmt(client_pointer, |message| {
                        message.bytes(&sanitized);
                        message.bytes(b"\n");
                    });
                }
            } else if (*client_pointer)
                .flags
                .contains(ClientFlags::CONTROL)
            {
                let (core, client_key) = server_client_core(&*client_pointer);
                core.state()
                    .control(client_key)
                    .write_fmt(|line| line.bytes(msg_bytes));
            } else {
                file_print_fmt(client_pointer, |message| {
                    message.bytes(msg_bytes);
                    message.bytes(b"\n");
                });
            }
        } else {
            let client = &*client_pointer;
            let session = &*client.session();
            let current_winlink = &*session.current();
            let window = &*current_winlink.window();
            let pane_pointer = window.active();
            let view_mode_active = match (*pane_pointer).current_mode_descriptor() {
                Some(descriptor) => ptr::eq(descriptor, &window_view_mode),
                None => false,
            };
            if !view_mode_active {
                window_pane_set_mode(
                    pane_pointer,
                    ptr::null_mut(),
                    &raw const window_view_mode,
                    None,
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
            }
            if parse {
                let mut buffer = Buffer::new();
                let printable = if bytes.is_empty() { bytes } else { terminated.as_slice() };
                buffer
                    .append(printable)
                    .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
                loop {
                    let Some(line) = buffer
                        .take_line_bytes(crate::runtime::BufferLineEnding::EVBUFFER_EOL_LF)
                        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"))
                    else {
                        break;
                    };
                    window_copy_add(pane_pointer, 1, |added| added.bytes(&line));
                }
                let remaining = buffer.as_bytes();
                if !remaining.is_empty() {
                    window_copy_add(pane_pointer, 1, |added| added.bytes(remaining));
                }
            } else {
                window_copy_add(pane_pointer, 0, |added| added.bytes(msg_bytes));
            }
        }
    }
}
