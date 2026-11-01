use bstr::BString;
use soma_kernel::model_key::SessionKey;

/// Named, insertion-ordered session membership, mirroring `struct session_group`.
/// Owns the name and member keys, not sessions; registry commits enforce one group per session.
pub struct SessionGroup {
    name: BString,
    sessions: Vec<SessionKey>,
}

impl SessionGroup {
    /// Borrowed group-name bytes, unchanged by membership edits.
    pub fn name(&self) -> &[u8] {
        &self.name
    }

    /// Takes an owned copy of an already bounded name, with no members or registry identity.
    /// Ports the state initialization in `session_group_new()`; indexing belongs to the registry.
    pub(super) fn new(name: &[u8]) -> Self {
        Self {
            name: BString::from(name),
            sessions: Vec::new(),
        }
    }

    /// Non-owning member keys in join order, borrowing membership for iteration.
    pub fn session_keys(&self) -> impl DoubleEndedIterator<Item = SessionKey> + '_ {
        self.sessions
            .iter()
            .copied()
    }

    /// Current member count; zero means registry orchestration may retire the group.
    pub fn len(&self) -> usize {
        self.sessions
            .len()
    }

    /// Whether the group has no members left.
    pub fn is_empty(&self) -> bool {
        self.sessions
            .is_empty()
    }

    /// Appends a member after the registry has checked that it belongs to no group.
    pub(super) fn add_member(&mut self, session: SessionKey) {
        self.sessions
            .push(session);
    }

    /// Removes the member without disturbing the others' order, reporting whether the group is empty.
    /// Ports the membership mutation in `session_group_remove()`; retirement and notifications are separate.
    pub(super) fn remove_member(&mut self, session: SessionKey) -> bool {
        self.sessions
            .retain(|&member| member != session);
        self.sessions
            .is_empty()
    }
}

#[cfg(test)]
mod tests {
    mod membership {
        use super::super::SessionGroup;
        use crate::test_fixtures::{MuxFixture, insert_session};

        /// Given ordered members, when the first leaves, then the remaining member and original name survive.
        #[test]
        fn removal_preserves_the_remaining_member_order_and_name() {
            // Given
            let fixture = MuxFixture::bare();
            let members = [0, 0].map(|attached| insert_session(fixture.mux(), attached));
            let mut group = SessionGroup::new(b"group-\xff");
            for member in members {
                group.add_member(member);
            }

            // When
            let empty = group.remove_member(members[0]);

            // Then
            assert!(!empty, "one member remains");
            assert_eq!(
                group
                    .name
                    .as_slice(),
                b"group-\xff"
            );
            assert_eq!(
                group
                    .session_keys()
                    .collect::<Vec<_>>(),
                [members[1]]
            );
            assert!(group.remove_member(members[1]), "last removal empties the group");
        }
    }
}
