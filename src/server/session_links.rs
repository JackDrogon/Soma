use super::ServerBorrow;
use crate::config::options::OptionOwner;
use crate::events::payload::window_notifications::{
    prepare_session_closed, prepare_session_window_changed, prepare_session_window_linked,
    prepare_session_window_unlinked,
};
use crate::kernel::error::Result;
use crate::kernel::model_key::{SessionKey, WinLinkKey, WindowKey};
use crate::mux::session::Sessions;
use crate::mux::session::{SessionRecords, WindowSelection};
use crate::mux::window::{CurrentLinkChange, Windows};
use crate::server::session_groups;

/// Links a live window into a registered session, retaining shared window ownership.
/// Port of `session_attach()`; negative indexes encode a next-free search. Returns
/// `WinLinkIndexInUse` if no link can be allocated. Fires `window-linked` after
/// committing the relationship and before synchronizing the session group.
pub fn attach(
    server: ServerBorrow<'_>,
    session: SessionKey,
    window: WindowKey,
    index: i32,
) -> Result<WinLinkKey> {
    let mux = server.mux();
    let link = Sessions::new(mux).link_window(session, window, index)?;
    crate::server::event_dispatch::fire(server, prepare_session_window_linked(mux, link));
    session_groups::synchronize_from(server, session);
    Ok(link)
}

/// Unlinks a session window, or returns true without unlinking its only window.
/// The caller must destroy the session when this returns true.
/// Port of `session_detach()`; both keys must be live and the link must belong to the session.
pub(crate) fn detach(server: ServerBorrow<'_>, session: SessionKey, link: WinLinkKey) -> bool {
    let mux = server.mux();
    // Step 1: an only window stays linked; the caller destroys the whole session instead.
    let (only_window, is_current) = mux.with_registry(|registry| {
        let owner = registry
            .session(session)
            .expect("link owner disappeared");
        let only_window = owner
            .windows()
            .len()
            == 1
            && owner
                .winlink_keys()
                .next()
                == Some(link);
        (only_window, owner.current_key() == Some(link))
    });
    if only_window {
        return true;
    }

    // Step 2: move a current selection off the link: history first, then previous, then next.
    if is_current
        && last(server, session) != WindowSelection::Changed
        && previous(server, session, false) != WindowSelection::Changed
    {
        next(server, session, false);
    }

    // Step 3: clear alerts and announce the unlink while history and the link still exist.
    let sessions = Sessions::new(mux);
    sessions.clear_link_alerts(link);
    crate::server::event_dispatch::fire(server, prepare_session_window_unlinked(mux, link));
    sessions.remove_history(session, link);
    crate::server::window_lifecycle::remove_link(server, link, None);

    // Step 4: group members follow the shrunken map.
    session_groups::synchronize_from(server, session);
    false
}

/// Detaches session relationships and releases its initial pin; storage is reclaimed later.
/// Port of `session_destroy()`; requires registered storage and ignores a session
/// already lacking a current link. Removes deadlines and public indexes before the
/// optional close event, then removes group membership, history, and each window link
/// (notifying before removal). Shared windows retain their other links and pins.
pub fn destroy(server: ServerBorrow<'_>, session: SessionKey, notify: bool, source: &'static str) {
    let mux = server.mux();
    let sessions = Sessions::new(mux);
    if !sessions.retire(session, source) {
        return;
    }
    if notify {
        crate::server::event_dispatch::fire(server, prepare_session_closed(mux, session));
    }
    session_groups::remove(server, session);
    sessions.clear_history(session);
    while let Some(link) = mux.with_registry(|registry| {
        registry
            .session(session)
            .expect("destroyed session disappeared")
            .winlink_keys()
            .next()
    }) {
        crate::server::event_dispatch::fire(server, prepare_session_window_unlinked(mux, link));
        crate::server::window_lifecycle::remove_link(server, link, None);
    }
    sessions.unpin(session, b"session_destroy");
}

/// Selects the next window by index, wrapping and optionally filtering to alert links.
/// Port of `session_next()`; no match is missing, while wrapping to the current
/// link is unchanged. A changed selection performs the `set_current` effects.
pub fn next(server: ServerBorrow<'_>, session: SessionKey, alerts_only: bool) -> WindowSelection {
    let link = server
        .mux()
        .with_registry(|registry| SessionRecords::new(registry).adjacent_winlink(session, true, alerts_only));
    set_current(server, session, link)
}

/// Selects the previous window by index, wrapping and optionally filtering to alert links.
/// Port of `session_previous()`; no match is missing, while the current link is
/// unchanged. A changed selection performs the `set_current` effects.
pub fn previous(server: ServerBorrow<'_>, session: SessionKey, alerts_only: bool) -> WindowSelection {
    let link = server
        .mux()
        .with_registry(|registry| SessionRecords::new(registry).adjacent_winlink(session, false, alerts_only));
    set_current(server, session, link)
}

/// Selects a registered session's window at an exact index without creating links.
/// Port of `session_select()`; absent indexes are missing, and selecting the
/// current link is unchanged. Only changed selections perform focus/event effects.
pub fn select(server: ServerBorrow<'_>, session: SessionKey, index: i32) -> WindowSelection {
    let link = server
        .mux()
        .with_registry(|registry| {
            registry
                .session(session)
                .expect("selected session disappeared")
                .winlink_at_index(index)
        });
    set_current(server, session, link)
}

/// Selects the most recently used link through the normal selection side effects.
/// Port of `session_last()`; missing session/history/link is missing, and a history
/// head already selected is unchanged.
pub fn last(server: ServerBorrow<'_>, session: SessionKey) -> WindowSelection {
    let link = server
        .mux()
        .with_registry(|registry| {
            SessionRecords::new(registry)
                .last_link(session)
                .and_then(|link| link.key())
        });
    set_current(server, session, link)
}

/// Commits selection and MRU history before any focus or notification callbacks.
/// Port of `session_set_current()`; the session must be registered and a supplied link
/// must belong to it. `None` is missing, and the current link is unchanged. On change,
/// updates old/new focus, clears link alerts, updates activity and offsets, then fires
/// `session-window-changed`.
pub fn set_current(server: ServerBorrow<'_>, session: SessionKey, link: Option<WinLinkKey>) -> WindowSelection {
    let mux = server.mux();
    // Step 1: commit the selection; missing and unchanged selections have no effects.
    let previous = match Sessions::new(mux).commit_current(session, link) {
        CurrentLinkChange::Missing => return WindowSelection::Missing,
        CurrentLinkChange::Unchanged => return WindowSelection::Unchanged,
        CurrentLinkChange::Changed(previous) => previous,
    };
    let link = link.expect("changed selection has no link");

    // Step 2: move focus from the previous window, then refresh the new link's flags, activity and offset.
    let (focus_window, previous_window) = mux.with_registry(|registry| {
        let window = registry
            .winlink(link)
            .expect("selected link disappeared")
            .window_key();
        let previous = previous.map(|key| {
            registry
                .winlink(key)
                .expect("previous link disappeared")
                .window_key()
        });
        (window, previous)
    });
    let focus_events = server
        .formats()
        .options(OptionOwner::Global)
        .number(b"focus-events")
        != 0;
    let windows = Windows::new(mux);
    if focus_events {
        if let Some(previous) = previous_window {
            crate::server::pane_focus::update_window_focus(server, previous);
        }
        crate::server::pane_focus::update_window_focus(server, focus_window);
    }
    let mut fx = crate::mux::MuxEffects::new();
    windows.clear_link_flags(link, &mut fx);
    crate::server::mux_effects::flush(server, &mut fx);
    let window = mux.with_registry(|registry| {
        registry
            .winlink(link)
            .expect("selected link disappeared")
            .window_key()
            .expect("activity window key")
    });
    windows.update_activity(window);
    crate::server::terminal_viewport::update_window(server, window);

    // Step 3: announce the committed change.
    fire_window_changed(server, session, link, previous);
    WindowSelection::Changed
}

/// Fires `session-window-changed` for the committed link, targeting it as found now.
/// Port of `session_fire_window_changed()`.
fn fire_window_changed(
    server: ServerBorrow<'_>,
    session: SessionKey,
    link: WinLinkKey,
    previous: Option<WinLinkKey>,
) {
    let mux = server.mux();
    let target = mux.with_registry(|registry| {
        registry
            .targets()
            .winlink_target(link)
    });
    crate::server::event_dispatch::fire(
        server,
        prepare_session_window_changed(mux, session, target, link, previous),
    );
}

/// Rebuilds consecutive indexes while retaining all replacements before releasing any old link.
/// Port of `session_renumber_windows()`; history, mark and selection repair precede old-link release.
pub fn renumber_windows(server: ServerBorrow<'_>, session: SessionKey) {
    let mux = server.mux();
    // Step 1: leave overfull maps untouched at the configured base index.
    let new_index = server
        .formats()
        .options(OptionOwner::Session(session))
        .number(b"base-index") as i32;
    let count = mux.with_registry(|registry| {
        let owner = registry
            .session(session)
            .expect("renumbered session disappeared");
        owner
            .windows()
            .len()
    });
    let available = i32::MAX as usize - new_index as usize + 1;
    if count > available {
        return;
    }
    // Step 2: replacement references protect every window before the first old link is released.
    let sessions = Sessions::new(mux);
    let mut old_windows = sessions.take_links(session);
    let selection = sessions.replace_renumbered_links(session, new_index, &old_windows);
    // Step 3: repair MRU, mark and selection while both generations of links are readable.
    mux.with_registry_mut(|registry| Sessions::remap_renumbered_history(registry, session));
    sessions.restore_renumbered_selection(session, selection);
    // Step 4: old links leave in index order, without link notifications or group synchronization.
    while let Some(&link) = old_windows
        .values()
        .next()
    {
        crate::server::window_lifecycle::remove_link(server, link, Some(&mut old_windows));
    }
}

#[cfg(test)]
mod tests {
    use crate::mux::session::SessionGroups;
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::app::core::CoreState;
    use crate::app::core::test_support::test_core;
    use crate::config::options::OptionDef;
    use crate::events::{Events, probe};
    use crate::kernel::error::Message;
    use crate::mux::test_support::{quiet_window, session_init};
    use crate::mux::window::WinLinkFlags;

    /// The final link still owns readable storage during both unlink and close delivery.
    #[test]
    fn last_link_notifies_before_window_destruction() {
        let core = test_core();
        enable_focus_events(&core);
        let server = core.server_borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let survivor = attach(server, session, quiet_window(&core), 0).unwrap();
        let window = quiet_window(&core);
        let link = attach(server, session, window, 1).unwrap();
        set_current(server, session, Some(survivor));
        let observations = Rc::new(RefCell::new(Vec::new()));
        for name in [b"window-unlinked".as_slice(), b"window-closed"] {
            let observations = Rc::clone(&observations);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                name,
                probe::sink(move |event| {
                    let mux = event
                        .server()
                        .mux();
                    mux.with_registry(|registry| {
                        let owner = registry
                            .window(window)
                            .unwrap();
                        assert!(!owner.destroyed());
                        assert_eq!(registry.window_key_by_id(owner.id()), Some(window));
                        assert_eq!(
                            registry
                                .window_usage(window)
                                .unwrap()
                                .links,
                            1
                        );
                        assert_eq!(
                            registry
                                .winlink(link)
                                .unwrap()
                                .window_key(),
                            Some(window)
                        );
                    });
                    observations
                        .borrow_mut()
                        .push(name);
                }),
            );
        }
        assert!(!detach(server, session, link));
        assert_eq!(*observations.borrow(), [b"window-unlinked".as_slice(), b"window-closed"]);
        assert!(
            core.mux_borrow()
                .with_registry(|registry| {
                    registry
                        .window_storage(window)
                        .is_none()
                })
        );
    }

    /// Enables the global `focus-events` default so selection reads a defined option.
    fn enable_focus_events(core: &CoreState) {
        let focus = OptionDef::find(b"focus-events").expect("focus-events is a known option");
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(focus, None);
    }

    /// Given an occupied index, when attaching again, then the error and original link stay unchanged.
    #[test]
    fn occupied_index_keeps_link() {
        // Given
        let core = test_core();
        let server = core.server_borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let window = quiet_window(&core);
        let original = attach(server, session, window, 3).unwrap();

        // When
        let error = attach(server, session, window, 3).unwrap_err();

        // Then
        assert_eq!(Message::message(&error), b"index in use: 3");
        core.mux_borrow()
            .with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(3),
                    Some(original)
                );
            });
    }

    /// Given no windows, when selection has no target, then the current link and history stay empty.
    #[test]
    fn missing_targets_leave_selection_and_history_empty() {
        // Given
        let core = test_core();
        let server = core.server_borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());

        // When
        set_current(server, session, None);
        select(server, session, 99);
        next(server, session, false);
        previous(server, session, false);
        last(server, session);

        // Then
        core.mux_borrow()
            .with_registry(|registry| {
                let session = registry
                    .session(session)
                    .unwrap();
                assert_eq!(session.current_key(), None);
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "missing targets must not add history"
                );
            });
    }

    /// Given one current window with alerts, when selected again or cycled, then no alerts or history change.
    #[test]
    fn unchanged_selection_keeps_alerts_and_history() {
        // Given
        let core = test_core();
        enable_focus_events(&core);
        let server = core.server_borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let link = attach(server, session, quiet_window(&core), 3).unwrap();
        set_current(server, session, Some(link));
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .add_alerts(WinLinkFlags::ALERTS);
            });

        // When
        set_current(server, session, Some(link));
        select(server, session, 3);
        next(server, session, false);
        previous(server, session, false);
        set_current(server, session, None);

        // Then
        core.mux_borrow()
            .with_registry(|registry| {
                let session = registry
                    .session(session)
                    .unwrap();
                assert_eq!(session.current_key(), Some(link));
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "unchanged selection must not add history"
                );
                assert_eq!(
                    registry
                        .winlink(link)
                        .unwrap()
                        .flags()
                        & WinLinkFlags::ALERTS,
                    WinLinkFlags::ALERTS
                );
            });
    }

    /// Given three links with one alert, when selecting, wrapping and returning to the last link,
    /// then selection outcomes, alert clearing and history follow the existing session rules.
    #[test]
    fn selection_wraps_clears_alerts_and_keeps_last_history() {
        // Given
        let core = test_core();
        enable_focus_events(&core);
        let server = core.server_borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let links = [2, 5, 9].map(|index| attach(server, session, quiet_window(&core), index).unwrap());
        assert_eq!(last(server, session), WindowSelection::Missing, "empty history must fail");
        assert_eq!(select(server, session, 99), WindowSelection::Missing, "missing index must fail");

        // When / Then
        assert_eq!(select(server, session, 9), WindowSelection::Changed);
        assert_eq!(select(server, session, 9), WindowSelection::Unchanged);
        assert_eq!(next(server, session, true), WindowSelection::Missing);
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .winlink_mut(links[1])
                    .unwrap()
                    .add_alerts(WinLinkFlags::ALERTS)
            });
        assert_eq!(next(server, session, true), WindowSelection::Changed);
        assert_eq!(last(server, session), WindowSelection::Changed);
        assert_eq!(next(server, session, false), WindowSelection::Changed);
        assert_eq!(previous(server, session, false), WindowSelection::Changed);
        core.mux_borrow()
            .with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .current_key(),
                    Some(links[2])
                );
                assert_eq!(
                    registry
                        .winlink(links[1])
                        .unwrap()
                        .flags()
                        & WinLinkFlags::ALERTS,
                    WinLinkFlags::empty()
                );
            });
    }

    /// Detaching the current link moves selection first, then clears its alerts, announces the unlink while
    /// history and the link remain, removes both, and only then synchronizes the group.
    #[test]
    fn detach_orders_selection_alert_clear_unlink_removal_and_group_sync() {
        // Given
        let core = test_core();
        enable_focus_events(&core);
        let server = core.server_borrow();
        let source = crate::server::session_lifecycle::create_session(server, session_init());
        let member = crate::server::session_lifecycle::create_session(server, session_init());
        let links = [1, 2, 3].map(|index| attach(server, source, quiet_window(&core), index).unwrap());
        attach(server, member, quiet_window(&core), 1).unwrap();
        for (session, index) in [(source, 2), (source, 3), (member, 1)] {
            select(server, session, index);
        }
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .winlink_mut(links[2])
                    .unwrap()
                    .add_alerts(WinLinkFlags::BELL);
            });
        let group = SessionGroups::new(core.mux_borrow()).ensure(b"detach-order");
        session_groups::add(server, group, source);
        session_groups::add(server, group, member);
        let observations = Rc::new(RefCell::new(Vec::new()));
        for name in [b"session-window-changed".as_slice(), b"window-linked", b"window-unlinked"] {
            let observations = Rc::clone(&observations);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                name,
                probe::sink(move |event| {
                    let mux = event
                        .server()
                        .mux();
                    let state = mux.with_registry(|registry| {
                        let owner = registry
                            .session(source)
                            .unwrap();
                        let alerts = registry
                            .winlink(links[2])
                            .map(|link| link.flags() & WinLinkFlags::ALERTS);
                        (
                            owner
                                .winlink_at_index(3)
                                .is_some(),
                            owner
                                .last_windows()
                                .contains(&links[2]),
                            alerts,
                        )
                    });
                    observations
                        .borrow_mut()
                        .push((name, state));
                }),
            );
        }

        // When
        let only_window = detach(server, source, links[2]);

        // Then
        assert!(!only_window);
        let expected: [(&[u8], _); 5] = [
            (b"session-window-changed", (true, true, Some(WinLinkFlags::BELL))),
            (b"window-unlinked", (true, true, Some(WinLinkFlags::empty()))),
            (b"window-linked", (false, false, Some(WinLinkFlags::empty()))),
            (b"window-linked", (false, false, Some(WinLinkFlags::empty()))),
            (b"window-unlinked", (false, false, Some(WinLinkFlags::empty()))),
        ];
        assert_eq!(*observations.borrow(), expected);
    }

    /// Destroying unindexes the session before session-closed, leaves the group before clearing history,
    /// and announces each link while it is still linked.
    #[test]
    fn destroy_orders_close_group_leave_history_clear_and_unlinks() {
        // Given
        let core = test_core();
        enable_focus_events(&core);
        let mut init = session_init();
        init.name = Some(b"destroyed");
        let server = core.server_borrow();
        let session = crate::server::session_lifecycle::create_session(server, init);
        for index in [1, 2] {
            attach(server, session, quiet_window(&core), index).unwrap();
            select(server, session, index);
        }
        let group = SessionGroups::new(core.mux_borrow()).ensure(b"destroy-order");
        session_groups::add(server, group, session);
        let observations = Rc::new(RefCell::new(Vec::new()));
        for name in [b"session-closed".as_slice(), b"session-removed-from-group", b"window-unlinked"] {
            let observations = Rc::clone(&observations);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                name,
                probe::sink(move |event| {
                    let mux = event
                        .server()
                        .mux();
                    let state = mux.with_registry(|registry| {
                        let owner = registry
                            .session(session)
                            .unwrap();
                        (
                            registry
                                .session_key_by_name(b"destroyed")
                                .is_some(),
                            registry
                                .session_records()
                                .group_for(session)
                                .is_some(),
                            owner
                                .last_windows()
                                .len(),
                            owner
                                .windows()
                                .len(),
                        )
                    });
                    observations
                        .borrow_mut()
                        .push((name, state));
                }),
            );
        }

        // When
        destroy(server, session, true, "test");

        // Then
        let expected: [(&[u8], _); 4] = [
            (b"session-closed", (false, true, 1, 2)),
            (b"session-removed-from-group", (false, true, 1, 2)),
            (b"window-unlinked", (false, false, 0, 2)),
            (b"window-unlinked", (false, false, 0, 1)),
        ];
        assert_eq!(*observations.borrow(), expected);
        core.mux_borrow()
            .with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                assert!(
                    owner
                        .windows()
                        .is_empty()
                );
                assert_eq!(registry.session_pins(session), Some(0));
            });
    }

    #[test]
    fn destroy_without_a_current_link_keeps_the_existing_early_return() {
        let core = CoreState::new();
        let server = core.server_borrow();
        let key = crate::server::session_lifecycle::create_session(server, session_init());
        destroy(server, key, true, "test");
        destroy(server, key, false, "test");
        core.mux_borrow()
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .unwrap();
                assert_eq!(registry.session_key_by_name(session.name()), Some(key));
                assert_eq!(registry.session_pins(key), Some(1));
            });
    }
}
