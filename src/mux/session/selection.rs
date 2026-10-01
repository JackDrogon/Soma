use std::ptr;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::mux::model::SessionKey;
use crate::ui::sort::{SortCriteria, sort_get_sessions};

use super::{Session, Sessions};

// layout-shim
pub fn session_find(core: &CoreState, name: &[u8]) -> *mut Session {
    Sessions::new(core)
        .find(name)
        .map_or(ptr::null_mut(), |key| {
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(key)
                    .map_or(ptr::null_mut(), ptr::from_mut)
            })
        })
}

pub(crate) fn session_adjacent(
    core: &CoreState,
    key: SessionKey,
    criteria: &SortCriteria,
    forward: bool,
) -> Option<SessionKey> {
    if !core.with_registry(|registry| {
        registry
            .session_records()
            .is_alive(key)
    }) {
        return None;
    }
    let sessions = sort_get_sessions(core, criteria);
    let index = match sessions
        .iter()
        .position(|&candidate| candidate == key)
    {
        Some(index) => index,
        None => core.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("indexed session disappeared");
            crate::fatalx!("session {} not found in sorted list", LogBytes(&session.name));
        }),
    };
    let adjacent = if forward {
        (index + 1) % sessions.len()
    } else if index == 0 {
        sessions.len() - 1
    } else {
        index - 1
    };
    Some(sessions[adjacent])
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use crate::mux::SessionId;
    use crate::mux::session::WINLINK_ALERTFLAGS;
    use crate::mux::session::tests::insert_session;
    use crate::mux::window::CurrentLinkChange;

    use super::*;

    mod sorted_neighbors {
        use super::*;
        use crate::ui::sort::SortOrder;

        /// Given equal activity times and byte-ordered names, when cycling, then ties, wraps and reverse order agree.
        #[test]
        fn cycling_preserves_ties_wraps_and_detached_membership() {
            // Given
            let core = crate::app::core::test_core();
            let names: [&[u8]; 3] = [b"alpha", b"middle", b"z\xff"];
            let keys = names.map(|name| {
                let key = insert_session(&core, 0);
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(key)
                        .unwrap();
                    session.name = BString::from(name);
                    registry.index_session(key);
                });
                key
            });
            let mut criteria = SortCriteria {
                order: SortOrder::SORT_ACTIVITY,
                reversed: 0,
                order_seq: &[],
            };

            // When / Then
            assert_eq!(session_adjacent(&core, keys[0], &criteria, true), Some(keys[1]), "activity tie");
            assert_eq!(session_adjacent(&core, keys[2], &criteria, true), Some(keys[0]), "forward wrap");
            assert_eq!(session_adjacent(&core, keys[0], &criteria, false), Some(keys[2]), "backward wrap");
            criteria.reversed = 1;
            assert_eq!(session_adjacent(&core, keys[0], &criteria, true), Some(keys[2]), "reversed order");
            core.with_registry_mut(|registry| {
                registry.detach_session_indices(keys[1]);
                registry.detach_session_indices(keys[2]);
            });
            assert_eq!(session_adjacent(&core, keys[0], &criteria, true), Some(keys[0]), "single session");
            assert_eq!(session_adjacent(&core, keys[1], &criteria, false), None, "detached session");
        }
    }

    mod id_lookup {
        use super::*;

        /// Given an indexed public ID, when detached, then key lookup excludes the retained session.
        #[test]
        fn numeric_ids_resolve_only_indexed_sessions() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = &fixture._core;
            let id = SessionId::new(10);
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(fixture.key)
                    .unwrap()
                    .id = id;
                registry.index_session(fixture.key);
            });
            // When / Then
            assert_eq!(
                core.sessions()
                    .find_by_id(id),
                Some(fixture.key),
                "indexed public ID"
            );
            assert_eq!(
                core.sessions()
                    .find_by_id(SessionId::new(11)),
                None,
                "missing public ID"
            );
            core.with_registry_mut(|registry| registry.detach_session_indices(fixture.key));
            assert_eq!(
                core.sessions()
                    .find_by_id(id),
                None,
                "detached public ID"
            );
            assert!(
                core.with_registry(|registry| registry
                    .session(fixture.key)
                    .is_some()),
                "still retained"
            );
        }

        /// Given an indexed maximum public ID, when ID text crosses the C NUL boundary,
        /// then the valid prefix resolves and malformed or overflowing IDs do not.
        #[test]
        fn maximum_id_and_nul_boundary_are_preserved() {
            // Given
            let fixture = crate::mux::session::tests::RegisteredSession::new(0);
            let core = &fixture._core;
            let key = fixture.key;
            core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .unwrap();
                session.id = SessionId::new(u32::MAX);
                session.name = BString::from(b"maximum");
                registry.index_session(key);
            });

            // When / Then
            core.with_registry(|registry| {
                for text in [b"$4294967295".as_slice(), b"$4294967295\0ignored"] {
                    assert_eq!(
                        registry
                            .session_records()
                            .key_by_id_text(text),
                        Some(key),
                        "ID text {text:?}"
                    );
                }
                for text in [b"$4294967296".as_slice(), b"$", b"4294967295", b"$-1", b"$\xff"] {
                    assert_eq!(
                        registry
                            .session_records()
                            .key_by_id_text(text),
                        None,
                        "invalid ID text {text:?}"
                    );
                }
            });
        }
    }

    #[test]
    fn keyed_queries_preserve_index_order_alert_wrap_and_detached_current() {
        let core = crate::app::core::test_core();
        let session = insert_session(&core, 0);
        core.with_registry_mut(|registry| {
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, true, false),
                None
            );
            let mut window = Box::new(crate::mux::window::window_empty());
            window.id = crate::mux::WindowId::new(29);
            let window_key = registry
                .try_insert_window(window)
                .unwrap_or_else(|_| panic!("window fixture"));
            let mut links = Vec::new();
            for index in [9, 2, 5] {
                let link = Box::new(crate::mux::window::WinLink {
                    idx: index,
                    model: core.handle(),
                    key: None,
                    session,
                    window_key: Some(window_key),
                    flags: 0,
                });
                let key = registry
                    .try_insert_winlink(link)
                    .unwrap_or_else(|_| panic!("link fixture"));
                registry
                    .winlink_mut(key)
                    .unwrap()
                    .key = Some(key);
                registry
                    .session_mut(session)
                    .unwrap()
                    .windows
                    .insert(index, key);
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .winlinks
                    .push(key);
                links.push(key);
            }
            let [last, first, middle] = links.as_slice() else {
                unreachable!()
            };
            let owner = registry
                .session_mut(session)
                .unwrap();
            owner.curw = Some(*last);
            owner
                .lastw
                .push(*middle);
            assert_eq!(
                owner
                    .winlink_keys()
                    .collect::<Vec<_>>(),
                [*first, *middle, *last]
            );
            assert_eq!(owner.winlink_at_index(5), Some(*middle));
            assert_eq!(owner.winlink_at_index(3), None);
            assert_eq!(owner.next_winlink_key(5), Some(*last));
            assert_eq!(owner.previous_winlink_key(5), Some(*first));
            assert_eq!(
                registry
                    .session_records()
                    .current(session)
                    .unwrap()
                    .idx,
                9
            );
            assert_eq!(
                registry
                    .session_records()
                    .last_link(session)
                    .unwrap()
                    .idx,
                5
            );
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, true, false),
                Some(*first)
            );
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, false, false),
                Some(*middle)
            );
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, true, true),
                None
            );
            registry
                .winlink_mut(*middle)
                .unwrap()
                .flags = WINLINK_ALERTFLAGS;
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, true, true),
                Some(*middle)
            );
            assert_eq!(
                registry
                    .winlinks()
                    .advance_winlink(*last, session, 4, true),
                *first
            );
            assert_eq!(
                registry
                    .winlinks()
                    .advance_winlink(*first, session, 4, false),
                *last
            );
            assert_eq!(
                registry
                    .winlinks()
                    .advance_winlink(*first, session, -1, true),
                *first
            );
            assert!(
                registry
                    .session_records()
                    .has_window(session, window_key)
            );
            let owner = registry
                .session(session)
                .unwrap();
            assert_eq!(
                registry
                    .winlinks()
                    .winlink_by_window(&owner.windows, window_key),
                Some(*first)
            );
            assert_eq!(
                registry
                    .winlinks()
                    .winlink_by_window_id(&owner.windows, crate::mux::WindowId::new(29)),
                Some(*first)
            );
            registry
                .session_mut(session)
                .unwrap()
                .windows
                .remove(&9);
            assert_eq!(
                registry
                    .session_records()
                    .current(session)
                    .unwrap()
                    .idx,
                9
            );
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, true, false),
                Some(*first)
            );
            assert_eq!(
                registry
                    .winlinks_mut()
                    .set_current_winlink(session, None),
                CurrentLinkChange::Missing
            );
            assert_eq!(
                registry
                    .winlinks_mut()
                    .set_current_winlink(session, Some(*last)),
                CurrentLinkChange::Unchanged
            );
            registry
                .winlink_mut(*middle)
                .unwrap()
                .flags |= super::super::WINLINK_VISITED;
            assert_eq!(
                registry
                    .winlinks_mut()
                    .set_current_winlink(session, Some(*first)),
                CurrentLinkChange::Changed(Some(*last))
            );
            assert_eq!(
                registry
                    .session(session)
                    .unwrap()
                    .lastw,
                [*last, *middle]
            );
            assert_eq!(
                registry
                    .winlinks_mut()
                    .set_current_winlink(session, Some(*middle)),
                CurrentLinkChange::Changed(Some(*first))
            );
            assert_eq!(
                registry
                    .session(session)
                    .unwrap()
                    .lastw,
                [*first, *last]
            );
            assert_eq!(
                registry
                    .winlink(*middle)
                    .unwrap()
                    .flags
                    & super::super::WINLINK_VISITED,
                0
            );
        });
    }

    /// Given byte-indexed sessions, when detaching and renaming, then lookups exclude the old name before reindexing.
    #[test]
    fn name_index_uses_bytes_and_reindexes_before_publishing_a_rename() {
        let core = crate::app::core::test_core();
        // Given
        let [first_key, second_key] = [(10, b"alpha".as_slice()), (11, b"z\xff")].map(|(id, name)| {
            core.with_registry_mut(|registry| {
                let mut session = Box::new(Session::new(Box::default()));
                session.model = Some(core.handle());
                session.id = SessionId::new(id);
                session.name = BString::from(name);
                let key = registry
                    .try_insert_session(session)
                    .unwrap_or_else(|_| panic!("session fixture"));
                registry
                    .session_mut(key)
                    .unwrap()
                    .key = Some(key);
                key
            })
        });
        // When / Then
        assert_eq!(core.with_registry_mut(|registry| registry.index_session(first_key)), None);
        assert_eq!(core.with_registry_mut(|registry| registry.index_session(second_key)), None);
        assert_eq!(core.with_registry(|registry| registry.first_session_key()), Some(first_key));
        assert_eq!(core.with_registry(|registry| registry.next_session_key(b"alpha")), Some(second_key));
        assert_eq!(
            core.sessions()
                .find_by_id(SessionId::new(10)),
            Some(first_key)
        );
        core.with_registry(|registry| {
            assert!(
                registry
                    .session_records()
                    .is_alive(first_key)
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$10"),
                Some(first_key)
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"10"),
                None
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$-1"),
                None
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$4294967296"),
                None
            );
        });

        core.with_registry_mut(|registry| registry.detach_session_indices(first_key));
        assert_eq!(
            core.sessions()
                .find_by_id(SessionId::new(10)),
            None
        );
        assert!(!core.with_registry(|registry| {
            registry
                .session_records()
                .is_alive(first_key)
        }));
        assert!(core.with_registry(|registry| {
            registry
                .session(first_key)
                .is_some()
        }));
        let renamed = b"z\xfe";
        core.with_registry_mut(|registry| {
            registry
                .session_mut(first_key)
                .unwrap()
                .name = BString::from(renamed)
        });
        assert_eq!(core.with_registry_mut(|registry| registry.index_session(first_key)), None);
        assert_eq!(
            core.sessions()
                .find(b"alpha"),
            None
        );
        assert_eq!(
            core.sessions()
                .find(renamed),
            Some(first_key)
        );
        assert_eq!(core.with_registry(|registry| registry.next_session_key(renamed)), Some(second_key));
        core.with_registry_mut(|registry| {
            registry.detach_session_indices(first_key);
            registry.detach_session_indices(second_key);
            drop(registry.remove_session(first_key));
            drop(registry.remove_session(second_key));
        });
    }
}
