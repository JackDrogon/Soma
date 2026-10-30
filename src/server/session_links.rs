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
    use crate::config::options::OptionDef;
    use crate::events::Events;
    use crate::kernel::error::Message;
    use crate::mux::test_support::{model_registry, quiet_window, session_init, win_link};
    use crate::mux::window::WinLinkFlags;
    use crate::server::test_support::{self as S, probe};

    /// The final link still owns readable storage during both unlink and close delivery.
    #[test]
    fn last_link_notifies_before_window_destruction() {
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let survivor = attach(server, session, quiet_window(server.mux()), 0).unwrap();
        let window = quiet_window(server.mux());
        let link = attach(server, session, window, 1).unwrap();
        set_current(server, session, Some(survivor));
        let observations = Rc::new(RefCell::new(Vec::new()));
        for name in [b"window-unlinked".as_slice(), b"window-closed"] {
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
            server
                .mux()
                .with_registry(|registry| {
                    registry
                        .window_storage(window)
                        .is_none()
                })
        );
    }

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

    /// Given an occupied index, when attaching again, then the error and original link stay unchanged.
    #[test]
    fn occupied_index_keeps_link() {
        // Given
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let window = quiet_window(server.mux());
        let original = attach(server, session, window, 3).unwrap();

        // When
        let error = attach(server, session, window, 3).unwrap_err();

        // Then
        assert_eq!(Message::message(&error), b"index in use: 3");
        server
            .mux()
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
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());

        // When
        set_current(server, session, None);
        select(server, session, 99);
        next(server, session, false);
        previous(server, session, false);
        last(server, session);

        // Then
        server
            .mux()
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
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let link = attach(server, session, quiet_window(server.mux()), 3).unwrap();
        set_current(server, session, Some(link));
        server
            .mux()
            .with_registry_mut(|registry| {
                win_link::add_alerts(
                    registry
                        .winlink_mut(link)
                        .unwrap(),
                    WinLinkFlags::ALERTS,
                );
            });

        // When
        set_current(server, session, Some(link));
        select(server, session, 3);
        next(server, session, false);
        previous(server, session, false);
        set_current(server, session, None);

        // Then
        server
            .mux()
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
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let session = crate::server::session_lifecycle::create_session(server, session_init());
        let links = [2, 5, 9].map(|index| attach(server, session, quiet_window(server.mux()), index).unwrap());
        assert_eq!(last(server, session), WindowSelection::Missing, "empty history must fail");
        assert_eq!(select(server, session, 99), WindowSelection::Missing, "missing index must fail");

        // When / Then
        assert_eq!(select(server, session, 9), WindowSelection::Changed);
        assert_eq!(select(server, session, 9), WindowSelection::Unchanged);
        assert_eq!(next(server, session, true), WindowSelection::Missing);
        server
            .mux()
            .with_registry_mut(|registry| {
                win_link::add_alerts(
                    registry
                        .winlink_mut(links[1])
                        .unwrap(),
                    WinLinkFlags::ALERTS,
                )
            });
        assert_eq!(next(server, session, true), WindowSelection::Changed);
        assert_eq!(last(server, session), WindowSelection::Changed);
        assert_eq!(next(server, session, false), WindowSelection::Changed);
        assert_eq!(previous(server, session, false), WindowSelection::Changed);
        server
            .mux()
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
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let source = crate::server::session_lifecycle::create_session(server, session_init());
        let member = crate::server::session_lifecycle::create_session(server, session_init());
        let links = [1, 2, 3].map(|index| attach(server, source, quiet_window(server.mux()), index).unwrap());
        attach(server, member, quiet_window(server.mux()), 1).unwrap();
        for (session, index) in [(source, 2), (source, 3), (member, 1)] {
            select(server, session, index);
        }
        server
            .mux()
            .with_registry_mut(|registry| {
                win_link::add_alerts(
                    registry
                        .winlink_mut(links[2])
                        .unwrap(),
                    WinLinkFlags::BELL,
                );
            });
        let group = SessionGroups::new(server.mux()).ensure(b"detach-order");
        session_groups::add(server, group, source);
        session_groups::add(server, group, member);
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
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let mut init = session_init();
        init.name = Some(b"destroyed");
        let server = fixture.borrow();
        let session = crate::server::session_lifecycle::create_session(server, init);
        for index in [1, 2] {
            attach(server, session, quiet_window(server.mux()), index).unwrap();
            select(server, session, index);
        }
        let group = SessionGroups::new(server.mux()).ensure(b"destroy-order");
        session_groups::add(server, group, session);
        let observations = Rc::new(RefCell::new(Vec::new()));
        for name in [b"session-closed".as_slice(), b"session-removed-from-group", b"window-unlinked"] {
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
        server
            .mux()
            .with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                assert!(
                    owner
                        .windows()
                        .is_empty()
                );
                assert_eq!(model_registry::session_pins(registry, session), Some(0));
            });
    }

    #[test]
    fn destroy_without_a_current_link_keeps_the_existing_early_return() {
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let key = crate::server::session_lifecycle::create_session(server, session_init());
        destroy(server, key, true, "test");
        destroy(server, key, false, "test");
        server
            .mux()
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .unwrap();
                assert_eq!(registry.session_key_by_name(session.name()), Some(key));
                assert_eq!(model_registry::session_pins(registry, key), Some(1));
            });
    }

    mod window_contracts {
        use crate::events::Events;
        use crate::mux::test_support::{quiet_window, session, session_init, win_link};
        use crate::mux::window::WinLinkFlags;
        use crate::server::session_links;
        use crate::server::test_support::{self as S, probe};

        /// Renumbering preserves shared ownership, the marked target and MRU order without publishing events.
        #[test]
        fn renumbering_remaps_mark_history_and_shared_links_without_notifications() {
            use std::cell::Cell;
            use std::rc::Rc;

            let fixture = S::ServerFixture::new();
            let session = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());
            let peer = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());
            let mux = fixture
                .borrow()
                .mux();
            let windows = [quiet_window(mux), quiet_window(mux), quiet_window(mux)];
            let links = [(3, windows[0]), (8, windows[1]), (11, windows[0]), (19, windows[2])]
                .map(|(index, window)| session_links::attach(fixture.borrow(), session, window, index).unwrap());
            let peer_link = session_links::attach(fixture.borrow(), peer, windows[0], 7).unwrap();
            let alerts =
                [WinLinkFlags::BELL, WinLinkFlags::ACTIVITY, WinLinkFlags::SILENCE, WinLinkFlags::ALERTS];
            mux.with_registry_mut(|registry| {
                let owner = registry
                    .session_mut(session)
                    .unwrap();
                owner
                    .options_mut()
                    .set_number(b"base-index", 1);
                owner.set_current_key(Some(links[2]));
                session::last_windows_mut(owner).extend([links[3], links[1], links[0]]);
                for (link, flags) in links
                    .into_iter()
                    .zip(alerts)
                {
                    win_link::add_alerts(
                        registry
                            .winlink_mut(link)
                            .unwrap(),
                        flags,
                    );
                }
                for link in [links[3], links[1], links[0]] {
                    win_link::mark_visited(
                        registry
                            .winlink_mut(link)
                            .unwrap(),
                    );
                }
            });
            mux.mux()
                .set_marked(Some(session), Some(links[1]), None);
            let mark = mux
                .mux()
                .marked()
                .snapshot();
            let usages = mux.with_registry(|registry| windows.map(|window| registry.window_usage(window)));
            let notifications = Rc::new(Cell::new(0));
            for name in
                [b"window-linked".as_slice(), b"window-unlinked", b"session-window-changed", b"window-closed"]
            {
                let notifications = Rc::clone(&notifications);
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(name, probe::sink(move |_| notifications.set(notifications.get() + 1)));
            }

            session_links::renumber_windows(fixture.borrow(), session);

            mux.with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                let replacements = [1, 2, 3, 4].map(|index| {
                    owner
                        .winlink_at_index(index)
                        .unwrap()
                });
                assert_eq!(
                    owner
                        .windows()
                        .len(),
                    4
                );
                assert_eq!(owner.current_key(), Some(replacements[2]));
                assert_eq!(owner.last_windows(), &[replacements[3], replacements[1], replacements[0]]);
                for (position, replacement) in replacements
                    .into_iter()
                    .enumerate()
                {
                    let link = registry
                        .winlink(replacement)
                        .unwrap();
                    let visited = if position == 2 {
                        WinLinkFlags::empty()
                    } else {
                        WinLinkFlags::VISITED
                    };
                    assert_eq!(link.flags(), alerts[position] | visited);
                    assert_eq!(link.window_key(), Some(windows[[0, 1, 0, 2][position]]));
                    assert!(!links.contains(&replacement));
                }
                for link in links {
                    let old = registry
                        .winlink(link)
                        .unwrap();
                    assert!(
                        !old.flags()
                            .contains(WinLinkFlags::VISITED)
                    );
                }
                assert_eq!(usages, windows.map(|window| registry.window_usage(window)));
                let shared = registry
                    .window(windows[0])
                    .unwrap();
                assert_eq!(
                    shared
                        .winlink_keys()
                        .collect::<Vec<_>>(),
                    [peer_link, replacements[0], replacements[2]]
                );
                assert_eq!(
                    mux.mux()
                        .marked()
                        .snapshot(),
                    crate::kernel::target::ResolvedTarget {
                        winlink: Some(replacements[1]),
                        ..mark
                    }
                );
            });
            assert_eq!(notifications.get(), 0);
        }

        #[test]
        fn renumbering_at_the_index_limit_keeps_overfull_maps_and_fills_the_last_slot() {
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            let focus = crate::config::options::OptionDef::find(b"focus-events").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(focus, None);
            let session = crate::server::session_lifecycle::create_session(fixture.borrow(), session_init());
            let first = session_links::attach(fixture.borrow(), session, quiet_window(mux), 3).unwrap();
            let second = session_links::attach(fixture.borrow(), session, quiet_window(mux), 8).unwrap();
            mux.with_registry_mut(|registry| {
                let owner = registry
                    .session_mut(session)
                    .unwrap();
                owner.set_current_key(Some(second));
                session::last_windows_mut(owner).push(first);
                owner
                    .options_mut()
                    .set_number(b"base-index", i32::MAX.into());
                win_link::mark_visited(
                    registry
                        .winlink_mut(first)
                        .unwrap(),
                );
            });

            session_links::renumber_windows(fixture.borrow(), session);

            mux.with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                assert_eq!(owner.winlink_at_index(3), Some(first));
                assert_eq!(owner.winlink_at_index(8), Some(second));
                assert_eq!(owner.current_key(), Some(second));
                assert_eq!(owner.last_windows(), &[first]);
            });
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .options_mut()
                    .set_number(b"base-index", (i32::MAX - 1).into());
            });

            session_links::renumber_windows(fixture.borrow(), session);

            mux.with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                let first = owner
                    .winlink_at_index(i32::MAX - 1)
                    .unwrap();
                let second = owner
                    .winlink_at_index(i32::MAX)
                    .unwrap();
                assert_eq!(
                    owner
                        .windows()
                        .len(),
                    2
                );
                assert_eq!(owner.current_key(), Some(second));
                assert_eq!(owner.last_windows(), &[first]);
                assert!(
                    registry
                        .winlink(first)
                        .unwrap()
                        .flags()
                        .contains(WinLinkFlags::VISITED)
                );
            });
        }
    }

    mod alerts {
        use crate::mux::test_support::{linked_window, register_session, win_link};
        use crate::mux::window::WinLinkFlags;
        use crate::server::test_support as S;

        /// Given alerts and a visit, when renumbered, then only alerts transfer to the replacement.
        #[test]
        fn renumbering_copies_only_alert_bits() {
            // Given
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let options = mux
                .globals()
                .global_session_options();
            options
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"base-index").unwrap(), None);
            let session = register_session(mux, 0, b"alerts", 0);
            let link = linked_window(mux, session, 3);
            mux.with_registry_mut(|registry| {
                let link = registry
                    .winlink_mut(link)
                    .unwrap();
                win_link::add_alerts(link, WinLinkFlags::ALERTS);
                win_link::mark_visited(link);
            });

            // When
            crate::server::session_links::renumber_windows(fixture.borrow(), session);

            // Then
            mux.with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                let replacement = owner
                    .winlink_keys()
                    .next()
                    .unwrap();
                assert_ne!(replacement, link, "renumbering replaces the link");
                let flags = registry
                    .winlink(replacement)
                    .unwrap()
                    .flags();
                assert_eq!(flags, WinLinkFlags::ALERTS, "visits must not transfer: {flags:?}");
            });
        }
    }

    mod notifications {
        use crate::control::ControlClients;
        use crate::control::test_support as C;
        use crate::events::Events;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
        use crate::mux::test_support::{model_registry, register_session, win_link, win_links_mut, window};
        use crate::server::ServerBorrow;
        use crate::server::test_support as S;
        use crate::server::test_support::control::replies;

        /// A client whose notifications stay observable in its ordinary reply queue.
        fn client(fixture: &S::ServerFixture, flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
            let key = fixture
                .ui()
                .client_with(b"client-\xff", flags, session);
            C::install_queued(
                fixture
                    .borrow()
                    .control(),
                key,
            );
            key
        }

        /// A linked one-pane window built with production registry membership operations.
        fn linked_pane(server: ServerBorrow<'_>, session: SessionKey) -> (WindowKey, PaneKey) {
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let pane = crate::ui::test_support::pane(
                server.ui(),
                Size {
                    width: 10,
                    height: 5,
                },
            );
            let window = server
                .mux()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    let link = win_links_mut::new(registry)
                        .add_winlink(session, 0)
                        .unwrap();
                    win_link::link_window(
                        registry
                            .winlink_mut(link)
                            .unwrap(),
                        window,
                    );
                    window::add_winlink_key(
                        registry
                            .window_mut(window)
                            .unwrap(),
                        link,
                    );
                    model_registry::retain_window_link(registry, window).unwrap();
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    window
                });
            (window, pane)
        }

        mod object_notifications {
            use super::{
                ClientFlags, ControlClients, Events, S, client, linked_pane, register_session, replies,
            };
            use crate::server::test_support::probe;

            /// C session.c:503–524 and control-notify.c:297–315 report each winlink just made current.
            #[test]
            fn session_window_notifications_report_each_selected_window_before_dynamic_sinks() {
                use crate::mux::session::WindowSelection;
                use std::cell::Cell;
                use std::rc::Rc;

                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    44,
                    b"other",
                    3,
                );
                linked_pane(fixture.borrow(), session);
                let (next_window, _) = linked_pane(fixture.borrow(), other);
                let next_link =
                    crate::server::session_links::attach(fixture.borrow(), session, next_window, 1).unwrap();
                let old_link = fixture
                    .borrow()
                    .mux()
                    .with_registry(|registry| {
                        let session = registry
                            .session(session)
                            .unwrap();
                        session
                            .current_key()
                            .unwrap()
                    });
                let observer = client(&fixture, ClientFlags::CONTROL, Some(session));
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .build_hooks();
                let expected =
                    [b"%session-window-changed $43 @1".to_vec(), b"%session-window-changed $43 @0".to_vec()];
                let delivered = Rc::new(Cell::new(0));
                let seen = Rc::clone(&delivered);
                let expected_at_sink = expected.clone();
                // C fires synchronously after setting curw, with control first: no earlier sink can change it.
                // Capturing each selected window also prevents buffered notices from all reporting the final one.
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    b"session-window-changed",
                    probe::sink(move |context| {
                        let server = context.server();
                        let count = seen.get() + 1;
                        assert_eq!(
                            crate::control::test_support::reply_lines(
                                server.clients(),
                                server
                                    .control()
                                    .store(),
                                observer
                            ),
                            expected_at_sink[..count]
                        );
                        seen.set(count);
                    }),
                );

                assert_eq!(
                    crate::server::session_links::set_current(fixture.borrow(), session, Some(next_link)),
                    WindowSelection::Changed
                );
                assert_eq!(replies(fixture.borrow(), observer), expected[..1]);
                assert_eq!(
                    crate::server::session_links::set_current(fixture.borrow(), session, Some(old_link)),
                    WindowSelection::Changed
                );
                assert_eq!(replies(fixture.borrow(), observer), expected);
                assert_eq!(delivered.get(), 2);
            }
        }
    }
}
