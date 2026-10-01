use super::*;

pub fn server_client_get_cwd(
    core: &CoreState,
    client: Option<ClientKey>,
    session: Option<SessionKey>,
) -> BString {
    if !core.with_config_state(ConfigState::is_finished)
        && let Some(cfg_client) = core.cfg_client()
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
    let cwd = core.with_registry(|registry| {
        let client = client.and_then(|key| registry.client(key));
        if let Some(client) = client
            && client
                .session_key()
                .is_none()
            && let Some(cwd) = &client.cwd
        {
            return Some(cwd.clone());
        }
        if let Some(session) = session.and_then(|key| registry.session(key))
            && let Some(cwd) = &session.cwd
        {
            return Some(cwd.clone());
        }
        let session = registry.client_session(client?.model_key?);
        session?
            .cwd
            .clone()
    });
    if let Some(cwd) = cwd {
        return cwd;
    }
    crate::app::tmux::find_home_for_core(core).unwrap_or_else(|| BString::from(b"/"))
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

    /// Given a peerless non-control client, when named flags toggle, then read-only remains sticky.
    #[test]
    fn set_flags_keeps_read_only_and_toggles_named_flags() {
        // Given
        let core = CoreState::shared();
        let key = core
            .with_registry_mut(|registry| registry.try_insert_client(Box::new(Client::empty())))
            .unwrap_or_else(|_| panic!("test client registry is full"));
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("test client was inserted");
            client.core_handle = Some(core.handle());
            client.model_key = Some(key);
        });

        // When
        ClientView::new(&core, key).set_flags(b"read-only,ignore-size,bogus");
        // Then
        assert_eq!(
            core.with_registry(|registry| registry
                .client(key)
                .unwrap()
                .flags),
            ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE,
            "unknown flags must not affect a non-control client"
        );

        // When
        ClientView::new(&core, key).set_flags(b"!read-only,!ignore-size,no-detach-on-destroy");
        // Then
        assert_eq!(
            core.with_registry(|registry| registry
                .client(key)
                .unwrap()
                .flags),
            ClientFlags::READ_ONLY | ClientFlags::NO_DETACH_ON_DESTROY,
            "read-only cannot be cleared once set"
        );
    }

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

        assert_eq!(client.control_flag(b"pause-after=12ms"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age, 12_000);
        assert_eq!(client.control_flag(b"pause-after"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age, 0);
    }
}
