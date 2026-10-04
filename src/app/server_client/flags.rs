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
                .cwd()
                .map(BString::from)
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
            && let Some(cwd) = client.cwd()
        {
            return Some(BString::from(cwd));
        }
        if let Some(session) = session.and_then(|key| registry.session(key))
            && let Some(cwd) = session.cwd()
        {
            return Some(BString::from(cwd));
        }
        let session = registry.client_session(client?.key()?);
        session?
            .cwd()
            .map(BString::from)
    });
    if let Some(cwd) = cwd {
        return cwd;
    }
    core.home()
        .unwrap_or_else(|| BString::from(b"/"))
}
#[cfg(test)]
mod tests {
    use super::*;

    mod visible_flags {
        use super::*;

        /// Given only internal flags, when rendered for users, then no label or separator is emitted.
        #[test]
        fn internal_flags_produce_an_empty_description() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = test_support::register_test_client_with_flags(&core, b"flags", ClientFlags::EXIT);
            // When
            let flags = core.with_registry(|registry| {
                registry
                    .client(key)
                    .unwrap()
                    .flags_text()
            });
            // Then
            assert_eq!(flags, b"", "internal flags leaked: {flags:?}");
        }
    }

    /// Given a peerless non-control client, when named flags toggle, then read-only remains sticky.
    #[test]
    fn set_flags_keeps_read_only_and_toggles_named_flags() {
        // Given
        let core = crate::app::core::test_support::shared_core();
        let key = test_support::register_test_client(&core, b"flags");

        // When
        ClientView::new(&core, key).set_flags(b"read-only,ignore-size,bogus");
        // Then
        assert_eq!(
            core.with_registry(|registry| registry
                .client(key)
                .unwrap()
                .flags()),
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
                .flags()),
            ClientFlags::READ_ONLY | ClientFlags::NO_DETACH_ON_DESTROY,
            "read-only cannot be cleared once set"
        );
    }

    #[test]
    fn user_visible_client_flags_keep_tmux_order_and_spelling() {
        let core = crate::app::core::test_support::test_core();
        let initial = ClientFlags::ATTACHED
            | ClientFlags::CONTROL
            | ClientFlags::CONTROL_PAUSE_AFTER
            | ClientFlags::READ_ONLY
            | ClientFlags::UTF8;
        let key = test_support::register_test_client_with_flags(&core, b"flags", initial);
        let flags = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .unwrap();
            client.control_flag(b"pause-after=12");
            client.flags_text()
        });
        assert_eq!(flags, b"attached,control-mode,pause-after=12,read-only,UTF-8");
    }

    #[test]
    fn control_pause_after_keeps_sscanf_prefix_and_millisecond_rules() {
        let mut client = Client::empty();

        assert_eq!(client.control_flag(b"pause-after=12ms"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age(), 12_000);
        assert_eq!(client.control_flag(b"pause-after"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age(), 0);
    }
}
