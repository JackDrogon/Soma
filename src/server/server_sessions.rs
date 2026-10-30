use crate::client::ClientRegistry;
use crate::kernel::model_key::{ClientKey, SessionKey};
use crate::mux::ModelRegistry;

/// Server session queries within one registry borrow.
#[derive(Clone, Copy)]
pub struct ServerSessions<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> ServerSessions<'a> {
    /// Borrows the registry without retaining keys or the root.
    pub fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Snapshots sessions in byte-name order for callers that may re-enter.
    pub fn keys(&self) -> Vec<SessionKey> {
        self.registry
            .session_keys()
    }

    /// Snapshots group members, or the session itself when it is not grouped.
    pub fn group_keys(&self, session: SessionKey) -> Vec<SessionKey> {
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
    pub(crate) fn clients(&self, clients: &ClientRegistry, session: SessionKey) -> Vec<ClientKey> {
        let mut keys = clients.client_keys();
        keys.retain(|&key| {
            clients
                .client(key)
                .is_some_and(|client| client.session_key() == Some(session))
        });
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::client_flags::ClientFlags;
    use crate::mux::test_support::register_session;
    use crate::server::test_support as S;

    mod snapshots {
        use super::*;

        /// Given byte-named sessions and attached clients, when snapshotted, then names sort as bytes and clients keep accept order.
        #[test]
        fn session_name_order_and_client_accept_order_are_preserved() {
            // Given
            let fixture = S::ServerFixture::new();
            let mut sessions = Vec::new();
            for (id, name) in [b"\xff".as_slice(), b"alpha", b"beta"]
                .into_iter()
                .enumerate()
            {
                let key = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    id as u32,
                    name,
                    0,
                );
                fixture
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| assert_eq!(registry.index_session(key), None));
                sessions.push(key);
            }
            let first = fixture
                .ui()
                .client_with(b"first", ClientFlags::empty(), Some(sessions[1]));
            let other = fixture
                .ui()
                .client_with(b"other", ClientFlags::empty(), Some(sessions[2]));
            let last = fixture
                .ui()
                .client_with(b"last", ClientFlags::empty(), Some(sessions[1]));
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| assert!(clients.detach_client(other)));

            // When / Then
            fixture
                .borrow()
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let server = ServerSessions::new(models);
                    assert_eq!(server.keys(), [sessions[1], sessions[2], sessions[0]], "byte-name ordering");
                    assert_eq!(server.clients(clients, sessions[1]), [first, last], "client accept ordering");
                    assert!(
                        server
                            .clients(clients, sessions[2])
                            .is_empty(),
                        "detached client retained as active"
                    );
                });
        }
    }
}
