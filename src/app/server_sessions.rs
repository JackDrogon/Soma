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
                .next_session_key(&session.name);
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
