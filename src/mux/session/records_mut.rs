use crate::mux::model::{ModelRegistry, SessionGroupKey, SessionKey};

use super::{SessionGroup, SessionRecords};

/// Session group membership commits under one exclusive registry borrow.
pub(crate) struct SessionRecordsMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> SessionRecordsMut<'a> {
    pub(crate) fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(crate) fn ensure_group(&mut self, name: &[u8]) -> SessionGroupKey {
        if let Some(key) = self
            .registry
            .group_key(name)
        {
            return key;
        }
        self.registry
            .insert_group(Box::new(SessionGroup::new(name)))
    }

    pub(crate) fn add_group_member(&mut self, group: SessionGroupKey, session: SessionKey) -> bool {
        if SessionRecords::new(self.registry)
            .group_for(session)
            .is_some()
        {
            return false;
        }
        self.registry
            .group_mut(group)
            .expect("registered group disappeared")
            .add_member(session);
        true
    }

    pub(crate) fn remove_group_member(
        &mut self,
        group: SessionGroupKey,
        session: SessionKey,
    ) -> Option<Box<SessionGroup>> {
        let owner = self
            .registry
            .group_mut(group)
            .expect("registered group disappeared");
        if owner.remove_member(session) {
            self.registry
                .remove_group(group)
        } else {
            None
        }
    }
}
