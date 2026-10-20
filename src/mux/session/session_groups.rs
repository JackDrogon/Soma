use std::mem;

use crate::kernel::model_key::{SessionGroupKey, SessionKey, WinLinkKey};
use crate::mux::{ModelRegistry, MuxBorrow};
use crate::platform::bytes::c_string_bytes;

use super::{SessionGroup, SessionRecords};

/// Borrowed group membership and synchronization data steps over the mux segments.
/// Publishes nothing: the membership and synchronization use cases, with their notifications,
/// are in `server::session_groups`, which calls these steps between its notification points.
#[derive(Clone, Copy)]
pub struct SessionGroups<'a> {
    input: MuxBorrow<'a>,
}

/// Session group membership commits under one exclusive registry borrow.
/// Does not publish events or synchronize windows; callers perform those effects
/// after releasing the borrow. A session may belong to at most one group.
struct SessionRecordsMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> SessionRecordsMut<'a> {
    /// Borrows exclusive model storage without taking ownership of the role root.
    fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Reuses the byte-indexed group or registers a new empty group with an owned name.
    /// Port of `session_group_new()`; the caller supplies the already bounded name bytes.
    fn ensure_group(&mut self, name: &[u8]) -> SessionGroupKey {
        if let Some(key) = self
            .registry
            .group_key(name)
        {
            return key;
        }
        self.registry
            .insert_group(Box::new(SessionGroup::new(name)))
    }

    /// Appends a session only if it is not in any indexed group, preserving member order.
    /// Commits the membership part of `session_group_add()` without notifications.
    /// The target group must be registered; false means membership was left unchanged.
    fn add_group_member(&mut self, group: SessionGroupKey, session: SessionKey) -> bool {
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

    /// Removes membership and retires the group and its name index if it becomes empty.
    /// Commits the mutation part of `session_group_remove()`; the group must exist.
    /// Returns the retired owner for dropping outside the borrow, or `None` while
    /// members remain. Any removal notification must be prepared before this call.
    fn remove_group_member(&mut self, group: SessionGroupKey, session: SessionKey) -> Option<Box<SessionGroup>> {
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

impl<'a> SessionGroups<'a> {
    /// Borrows the mux segments without retaining sessions or group owners.
    pub fn new(input: MuxBorrow<'a>) -> Self {
        Self {
            input,
        }
    }

    /// Finds or registers a group by its name up to the first NUL, without publishing an event.
    /// Port of `session_group_new()`; an existing group's membership is unchanged.
    pub fn ensure(&self, name: &[u8]) -> SessionGroupKey {
        let name = c_string_bytes(name);
        let input = self.input;
        let mut registry = input
            .mux()
            .registry()
            .borrow_mut();
        SessionRecordsMut::new(&mut registry).ensure_group(name)
    }

    /// Appends the session to a registered group only if it is not already grouped; publishes nothing.
    /// The membership commit of `session_group_add()`; false means membership was left unchanged.
    pub fn add_member(&self, group: SessionGroupKey, session: SessionKey) -> bool {
        let input = self.input;
        let mut registry = input
            .mux()
            .registry()
            .borrow_mut();
        SessionRecordsMut::new(&mut registry).add_group_member(group, session)
    }

    /// Removes the session from its registered group, retiring the group if it becomes empty.
    /// The membership commit of `session_group_remove()`; the retired owner is dropped only after
    /// the registry borrow ends. Any removal notification must be fired before this call.
    pub fn remove_member(&self, group: SessionGroupKey, session: SessionKey) {
        let input = self.input;
        let owner = {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
            SessionRecordsMut::new(&mut registry).remove_group_member(group, session)
        };
        drop(owner);
    }

    /// Adds the source link's flags, sampled now, to a synchronized link's alerts.
    /// The alert copy of `session_group_synchronize1()`; both links must be registered.
    pub fn copy_link_alerts(&self, source: WinLinkKey, link: WinLinkKey) {
        self.input
            .with_registry_mut(|registry| {
                let source_link = registry
                    .winlink(source)
                    .expect("source link disappeared");
                let flags = source_link.flags();
                let new_link = registry
                    .winlink_mut(link)
                    .expect("synchronized link disappeared");
                new_link.add_alerts(flags);
            });
    }

    /// Repairs selection and history by index after replacement links exist and before old links are freed.
    /// The current/last-window step of `session_group_synchronize1()` within the caller's
    /// exclusive registry borrow, without notifications. Missing current indexes fall back to the
    /// first new link; missing history indexes are omitted, while survivors retain order and `VISITED`.
    pub fn remap_current_and_history(registry: &mut ModelRegistry, target: SessionKey, key: SessionKey) {
        let session = registry
            .session(key)
            .expect("group member disappeared");
        let current = session
            .current_key()
            .or_else(|| {
                let source = registry
                    .session(target)
                    .expect("source session disappeared");
                source.current_key()
            });
        let index = current.map(|link| {
            let current_link = registry
                .winlink(link)
                .expect("current link disappeared");
            current_link.index()
        });
        let session = registry
            .session_mut(key)
            .expect("group member disappeared");
        session.set_current_key(index.and_then(|index| session.winlink_at_index(index)));
        if session
            .current_key()
            .is_none()
        {
            let first = session
                .winlink_keys()
                .next();
            session.set_current_key(first);
        }

        let old_history = mem::take(session.last_windows_mut());
        for old_key in old_history {
            let old_link = registry
                .winlink(old_key)
                .expect("history link disappeared");
            let index = old_link.index();
            let session = registry
                .session(key)
                .expect("group member disappeared");
            let Some(replacement) = session.winlink_at_index(index) else {
                continue;
            };
            let session = registry
                .session_mut(key)
                .expect("group member disappeared");
            session
                .last_windows_mut()
                .push(replacement);
            let replacement_link = registry
                .winlink_mut(replacement)
                .expect("replacement link disappeared");
            replacement_link.mark_visited();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::session::SessionGroup;

    mod membership {
        use super::*;

        /// Given a group with one member, when duplicate membership is requested and the member leaves,
        /// then the duplicate is ignored and the empty group is unindexed before its owner is dropped.
        #[test]
        fn duplicate_join_is_ignored_and_last_leave_removes_the_group() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = fixture.core();
            let session = fixture.key();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let group = SessionRecordsMut::new(registry).ensure_group(b"\xff-group");
                    assert!(
                        SessionRecordsMut::new(registry).add_group_member(group, session),
                        "initial join rejected for {session:?}"
                    );

                    // When
                    let duplicate = SessionRecordsMut::new(registry).add_group_member(group, session);
                    let removed = SessionRecordsMut::new(registry)
                        .remove_group_member(group, session)
                        .unwrap();

                    // Then
                    assert!(!duplicate, "duplicate join accepted for {session:?}");
                    assert_eq!(removed.len(), 0, "removed group retained {} members", removed.len());
                    assert_eq!(registry.group_key(b"\xff-group"), None, "empty group remained indexed");
                    assert_eq!(
                        registry
                            .session_records()
                            .group_for(session),
                        None,
                        "removed member still has a group"
                    );
                });
        }
    }

    #[test]
    fn group_queries_keep_insertion_order_and_sum_attached_clients() {
        let core = crate::app::core::test_support::test_core();
        let members = [2, 3].map(|attached| super::super::tests::insert_session(&core, attached));
        core.mux_borrow()
            .with_registry_mut(|registry| {
                let mut owner = SessionGroup::new(b"group");
                for &member in &members {
                    owner.add_member(member);
                }
                let group = registry.insert_group(Box::new(owner));
                let owner = registry
                    .group(group)
                    .unwrap();
                assert_eq!(owner.len(), 2);
                assert_eq!(
                    owner
                        .session_keys()
                        .collect::<Vec<_>>(),
                    members
                );
                assert_eq!(
                    registry
                        .session_records()
                        .group_for(members[0]),
                    Some(group)
                );
                assert_eq!(
                    registry
                        .session_records()
                        .group_attached_count(group),
                    5
                );
                let window = registry.insert_window(Box::new(crate::mux::window::test_support::window_empty()));
                registry
                    .retain_window_link(window)
                    .unwrap();
                registry
                    .retain_window_link(window)
                    .unwrap();
                assert!(
                    !registry
                        .session_records()
                        .window_is_linked(members[0], window)
                );
                registry
                    .pin_window(window)
                    .unwrap();
                assert!(
                    registry
                        .session_records()
                        .window_is_linked(members[0], window)
                );
                registry
                    .unpin_window(window)
                    .unwrap();
                assert!(
                    !registry
                        .session_records()
                        .window_is_linked(members[0], window)
                );
                registry
                    .group_mut(group)
                    .unwrap()
                    .remove_member(members[0]);
                assert_eq!(
                    registry
                        .session_records()
                        .group_for(members[0]),
                    None
                );
                assert_eq!(
                    registry
                        .session_records()
                        .group_attached_count(group),
                    3
                );
                assert!(!SessionRecordsMut::new(registry).add_group_member(group, members[1]));
                assert!(SessionRecordsMut::new(registry).add_group_member(group, members[0]));
                let owner = registry
                    .group(group)
                    .unwrap();
                assert_eq!(
                    owner
                        .session_keys()
                        .collect::<Vec<_>>(),
                    [members[1], members[0]]
                );
                assert!(
                    SessionRecordsMut::new(registry)
                        .remove_group_member(group, members[1])
                        .is_none()
                );
                let removed = SessionRecordsMut::new(registry)
                    .remove_group_member(group, members[0])
                    .unwrap();
                assert_eq!(removed.len(), 0);
                assert!(
                    registry
                        .group_key(b"group")
                        .is_none()
                );
                let group = SessionRecordsMut::new(registry).ensure_group(b"again");
                assert_eq!(SessionRecordsMut::new(registry).ensure_group(b"again"), group);
            });
    }

    /// Given replacement links and sparse old history, when remapped, then selection fallback,
    /// history order, visited bits and already copied alerts survive without releasing old links.
    #[test]
    fn remapping_preserves_current_precedence_history_order_and_alerts() {
        use crate::app::core::test_support::test_core;
        use crate::mux::session::tests::insert_session;
        use crate::mux::window::WinLinkFlags;

        for (member_index, source_index, expected_index) in
            [(Some(8), Some(2), 8), (Some(5), Some(8), 2), (None, Some(8), 8), (None, None, 2)]
        {
            // Given
            let core = test_core();
            let [source, member] = [0, 0].map(|attached| insert_session(&core, attached));
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    for index in [2, 8] {
                        registry
                            .winlinks_mut()
                            .add_winlink(source, index)
                            .unwrap();
                    }
                    let session = registry
                        .session_mut(source)
                        .unwrap();
                    session.set_current_key(source_index.and_then(|index| session.winlink_at_index(index)));
                    let old_links = [2, 5, 8].map(|index| {
                        registry
                            .winlinks_mut()
                            .add_winlink(member, index)
                            .unwrap()
                    });
                    for old_key in old_links {
                        registry
                            .winlink_mut(old_key)
                            .unwrap()
                            .mark_visited();
                    }
                    let session = registry
                        .session_mut(member)
                        .unwrap();
                    session.set_current_key(member_index.and_then(|index| session.winlink_at_index(index)));
                    session
                        .last_windows_mut()
                        .extend([old_links[2], old_links[1], old_links[0]]);
                    let old_windows = mem::take(session.windows_mut());
                    let new_links = [2, 8].map(|index| {
                        registry
                            .winlinks_mut()
                            .add_winlink(member, index)
                            .unwrap()
                    });
                    let alert_flags = [WinLinkFlags::BELL, WinLinkFlags::ACTIVITY];
                    for (new_key, alerts) in new_links
                        .into_iter()
                        .zip(alert_flags)
                    {
                        registry
                            .winlink_mut(new_key)
                            .unwrap()
                            .add_alerts(alerts);
                    }

                    // When
                    SessionGroups::remap_current_and_history(registry, source, member);

                    // Then
                    let session = registry
                        .session(member)
                        .unwrap();
                    assert_eq!(session.current_key(), session.winlink_at_index(expected_index));
                    assert_eq!(session.last_windows(), &[new_links[1], new_links[0]]);
                    for (new_key, alerts) in new_links
                        .into_iter()
                        .zip(alert_flags)
                    {
                        let link = registry
                            .winlink(new_key)
                            .unwrap();
                        assert_eq!(link.flags(), alerts | WinLinkFlags::VISITED);
                    }
                    assert_eq!(old_windows.len(), 3);
                    for old_key in old_links {
                        let old_link = registry
                            .winlink(old_key)
                            .expect("old links must outlive the remap stage");
                        assert_eq!(old_link.flags(), WinLinkFlags::VISITED);
                    }
                });
        }
    }
}
