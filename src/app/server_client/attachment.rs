use super::*;

/// Commits the exit state after the root view has resolved the client's session.
pub(crate) fn request_client_detach(client: &mut Client, message_type: MessageType, session_name: BString) {
    client
        .flags
        .insert(ClientFlags::EXIT);
    client.exit_type = ClientExitType::Detach;
    client.exit_msgtype = message_type;
    client.exit_session = session_name;
}

pub fn server_client_how_many(core: &CoreState) -> usize {
    core.with_registry(|registry| {
        registry
            .client_keys()
            .into_iter()
            .filter(|&key| {
                let client = registry
                    .client(key)
                    .expect("active client disappeared");
                registry
                    .client_session(key)
                    .is_some()
                    && !client
                        .flags
                        .contains(ClientFlags::UNATTACHED)
            })
            .count()
    })
}

pub fn server_client_exec(core: &CoreState, key: ClientKey, process: &mut Process, command: &[u8]) {
    let command = c_string_bytes(command);
    if command.is_empty() {
        return;
    }
    let Some((session, peer)) = core.with_registry(|registry| {
        let client = registry.client(key)?;
        Some((client.session_key(), client.peer_id()))
    }) else {
        return;
    };
    let owner = if let Some(session) = session {
        OptionOwner::Session(session)
    } else {
        OptionOwner::GlobalSession
    };
    let mut shell = option_string(core, owner, b"default-shell");
    if !checkshell(&shell) {
        let default_shell = _PATH_BSHELL.map(|byte| byte as u8);
        shell = BString::from(c_string_bytes(&default_shell));
    }
    let mut message = Vec::new();
    message
        .try_reserve_exact(command.len() + shell.len() + 2)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xmalloc"));
    message.extend_from_slice(command);
    message.push(0);
    message.extend_from_slice(&shell);
    message.push(0);
    if let Some(peer) = peer.and_then(|peer| process.peer_mut(peer)) {
        let _ = peer.send(MessageType::MSG_EXEC, &message, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod attachment_history {
        use super::*;

        /// Given an attached client, when switching, reattaching and detaching, then history follows tmux order.
        #[test]
        fn switches_record_the_previous_session_and_detach_clears_history() {
            // Given
            let core = crate::app::core::test_core();
            let first = test_support::session(&core, b"first");
            let second = test_support::session(&core, b"second");
            let mut client = Client::empty();

            // When / Then
            client.commit_attachment(None, Some(first));
            assert_eq!(client.session_key(), Some(first), "initial attachment missing");
            assert_eq!(client.last_session_key(), None, "initial attachment invented history");
            client.commit_attachment(Some(first), Some(second));
            assert_eq!(client.last_session_key(), Some(first), "switch lost the previous session");
            client.commit_attachment(Some(second), Some(second));
            assert_eq!(client.last_session_key(), Some(first), "reattach overwrote history");
            client.commit_attachment(Some(second), None);
            assert_eq!(client.session_key(), None, "detach kept an attachment");
            assert_eq!(client.last_session_key(), None, "detach kept history");
            assert!(
                client
                    .flags
                    .contains(ClientFlags::FOCUSED),
                "attachment did not restore focus"
            );
        }
    }

    mod attached_count {
        use super::*;

        /// Given attached, unattached and stale sessions, when counted, then only a live attachment contributes.
        #[test]
        fn unattached_and_stale_sessions_do_not_count() {
            // Given
            let core = crate::app::core::test_core();
            let session = test_support::session(&core, b"count");
            let attached = crate::control::test_support::queued_client(&core);
            let unattached = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(attached)
                    .unwrap()
                    .session = Some(session);
                let client = registry
                    .client_mut(unattached)
                    .unwrap();
                client.session = Some(session);
                client
                    .flags
                    .insert(ClientFlags::UNATTACHED);
            });

            // When / Then
            assert_eq!(server_client_how_many(&core), 1, "unattached client contributed");
            core.with_registry_mut(|registry| registry.remove_session(session))
                .unwrap();
            assert_eq!(server_client_how_many(&core), 0, "stale session contributed");
        }
    }
}
