use crate::mux::model::{ClientKey, ModelRegistry, SessionKey};

/// Server session queries within one registry borrow.
#[derive(Clone, Copy)]
pub(crate) struct ServerSessions<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> ServerSessions<'a> {
    /// Borrows the registry without retaining keys or the root.
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Snapshots sessions in byte-name order for callers that may re-enter.
    pub(crate) fn keys(&self) -> Vec<SessionKey> {
        let mut keys = Vec::new();
        let mut next = self
            .registry
            .first_session_key();
        while let Some(key) = next {
            let session = self
                .registry
                .session(key)
                .expect("indexed session disappeared");
            next = self
                .registry
                .next_session_key(session.name());
            keys.push(key);
        }
        keys
    }

    /// Snapshots group members, or the session itself when it is not grouped.
    pub(crate) fn group_keys(&self, session: SessionKey) -> Vec<SessionKey> {
        match self
            .registry
            .session_records()
            .group_for(session)
        {
            Some(group) => self
                .registry
                .group(group)
                .expect("session group disappeared")
                .session_keys()
                .collect(),
            None => vec![session],
        }
    }

    /// Selects active clients attached to this session in accept order.
    pub(crate) fn clients(&self, session: SessionKey) -> Vec<ClientKey> {
        let mut clients = self
            .registry
            .client_keys();
        clients.retain(|&key| {
            self.registry
                .client(key)
                .is_some_and(|client| client.session_key() == Some(session))
        });
        clients
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::server_client::test_support::register_test_client_with_session;
    use crate::mux::session::fixtures::register_session;

    mod snapshots {
        use super::*;

        /// Given byte-named sessions and attached clients, when snapshotted, then names sort as bytes and clients keep accept order.
        #[test]
        fn session_name_order_and_client_accept_order_are_preserved() {
            // Given
            let core = test_core();
            let mut sessions = Vec::new();
            for (id, name) in [b"\xff".as_slice(), b"alpha", b"beta"]
                .into_iter()
                .enumerate()
            {
                let key = register_session(&core, id as u32, name, 0);
                core.with_registry_mut(|registry| assert_eq!(registry.index_session(key), None));
                sessions.push(key);
            }
            let first = register_test_client_with_session(&core, b"first", sessions[1]);
            let other = register_test_client_with_session(&core, b"other", sessions[2]);
            let last = register_test_client_with_session(&core, b"last", sessions[1]);
            core.with_registry_mut(|registry| assert!(registry.detach_client(other)));

            // When / Then
            core.with_registry(|registry| {
                let server = ServerSessions::new(registry);
                assert_eq!(server.keys(), [sessions[1], sessions[2], sessions[0]], "byte-name ordering");
                assert_eq!(server.clients(sessions[1]), [first, last], "client accept ordering");
                assert!(
                    server
                        .clients(sessions[2])
                        .is_empty(),
                    "detached client retained as active"
                );
            });
        }
    }
}
