use bstr::BString;

use crate::mux::model::SessionKey;

pub struct SessionGroup {
    pub name: BString,
    pub sessions: Vec<SessionKey>,
}

impl SessionGroup {
    pub(super) fn new(name: &[u8]) -> Self {
        Self {
            name: BString::from(name),
            sessions: Vec::new(),
        }
    }

    pub(crate) fn session_keys(&self) -> impl DoubleEndedIterator<Item = SessionKey> + '_ {
        self.sessions
            .iter()
            .copied()
    }

    pub(crate) fn len(&self) -> usize {
        self.sessions
            .len()
    }

    pub(super) fn add_member(&mut self, session: SessionKey) {
        self.sessions
            .push(session);
    }

    pub(super) fn remove_member(&mut self, session: SessionKey) -> bool {
        self.sessions
            .retain(|&member| member != session);
        self.sessions
            .is_empty()
    }
}
