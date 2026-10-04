use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::mux::model::SessionKey;
use crate::ui::sort::{SortCriteria, sort_get_sessions};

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
            crate::fatalx!("session {} not found in sorted list", LogBytes::new(session.name()));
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
    use crate::mux::session::fixtures::register_session;
    use crate::mux::session::tests::insert_session;
    use crate::mux::window::{CurrentLinkChange, WinLinkFlags};

    use super::*;

    mod sorted_neighbors {
        use super::*;
        use crate::ui::sort::SortOrder;

        /// Given equal activity times and byte-ordered names, when cycling, then ties, wraps and reverse order agree.
        #[test]
        fn cycling_preserves_ties_wraps_and_detached_membership() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let names: [&[u8]; 3] = [b"alpha", b"middle", b"z\xff"];
            let keys = names.map(|name| {
                let key = insert_session(&core, 0);
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(key)
                        .unwrap();
                    session.rename(BString::from(name));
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
            let core = crate::app::core::test_support::test_core();
            let id = SessionId::new(10);
            let key = register_session(&core, id.get(), b"", 0);
            core.with_registry_mut(|registry| registry.index_session(key));
            // When / Then
            assert_eq!(
                core.sessions()
                    .find_by_id(id),
                Some(key),
                "indexed public ID"
            );
            assert_eq!(
                core.sessions()
                    .find_by_id(SessionId::new(11)),
                None,
                "missing public ID"
            );
            core.with_registry_mut(|registry| registry.detach_session_indices(key));
            assert_eq!(
                core.sessions()
                    .find_by_id(id),
                None,
                "detached public ID"
            );
            assert!(
                core.with_registry(|registry| registry
                    .session(key)
                    .is_some()),
                "still retained"
            );
        }

        /// Given an indexed maximum public ID, when ID text crosses the C NUL boundary,
        /// then the valid prefix resolves and malformed or overflowing IDs do not.
        #[test]
        fn maximum_id_and_nul_boundary_are_preserved() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = register_session(&core, u32::MAX, b"maximum", 0);
            core.with_registry_mut(|registry| registry.index_session(key));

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
        let core = crate::app::core::test_support::test_core();
        let session = insert_session(&core, 0);
        let (window_key, links) = core.with_registry_mut(|registry| {
            assert_eq!(
                registry
                    .session_records()
                    .adjacent_winlink(session, true, false),
                None
            );
            let window = Box::new(crate::mux::window::test_support::window_empty());
            let window_key = registry.insert_window(window);
            registry
                .window_mut(window_key)
                .unwrap()
                .bind(crate::mux::WindowId::new(29), window_key);
            let mut links = Vec::new();
            for index in [9, 2, 5] {
                let key = registry
                    .winlinks_mut()
                    .add_winlink(session, index)
                    .expect("link fixture");
                links.push(key);
            }
            (window_key, links)
        });
        for &link in &links {
            core.windows()
                .set_link_window(link, window_key);
        }
        core.with_registry_mut(|registry| {
            let [last, first, middle] = links.as_slice() else {
                unreachable!()
            };
            let owner = registry
                .session_mut(session)
                .unwrap();
            owner.set_current_key(Some(*last));
            owner
                .last_windows_mut()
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
                    .index(),
                9
            );
            assert_eq!(
                registry
                    .session_records()
                    .last_link(session)
                    .unwrap()
                    .index(),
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
                .add_alerts(WinLinkFlags::ALERTS);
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
                    .winlink_by_window(owner.windows(), window_key),
                Some(*first)
            );
            assert_eq!(
                registry
                    .winlinks()
                    .winlink_by_window_id(owner.windows(), crate::mux::WindowId::new(29)),
                Some(*first)
            );
            registry
                .session_mut(session)
                .unwrap()
                .windows_mut()
                .remove(&9);
            assert_eq!(
                registry
                    .session_records()
                    .current(session)
                    .unwrap()
                    .index(),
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
                .mark_visited();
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
                    .last_windows(),
                &[*last, *middle]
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
                    .last_windows(),
                &[*first, *last]
            );
            assert_eq!(
                registry
                    .winlink(*middle)
                    .unwrap()
                    .flags()
                    & WinLinkFlags::VISITED,
                WinLinkFlags::empty()
            );
        });
    }

    /// Given byte-indexed sessions, when detaching and renaming, then lookups exclude the old name before reindexing.
    #[test]
    fn name_index_uses_bytes_and_reindexes_before_publishing_a_rename() {
        let core = crate::app::core::test_support::test_core();
        // Given
        let [first_key, second_key] =
            [(10, b"alpha".as_slice()), (11, b"z\xff")].map(|(id, name)| register_session(&core, id, name, 1));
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
                .rename(BString::from(renamed))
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
