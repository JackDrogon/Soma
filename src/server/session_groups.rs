use bstr::BString;

use super::ServerBorrow;
use crate::events::payload::window_notifications::{
    GroupMembershipFacts, SessionGroupNotification, prepare_group_membership, prepare_group_window_linked,
    prepare_group_window_unlinked,
};
use crate::kernel::model_key::{SessionGroupKey, SessionKey};
use crate::mux::session::{SessionGroups, SessionRecords, Sessions, WindowSelection};
use crate::mux::window::WinLinkMap;
use crate::server::session_links;

/// Joins a registered group only if the session is not already grouped.
/// Port of `session_group_add()`; fires the committed membership after releasing the borrow.
/// Notification sinks may re-enter; a rejected join has no effects.
pub fn add(server: ServerBorrow<'_>, group: SessionGroupKey, session: SessionKey) {
    if SessionGroups::new(server.mux()).add_member(group, session) {
        fire(server, SessionGroupNotification::Added, group, session);
    }
}

/// Leaves the session's group, retiring an empty group; ungrouped sessions are a no-op.
/// Port of `session_group_remove()`; notification sinks observe the old membership and may re-enter.
pub(crate) fn remove(server: ServerBorrow<'_>, session: SessionKey) {
    let mux = server.mux();
    let group = mux.with_registry(|registry| SessionRecords::new(registry).group_for(session));
    let Some(group) = group else { return };
    // The removal payload must observe the old membership and group size.
    fire(server, SessionGroupNotification::Removed, group, session);
    SessionGroups::new(mux).remove_member(group, session);
}

/// Fires a membership payload while the registered group and session storage still exist.
/// Port of `session_group_fire()`; only live sessions supply a target, and group size is sampled
/// before dispatch. All registry borrows end before synchronous, potentially re-entrant sinks run.
fn fire(server: ServerBorrow<'_>, kind: SessionGroupNotification, group: SessionGroupKey, session: SessionKey) {
    let mux = server.mux();
    let facts = mux.with_registry(|registry| {
        let owner = registry
            .group(group)
            .expect("registered group disappeared");
        let target = if SessionRecords::new(registry).is_alive(session) {
            Some(
                registry
                    .targets()
                    .session_target(session),
            )
        } else {
            None
        };
        GroupMembershipFacts::new(session, target, BString::from(owner.name()), owner.len() as u32)
    });
    crate::server::event_dispatch::fire(server, prepare_group_membership(mux, kind, facts));
}

/// Rebuilds the member's links from the first other member in group insertion order.
/// Port of `session_group_synchronize_to()`; ungrouped or sole members are unchanged.
/// Synchronization may fire re-entrant window notifications outside registry borrows.
pub fn synchronize_to(server: ServerBorrow<'_>, session: SessionKey) {
    let target = server
        .mux()
        .with_registry(|registry| {
            let group = SessionRecords::new(registry).group_for(session)?;
            registry
                .group(group)?
                .session_keys()
                .find(|&member| member != session)
        });
    if let Some(target) = target {
        synchronize_pair(server, target, session);
    }
}

/// Rebuilds every other member's links from the target, in captured group insertion order.
/// Port of `session_group_synchronize_from()`; an ungrouped target is a no-op.
/// The member snapshot outlives each registry borrow so notifications may re-enter between members.
pub fn synchronize_from(server: ServerBorrow<'_>, target: SessionKey) {
    let members = server
        .mux()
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
            synchronize_pair(server, target, session);
        }
    }
}

/// Replaces a registered member's links, selection and history from a registered source's indexes.
/// Port of `session_group_synchronize1()`; an empty source is unchanged. All referenced owners
/// must remain available across re-entrant notifications: linked precedes alert copying,
/// selection/history repair precedes old-link release, and unlinked precedes each removal.
///
/// # Panics
/// The sessions and their referenced owners must remain registered across notifications.
fn synchronize_pair(server: ServerBorrow<'_>, target: SessionKey, key: SessionKey) {
    let mux = server.mux();
    // Step 1: skip an empty source; otherwise move a vanished current index before replacing the map.
    let source_is_empty = mux.with_registry(|registry| {
        let source = registry
            .session(target)
            .expect("source session disappeared");
        source
            .windows()
            .is_empty()
    });
    if source_is_empty {
        return;
    }
    select_surviving_current(server, target, key);

    // Step 2: detach the old map without releasing links needed by selection and history repair.
    let mut old_windows = Sessions::new(mux).take_links(key);

    // Step 3: publish each replacement link before sampling and copying its source's alerts.
    copy_group_links(server, target, key);

    // Step 4: repair selection and MRU indexes while the old links are still alive.
    mux.with_registry_mut(|registry| SessionGroups::remap_current_and_history(registry, target, key));

    // Step 5: notify only vanished window identities, immediately before releasing each old link.
    release_replaced_links(server, key, &mut old_windows);
}

/// Moves off a current index missing from the source, trying MRU, previous, then next in that order.
/// Port of the pre-replacement selection in `session_group_synchronize1()`; selection callbacks
/// run before the old map is detached, outside all registry borrows.
///
/// # Panics
/// Panics if either session or any owner used by a changed selection disappears.
fn select_surviving_current(server: ServerBorrow<'_>, target: SessionKey, key: SessionKey) {
    let current_missing = server
        .mux()
        .with_registry(|registry| {
            let Some(current) = registry
                .session_records()
                .current(key)
            else {
                return false;
            };
            let source = registry
                .session(target)
                .expect("source session disappeared");
            source
                .winlink_at_index(current.index())
                .is_none()
        });
    if current_missing
        && session_links::last(server, key) != WindowSelection::Changed
        && session_links::previous(server, key, false) != WindowSelection::Changed
    {
        session_links::next(server, key, false);
    }
}

/// Links source indexes in order, publishing each link before copying only its alert flags.
/// Port of the link loop in `session_group_synchronize1()`; the member's map is empty and
/// source owners must survive re-entrant notifications. Source flags are read after dispatch.
///
/// # Panics
/// Panics if an owner disappears or a source index is not free in the member's map.
fn copy_group_links(server: ServerBorrow<'_>, target: SessionKey, key: SessionKey) {
    let mux = server.mux();
    let target_links = mux.with_registry(|registry| {
        registry
            .session_winlink_keys(target)
            .expect("source session disappeared")
    });
    for target_link in target_links {
        let (window, index) = mux.with_registry(|registry| {
            let winlink = registry
                .winlink(target_link)
                .expect("source link disappeared");
            (
                winlink
                    .window_key()
                    .expect("source link has a window"),
                winlink.index(),
            )
        });
        let new_key = Sessions::new(mux)
            .link_window(key, window, index)
            .expect("synchronized link index is free");
        // Linked notifications intentionally precede copying alert flags.
        crate::server::event_dispatch::fire(server, prepare_group_window_linked(mux, new_key));
        SessionGroups::new(mux).copy_link_alerts(target_link, new_key);
    }
}

/// Releases detached old links in index order after selection/history repair, notifying missing windows.
/// Port of the release loop in `session_group_synchronize1()`; matching uses window identity,
/// not index, and each unlinked notification runs before that link's ownership is released.
///
/// # Panics
/// Panics if the member or an old link/window disappears before its release.
fn release_replaced_links(server: ServerBorrow<'_>, key: SessionKey, old_windows: &mut WinLinkMap) {
    let mux = server.mux();
    while let Some(&old_key) = old_windows
        .values()
        .next()
    {
        let matching = mux.with_registry(|registry| {
            let link = registry
                .winlink(old_key)
                .expect("old link disappeared");
            let window = registry
                .window_storage(
                    link.window_key()
                        .expect("old link has a window"),
                )
                .expect("old window disappeared");
            let session = registry
                .session(key)
                .expect("group member disappeared");
            registry
                .winlinks()
                .winlink_by_window_id(session.windows(), window.id())
        });
        if matching.is_none() {
            crate::server::event_dispatch::fire(server, prepare_group_window_unlinked(mux, old_key));
        }
        crate::server::window_lifecycle::remove_link(server, old_key, Some(old_windows));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::config::options::OptionDef;
    use crate::events::Events;
    use crate::mux::test_support::{quiet_window, session, session_init, win_link};
    use crate::mux::window::WinLinkFlags;
    use crate::server::session_links::attach;
    use crate::server::test_support::{self as S, probe};

    /// Enables the global `focus-events` default so selection reads a defined option.
    fn enable_focus_events(server: ServerBorrow<'_>) {
        let focus = OptionDef::find(b"focus-events").expect("focus-events is a known option");
        let globals = server
            .mux()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(focus, None);
    }

    /// Given grouped sessions with sparse indexes and alerts, when synchronized and renumbered,
    /// then both members share windows while selection and alert flags survive renumbering.
    #[test]
    fn group_sync_and_renumber_preserve_windows_selection_and_alerts() {
        // Given
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let source = crate::server::session_lifecycle::create_session(server, session_init());
        let member = crate::server::session_lifecycle::create_session(server, session_init());
        // As in new-session, a member already has a current window when it joins the group.
        let initial = attach(server, member, quiet_window(server.mux()), 0).unwrap();
        let first = attach(server, source, quiet_window(server.mux()), 3).unwrap();
        let second = attach(server, source, quiet_window(server.mux()), 8).unwrap();
        let mux = server.mux();
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(source)
                .unwrap()
                .set_current_key(Some(second));
            registry
                .session_mut(member)
                .unwrap()
                .set_current_key(Some(initial));
            session::last_windows_mut(
                registry
                    .session_mut(source)
                    .unwrap(),
            )
            .push(first);
            registry
                .session_mut(source)
                .unwrap()
                .options_mut()
                .set_number(b"base-index", 1);
            win_link::add_alerts(
                registry
                    .winlink_mut(first)
                    .unwrap(),
                WinLinkFlags::ALERTS,
            );
            win_link::mark_visited(
                registry
                    .winlink_mut(first)
                    .unwrap(),
            );
        });
        let group = SessionGroups::new(mux).ensure(b"contract-group");
        add(server, group, source);
        add(server, group, member);

        // When
        synchronize_to(server, member);
        crate::server::session_links::renumber_windows(server, source);

        // Then
        mux.with_registry(|registry| {
            let source = registry
                .session(source)
                .unwrap();
            let member = registry
                .session(member)
                .unwrap();
            assert_eq!(
                source
                    .windows()
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                [1, 2]
            );
            assert_eq!(
                member
                    .windows()
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                [3, 8]
            );
            assert_eq!(
                registry
                    .winlink(
                        source
                            .current_key()
                            .unwrap()
                    )
                    .unwrap()
                    .index(),
                2
            );
            let first = registry
                .winlink(
                    source
                        .winlink_at_index(1)
                        .unwrap(),
                )
                .unwrap();
            assert_eq!(first.flags() & WinLinkFlags::ALERTS, WinLinkFlags::ALERTS);
            assert_eq!(
                first.window_key(),
                registry
                    .winlink(
                        member
                            .winlink_at_index(3)
                            .unwrap()
                    )
                    .unwrap()
                    .window_key()
            );
            assert_eq!(
                registry
                    .winlink(
                        source
                            .last_link_key()
                            .unwrap()
                    )
                    .unwrap()
                    .index(),
                1
            );
        });
    }

    /// Group synchronization publishes links before copying alerts and repairs selection/history before unlinking.
    #[test]
    fn group_sync_preserves_current_history_alerts_and_notification_order() {
        for current_index in [Some(8), Some(5), None] {
            let fixture = S::ServerFixture::new();
            enable_focus_events(fixture.borrow());
            let server = fixture.borrow();
            let source = crate::server::session_lifecycle::create_session(server, session_init());
            let member = crate::server::session_lifecycle::create_session(server, session_init());
            let shared = quiet_window(server.mux());
            let source_links = [
                attach(server, source, shared, 2).unwrap(),
                attach(server, source, quiet_window(server.mux()), 8).unwrap(),
            ];
            let old_links = [
                attach(server, member, shared, 2).unwrap(),
                attach(server, member, quiet_window(server.mux()), 5).unwrap(),
                attach(server, member, quiet_window(server.mux()), 8).unwrap(),
            ];
            let mux = server.mux();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(source)
                    .unwrap()
                    .set_current_key(Some(source_links[1]));
                let owner = registry
                    .session_mut(member)
                    .unwrap();
                owner.set_current_key(Some(old_links[2]));
                let history = if current_index == Some(8) {
                    vec![old_links[0]]
                } else {
                    vec![old_links[2], old_links[0]]
                };
                session::last_windows_mut(owner).extend(&history);
                for link in history {
                    win_link::mark_visited(
                        registry
                            .winlink_mut(link)
                            .unwrap(),
                    );
                }
                for (link, alerts) in source_links
                    .into_iter()
                    .zip([WinLinkFlags::BELL, WinLinkFlags::ACTIVITY])
                {
                    let link = registry
                        .winlink_mut(link)
                        .unwrap();
                    win_link::add_alerts(link, alerts);
                    win_link::mark_visited(link);
                }
            });
            let group = SessionGroups::new(mux).ensure(b"sync-order");
            add(server, group, source);
            add(server, group, member);
            // Membership notifications require a current link; exercise the empty selection only during sync.
            mux.with_registry_mut(|registry| {
                let owner = registry
                    .session_mut(member)
                    .unwrap();
                owner.set_current_key(current_index.and_then(|index| owner.winlink_at_index(index)));
            });
            let observations = Rc::new(RefCell::new(Vec::new()));
            for name in [b"session-window-changed".as_slice(), b"window-linked", b"window-unlinked"] {
                let observations = Rc::clone(&observations);
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    name,
                    probe::sink(move |event| {
                        let mux = event
                            .server()
                            .mux();
                        mux.with_registry_mut(|registry| {
                            let owner = registry
                                .session(member)
                                .unwrap();
                            let state = owner
                                .winlink_keys()
                                .map(|key| {
                                    let link = registry
                                        .winlink(key)
                                        .unwrap();
                                    (link.index(), link.flags())
                                })
                                .collect::<Vec<_>>();
                            observations
                                .borrow_mut()
                                .push((name, state));
                            if name == b"window-linked" {
                                let new_link = owner
                                    .winlink_keys()
                                    .last()
                                    .unwrap();
                                assert_eq!(
                                    registry
                                        .winlink(new_link)
                                        .unwrap()
                                        .flags(),
                                    WinLinkFlags::empty()
                                );
                                for old_link in old_links {
                                    let old = registry
                                        .winlink(old_link)
                                        .unwrap();
                                    let window = old
                                        .window_key()
                                        .unwrap();
                                    let window = registry
                                        .window(window)
                                        .unwrap();
                                    assert!(
                                        window
                                            .winlink_keys()
                                            .any(|key| key == old_link)
                                    );
                                }
                                // The copy must sample source flags after this re-entrant notification.
                                win_link::add_alerts(
                                    registry
                                        .winlink_mut(source_links[0])
                                        .unwrap(),
                                    WinLinkFlags::SILENCE,
                                );
                            } else if name == b"window-unlinked" {
                                assert_eq!(owner.current_key(), owner.winlink_at_index(8));
                                let expected = if current_index.is_none() {
                                    vec![
                                        owner
                                            .winlink_at_index(8)
                                            .unwrap(),
                                        owner
                                            .winlink_at_index(2)
                                            .unwrap(),
                                    ]
                                } else {
                                    vec![
                                        owner
                                            .winlink_at_index(2)
                                            .unwrap(),
                                    ]
                                };
                                assert_eq!(owner.last_windows(), &expected);
                            } else {
                                assert_eq!(owner.current_key(), Some(old_links[2]));
                                assert_eq!(owner.last_windows(), &[old_links[1], old_links[0]]);
                            }
                        });
                    }),
                );
            }

            synchronize_to(server, member);

            let observed = observations.borrow();
            let names = observed
                .iter()
                .map(|entry| entry.0)
                .collect::<Vec<_>>();
            let mut expected = Vec::new();
            if current_index == Some(5) {
                expected.push(b"session-window-changed".as_slice());
            }
            expected.extend([
                b"window-linked".as_slice(),
                b"window-linked",
                b"window-unlinked",
                b"window-unlinked",
            ]);
            assert_eq!(names, expected, "current index {current_index:?}");
            let start = usize::from(current_index == Some(5));
            assert_eq!(observed[start].1, [(2, WinLinkFlags::empty())]);
            assert_eq!(
                observed[start + 1].1,
                [(2, WinLinkFlags::BELL | WinLinkFlags::SILENCE), (8, WinLinkFlags::empty())]
            );
            mux.with_registry(|registry| {
                let owner = registry
                    .session(member)
                    .unwrap();
                let first = owner
                    .winlink_at_index(2)
                    .unwrap();
                let second = owner
                    .winlink_at_index(8)
                    .unwrap();
                assert_eq!(owner.current_key(), Some(second));
                assert_eq!(
                    registry
                        .winlink(first)
                        .unwrap()
                        .flags(),
                    WinLinkFlags::BELL | WinLinkFlags::SILENCE | WinLinkFlags::VISITED
                );
                let visited = if current_index.is_none() {
                    WinLinkFlags::VISITED
                } else {
                    WinLinkFlags::empty()
                };
                assert_eq!(
                    registry
                        .winlink(second)
                        .unwrap()
                        .flags(),
                    WinLinkFlags::ACTIVITY | visited
                );
                let shared = registry
                    .window(shared)
                    .unwrap();
                assert_eq!(
                    shared
                        .winlink_keys()
                        .collect::<Vec<_>>(),
                    [source_links[0], first]
                );
            });
            let count = observed.len();
            drop(observed);
            mux.with_registry_mut(|registry| {
                let source = registry
                    .session_mut(source)
                    .unwrap();
                source
                    .windows_mut()
                    .clear();
            });
            synchronize_to(server, member);
            assert_eq!(
                observations
                    .borrow()
                    .len(),
                count,
                "empty sources must have no effects"
            );
        }
    }
}
