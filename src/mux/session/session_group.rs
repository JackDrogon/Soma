use bstr::BString;

use crate::mux::model::SessionKey;

pub struct SessionGroup {
    name: BString,
    sessions: Vec<SessionKey>,
}

impl SessionGroup {
    pub(crate) fn name(&self) -> &[u8] {
        &self.name
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    mod membership {
        use super::*;

        /// Given ordered members, when the first leaves, then the remaining member and original name survive.
        #[test]
        fn removal_preserves_the_remaining_member_order_and_name() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let members = [0, 0].map(|attached| super::super::super::tests::insert_session(&core, attached));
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
