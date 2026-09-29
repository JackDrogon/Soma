use super::*;

pub unsafe fn server_client_get_cwd(client_pointer: *mut Client, session_pointer: *mut Session) -> BString {
    let core = if !client_pointer.is_null() {
        (*client_pointer)
            .core_handle
            .expect("client missing core handle")
    } else if !session_pointer.is_null() {
        (*session_pointer).model()
    } else {
        crate::app::core::current_core()
    };
    if !core
        .state()
        .with_config_state(ConfigState::is_finished)
        && let Some(cfg_client) = core
            .state()
            .cfg_client()
    {
        let cwd = core.with_registry(|registry| {
            let client = registry.client(cfg_client)?;
            client
                .cwd
                .clone()
        });
        if let Some(cwd) = cwd {
            return cwd;
        }
    }
    if !client_pointer.is_null() {
        let client = &*client_pointer;
        if client
            .session()
            .is_null()
            && let Some(cwd) = &client.cwd
        {
            return cwd.clone();
        }
    }
    if !session_pointer.is_null()
        && let Some(cwd) = &(*session_pointer).cwd
    {
        return cwd.clone();
    }
    if !client_pointer.is_null() {
        let attached_session = (*client_pointer).session();
        if !attached_session.is_null()
            && let Some(cwd) = &(*attached_session).cwd
        {
            return cwd.clone();
        }
    }
    if let Some(home) = find_home() {
        return home;
    }
    BString::from(b"/")
}
fn server_client_control_flags(client: &mut Client, name: &[u8]) -> ClientFlags {
    if name == b"pause-after" {
        client.pause_age = 0;
        return ClientFlags::CONTROL_PAUSE_AFTER;
    }
    if name == b"no-output" {
        return ClientFlags::CONTROL_NO_OUTPUT;
    }
    if name == b"wait-exit" {
        return ClientFlags::CONTROL_WAIT_EXIT;
    }
    if name == b"new-layouts" {
        return ClientFlags::CONTROL_NEW_LAYOUTS;
    }
    if !name.starts_with(b"pause-after=") {
        return ClientFlags::empty();
    }
    let c_name = build_c_string_or_fatal(|writer| writer.bytes(name));
    // SAFETY: both format inputs are NUL-terminated, and pause_age matches `%u`.
    let has_pause_age = unsafe {
        sscanf(
            c_name.as_ptr(),
            b"pause-after=%u\0"
                .as_ptr()
                .cast(),
            &raw mut client.pause_age,
        ) == 1
    };
    if has_pause_age {
        // Wraps like C: pause-after is an external u_int, stored as milliseconds.
        client.pause_age = client
            .pause_age
            .wrapping_mul(1000);
        return ClientFlags::CONTROL_PAUSE_AFTER;
    }
    ClientFlags::empty()
}
pub unsafe fn server_client_set_flags(client_pointer: *mut Client, flags: &[u8]) {
    for entry in flags.split(|byte| *byte == b',') {
        let (remove, name) = match entry.strip_prefix(b"!") {
            Some(name) => (true, name),
            None => (false, entry),
        };
        let client = &mut *client_pointer;
        let mut flag = if client
            .flags
            .contains(ClientFlags::CONTROL)
        {
            server_client_control_flags(client, name)
        } else {
            ClientFlags::empty()
        };
        match name {
            b"read-only" => flag = ClientFlags::READ_ONLY,
            b"ignore-size" => flag = ClientFlags::IGNORE_SIZE,
            b"no-detach-on-destroy" => flag = ClientFlags::NO_DETACH_ON_DESTROY,
            _ => {}
        }
        if flag.is_empty() {
            continue;
        }
        crate::log_debug!("client {} set flag {}", LogBytes(client.name()), LogBytes(name));
        if remove {
            if client
                .flags
                .contains(ClientFlags::READ_ONLY)
            {
                flag.remove(ClientFlags::READ_ONLY);
            }
            client
                .flags
                .remove(flag);
        } else {
            client
                .flags
                .insert(flag);
        }
        if flag == ClientFlags::CONTROL_NO_OUTPUT {
            (*client_pointer)
                .control_state_mut()
                .expect("control client missing state")
                .reset_offsets();
        }
    }
    let flag_bits = (*client_pointer)
        .flags
        .bits();
    let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_FLAGS, &flag_bits.to_ne_bytes());
}
/// Returns the client flags that are useful to show to users.
pub fn server_client_get_flags(client: &Client) -> BString {
    let mut output = Vec::with_capacity(128);
    let mut push_flag = |label: &[u8]| {
        if !output.is_empty() {
            output.push(b',');
        }
        output.extend_from_slice(label);
    };
    let visible_flags: &[(ClientFlags, &[u8])] = &[
        (ClientFlags::ATTACHED, b"attached"),
        (ClientFlags::FOCUSED, b"focused"),
        (ClientFlags::CONTROL, b"control-mode"),
        (ClientFlags::IGNORE_SIZE, b"ignore-size"),
        (ClientFlags::NO_DETACH_ON_DESTROY, b"no-detach-on-destroy"),
        (ClientFlags::CONTROL_NO_OUTPUT, b"no-output"),
        (ClientFlags::CONTROL_WAIT_EXIT, b"wait-exit"),
        (ClientFlags::CONTROL_NEW_LAYOUTS, b"new-layouts"),
    ];
    for &(flag, label) in visible_flags {
        if client
            .flags
            .contains(flag)
        {
            push_flag(label);
        }
    }
    if client
        .flags
        .contains(ClientFlags::CONTROL_PAUSE_AFTER)
    {
        let mut label = b"pause-after=".to_vec();
        label.extend_from_slice(
            (client.pause_age / 1000)
                .to_string()
                .as_bytes(),
        );
        push_flag(&label);
    }
    for &(flag, label) in &[
        (ClientFlags::READ_ONLY, b"read-only".as_slice()),
        (ClientFlags::SUSPENDED, b"suspended".as_slice()),
        (ClientFlags::UTF8, b"UTF-8".as_slice()),
    ] {
        if client
            .flags
            .contains(flag)
        {
            push_flag(label);
        }
    }
    output.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_visible_client_flags_keep_tmux_order_and_spelling() {
        let mut client = Client::empty();
        client.flags = ClientFlags::ATTACHED
            | ClientFlags::CONTROL
            | ClientFlags::CONTROL_PAUSE_AFTER
            | ClientFlags::READ_ONLY
            | ClientFlags::UTF8;
        client.pause_age = 12_000;

        let flags = server_client_get_flags(&client);
        assert_eq!(flags, b"attached,control-mode,pause-after=12,read-only,UTF-8");
    }

    #[test]
    fn control_pause_after_keeps_sscanf_prefix_and_millisecond_rules() {
        let mut client = Client::empty();

        assert_eq!(
            server_client_control_flags(&mut client, b"pause-after=12ms"),
            ClientFlags::CONTROL_PAUSE_AFTER
        );
        assert_eq!(client.pause_age, 12_000);
        assert_eq!(server_client_control_flags(&mut client, b"pause-after"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age, 0);
    }
}
