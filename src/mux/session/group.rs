use crate::app::core::CoreState;
use crate::command::cmd_find::{FindFlags, FindState};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::model::{SessionGroupKey, SessionKey};
use crate::mux::window::{winlink_remove, winlink_set_window};
use crate::platform::bytes::c_string_bytes;

use super::{SessionRecords, SessionRecordsMut, Sessions, WINLINK_ALERTFLAGS, WINLINK_VISITED};

/// Group membership and synchronization over the role root.
#[derive(Clone, Copy)]
pub(crate) struct SessionGroups<'a> {
    core: &'a CoreState,
}

impl<'a> SessionGroups<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    pub(crate) fn ensure(&self, name: &[u8]) -> SessionGroupKey {
        let name = c_string_bytes(name);
        self.core
            .with_registry_mut(|registry| SessionRecordsMut::new(registry).ensure_group(name))
    }

    pub(crate) fn add(&self, group: SessionGroupKey, session: SessionKey) {
        let added = self
            .core
            .with_registry_mut(|registry| SessionRecordsMut::new(registry).add_group_member(group, session));
        if added {
            self.fire(SessionGroupNotification::Added, group, session);
        }
    }

    pub(crate) fn remove(&self, session: SessionKey) {
        let group = self
            .core
            .with_registry(|registry| SessionRecords::new(registry).group_for(session));
        let Some(group) = group else { return };
        // The removal payload must observe the old membership and group size.
        self.fire(SessionGroupNotification::Removed, group, session);
        let owner = self
            .core
            .with_registry_mut(|registry| SessionRecordsMut::new(registry).remove_group_member(group, session));
        drop(owner);
    }

    fn fire(&self, kind: SessionGroupNotification, group: SessionGroupKey, session: SessionKey) {
        let is_alive = self
            .core
            .with_registry(|registry| SessionRecords::new(registry).is_alive(session));
        let (group_name, group_size) = self
            .core
            .with_registry(|registry| {
                let group = registry
                    .group(group)
                    .expect("registered group disappeared");
                (
                    group
                        .name
                        .clone(),
                    group.len(),
                )
            });
        let mut payload = NotificationData::new();
        if is_alive {
            let mut target = FindState::default();
            target.fill_from_session(self.core, session, FindFlags::empty());
            payload.set_target_keys(self.core, &target);
        }
        payload.set_session_key(self.core, b"session", session);
        payload.set(b"group", &group_name);
        payload.set_uint(b"group_size", group_size as u32);
        let notification = match kind {
            SessionGroupNotification::Added => Notification::SessionAddedToGroup(payload),
            SessionGroupNotification::Removed => Notification::SessionRemovedFromGroup(payload),
        };
        Events::new(self.core).fire(notification);
    }

    pub(crate) fn synchronize_to(&self, session: SessionKey) {
        let target = self
            .core
            .with_registry(|registry| {
                let group = SessionRecords::new(registry).group_for(session)?;
                registry
                    .group(group)?
                    .session_keys()
                    .find(|&member| member != session)
            });
        if let Some(target) = target {
            self.synchronize_pair(target, session);
        }
    }

    pub(crate) fn synchronize_from(&self, target: SessionKey) {
        let members = self
            .core
            .with_registry(|registry| {
                let Some(group) = SessionRecords::new(registry).group_for(target) else {
                    return Vec::new();
                };
                registry
                    .group(group)
                    .expect("registered group disappeared")
                    .session_keys()
                    .collect::<Vec<_>>()
            });
        // Notifications may re-enter; preserve member order without holding a registry borrow.
        for session in members {
            if session != target {
                self.synchronize_pair(target, session);
            }
        }
    }

    fn synchronize_pair(&self, target: SessionKey, key: SessionKey) {
        if self
            .core
            .with_registry(|registry| {
                registry
                    .session(target)
                    .expect("source session disappeared")
                    .windows
                    .is_empty()
            })
        {
            return;
        }
        let current_index = self
            .core
            .with_registry(|registry| {
                registry
                    .session_records()
                    .current(key)
                    .map(|winlink| winlink.idx)
            });
        let current_missing = match current_index {
            Some(index) => self
                .core
                .with_registry(|registry| {
                    registry
                        .session(target)
                        .expect("source session disappeared")
                        .winlink_at_index(index)
                        .is_none()
                }),
            None => false,
        };
        let sessions = Sessions::new(self.core);
        if current_missing && sessions.last(key) != 0 && sessions.previous(key, false) != 0 {
            sessions.next(key, false);
        }
        let mut old_windows = self
            .core
            .with_registry_mut(|registry| {
                std::mem::take(
                    &mut registry
                        .session_mut(key)
                        .expect("group member disappeared")
                        .windows,
                )
            });
        let target_links = self
            .core
            .with_registry(|registry| {
                registry
                    .session_winlink_keys(target)
                    .expect("source session disappeared")
            });
        for target_link in target_links {
            let (window, index) = self
                .core
                .with_registry(|registry| {
                    let winlink = registry
                        .winlink(target_link)
                        .expect("source link disappeared");
                    (
                        winlink
                            .window_key()
                            .expect("source link has a window"),
                        winlink.idx,
                    )
                });
            let new_key = self
                .core
                .with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(
                            key,
                            index,
                            self.core
                                .handle(),
                        )
                })
                .expect("synchronized link index is free");
            winlink_set_window(self.core, new_key, window);
            // Linked notifications intentionally precede copying alert flags.
            Events::new(self.core)
                .fire(Notification::WindowLinked(NotificationData::for_winlink_key(self.core, new_key)));
            self.core
                .with_registry_mut(|registry| {
                    let flags = registry
                        .winlink(target_link)
                        .expect("source link disappeared")
                        .flags;
                    registry
                        .winlink_mut(new_key)
                        .expect("synchronized link disappeared")
                        .flags |= flags & WINLINK_ALERTFLAGS;
                });
        }
        self.core
            .with_registry_mut(|registry| {
                let current = registry
                    .session(key)
                    .expect("group member disappeared")
                    .current_key();
                let current = current.or_else(|| {
                    registry
                        .session(target)
                        .expect("source session disappeared")
                        .current_key()
                });
                let index = current.map(|link| {
                    registry
                        .winlink(link)
                        .expect("current link disappeared")
                        .idx
                });
                let session = registry
                    .session_mut(key)
                    .expect("group member disappeared");
                session.curw = index.and_then(|index| session.winlink_at_index(index));
                if session
                    .curw
                    .is_none()
                {
                    let first = session
                        .winlink_keys()
                        .next();
                    session.curw = first;
                }
                let old_history = std::mem::take(&mut session.lastw);
                for old_key in old_history {
                    let index = registry
                        .winlink(old_key)
                        .expect("history link disappeared")
                        .idx;
                    let replacement = registry
                        .session(key)
                        .expect("group member disappeared")
                        .winlink_at_index(index);
                    if let Some(replacement) = replacement {
                        registry
                            .session_mut(key)
                            .expect("group member disappeared")
                            .lastw
                            .push(replacement);
                        registry
                            .winlink_mut(replacement)
                            .expect("replacement link disappeared")
                            .flags |= WINLINK_VISITED;
                    }
                }
            });
        while let Some(&old_key) = old_windows
            .values()
            .next()
        {
            let window_id = self
                .core
                .with_registry(|registry| {
                    let link = registry
                        .winlink(old_key)
                        .expect("old link disappeared");
                    let window = registry
                        .window_storage(
                            link.window_key()
                                .expect("old link has a window"),
                        )
                        .expect("old window disappeared");
                    window.id
                });
            let matching = self
                .core
                .with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .expect("group member disappeared");
                    registry
                        .winlinks()
                        .winlink_by_window_id(&session.windows, window_id)
                });
            if matching.is_none() {
                Events::new(self.core)
                    .fire(Notification::WindowUnlinked(NotificationData::for_winlink_key(self.core, old_key)));
            }
            winlink_remove(self.core, old_key, Some(&mut old_windows));
        }
    }
}

enum SessionGroupNotification {
    Added,
    Removed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::session::{Session, SessionGroup};

    mod membership {
        use super::*;

        /// Given a group with one member, when duplicate membership is requested and the member leaves,
        /// then the duplicate is ignored and the empty group is unindexed before its owner is dropped.
        #[test]
        fn duplicate_join_is_ignored_and_last_leave_removes_the_group() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = &fixture._core;
            let session = fixture.key;
            core.with_registry_mut(|registry| {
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
        let core = crate::app::core::test_core();
        core.with_registry_mut(|registry| {
            let mut members = Vec::new();
            for attached in [2, 3] {
                let mut session = Box::new(Session::new(Box::default()));
                session.attached = attached;
                let key = registry
                    .try_insert_session(session)
                    .unwrap_or_else(|_| panic!("session fixture"));
                registry
                    .session_mut(key)
                    .unwrap()
                    .key = Some(key);
                members.push(key);
            }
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
            let window = registry
                .try_insert_window(Box::new(crate::mux::window::window_empty()))
                .unwrap_or_else(|_| panic!("window fixture"));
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
}
