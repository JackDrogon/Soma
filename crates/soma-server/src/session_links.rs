use soma_config::options::option_owner::OptionOwner;
use soma_error::error::Result;
use soma_events::payload::window_notifications::{
    prepare_session_closed, prepare_session_window_changed, prepare_session_window_linked,
    prepare_session_window_unlinked,
};
use soma_id::model_key::{SessionKey, WinLinkKey, WindowKey};
use soma_mux::mux_effects as soma_mux_mux_effects;
use soma_mux::session::session_records::SessionRecords;
use soma_mux::session::sessions::{Sessions, WindowSelection};
use soma_mux::window::links::CurrentLinkChange;
use soma_mux::window::windows::Windows;

use super::server_borrow::ServerBorrow;
use crate::{event_dispatch, mux_effects, pane_focus, session_groups, terminal_viewport, window_lifecycle};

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
    event_dispatch::fire(server, prepare_session_window_linked(mux, link));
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
    event_dispatch::fire(server, prepare_session_window_unlinked(mux, link));
    sessions.remove_history(session, link);
    window_lifecycle::remove_link(server, link, None);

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
        event_dispatch::fire(server, prepare_session_closed(mux, session));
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
        event_dispatch::fire(server, prepare_session_window_unlinked(mux, link));
        window_lifecycle::remove_link(server, link, None);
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
            pane_focus::update_window_focus(server, previous);
        }
        pane_focus::update_window_focus(server, focus_window);
    }
    let mut fx = soma_mux_mux_effects::MuxEffects::new();
    windows.clear_link_flags(link, &mut fx);
    mux_effects::flush(server, &mut fx);
    let window = mux.with_registry(|registry| {
        registry
            .winlink(link)
            .expect("selected link disappeared")
            .window_key()
            .expect("activity window key")
    });
    windows.update_activity(window);
    terminal_viewport::update_window(server, window);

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
    event_dispatch::fire(server, prepare_session_window_changed(mux, session, target, link, previous));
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
        window_lifecycle::remove_link(server, link, Some(&mut old_windows));
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Debug;

    use soma_cell::geometry::Size;
    use soma_config::options::option_def::OptionDef;
    use soma_error::error::Message;
    use soma_events::payload::notification::Notification;
    use soma_id::queue_item::QueueItemId;
    use soma_id::resolved_target::ResolvedTarget;
    use soma_mux::alerts::{ALERT_RULES, Alerts};
    use soma_mux::mux_borrow::MuxBorrow;
    use soma_mux::mux_effects::MuxEffects;
    use soma_mux::session::sessions::SessionInit;
    use soma_mux::window::flags::WinLinkFlags;

    use super::*;
    use crate::event_dispatch::SinkExecutor;
    use crate::test_fixtures as S;

    /// Keeps observer identities in a real queue item's target, rather than a captured callback.
    fn add_observer(server: ServerBorrow<'_>, name: &[u8], target: ResolvedTarget) {
        let (item, _) = S::add_tagged_sink(server, name, b"observer");
        server
            .clients()
            .queue()
            .with_item(item, |item| {
                item.state()
                    .set_current(target)
            });
    }

    fn observer_target(server: ServerBorrow<'_>, item: QueueItemId) -> ResolvedTarget {
        server
            .clients()
            .queue()
            .with_item(item, |item| {
                item.state()
                    .current_target()
            })
    }

    fn snapshot_tag(name: &[u8], state: impl Debug) -> Vec<u8> {
        format!("{} {state:?}", String::from_utf8_lossy(name)).into_bytes()
    }

    fn session_init() -> SessionInit<'static> {
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
        options.set_number(b"status", 2);
        options.set_number(b"status-position", 1);
        options.set_number(b"lock-after-time", 0);
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        }
    }

    fn quiet_window(server: ServerBorrow<'_>) -> WindowKey {
        S::window(server, Size::default())
    }

    fn add_alerts(mux: MuxBorrow<'_>, link: WinLinkKey, flags: WinLinkFlags) {
        let mut effects = MuxEffects::default();
        for rule in &ALERT_RULES {
            if flags.intersects(WinLinkFlags::from(rule.flag())) {
                Alerts::new(mux).step_link(link, rule, &mut effects);
            }
        }
        // Only prepare alert state; scene construction does not deliver the recorded effects.
        let _ = effects
            .drain()
            .count();
    }

    /// The final link still owns readable storage during both unlink and close delivery.
    #[test]
    fn last_link_notifies_before_window_destruction() {
        use crate::session_lifecycle;

        fn observe(server: ServerBorrow<'_>, event: &Notification, item: QueueItemId) {
            let target = observer_target(server, item);
            let window = target
                .window
                .unwrap();
            let link = target
                .winlink
                .unwrap();
            server
                .mux()
                .with_registry(|registry| {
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
            S::record_tag(server, event.name());
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            observe,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let session = session_lifecycle::create_session(server, session_init());
        let survivor = attach(server, session, quiet_window(server), 0).unwrap();
        let window = quiet_window(server);
        let link = attach(server, session, window, 1).unwrap();
        set_current(server, session, Some(survivor));
        for name in [b"window-unlinked".as_slice(), b"window-closed"] {
            add_observer(
                server,
                name,
                ResolvedTarget {
                    window: Some(window),
                    winlink: Some(link),
                    ..ResolvedTarget::EMPTY
                },
            );
        }
        assert!(!detach(server, session, link));
        assert_eq!(S::tags(server), [b"window-unlinked".to_vec(), b"window-closed".to_vec()]);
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
        use crate::session_lifecycle;
        // Given
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let session = session_lifecycle::create_session(server, session_init());
        let window = quiet_window(server);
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
        use crate::session_lifecycle;
        // Given
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let session = session_lifecycle::create_session(server, session_init());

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
        use crate::session_lifecycle;
        // Given
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let session = session_lifecycle::create_session(server, session_init());
        let link = attach(server, session, quiet_window(server), 3).unwrap();
        set_current(server, session, Some(link));
        add_alerts(server.mux(), link, WinLinkFlags::ALERTS);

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
        use crate::session_lifecycle;
        // Given
        let fixture = S::ServerFixture::new();
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let session = session_lifecycle::create_session(server, session_init());
        let links = [2, 5, 9].map(|index| attach(server, session, quiet_window(server), index).unwrap());
        assert_eq!(last(server, session), WindowSelection::Missing, "empty history must fail");
        assert_eq!(select(server, session, 99), WindowSelection::Missing, "missing index must fail");

        // When / Then
        assert_eq!(select(server, session, 9), WindowSelection::Changed);
        assert_eq!(select(server, session, 9), WindowSelection::Unchanged);
        assert_eq!(next(server, session, true), WindowSelection::Missing);
        add_alerts(server.mux(), links[1], WinLinkFlags::ALERTS);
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
        use soma_mux::session::session_groups::SessionGroups;

        use crate::session_lifecycle;

        fn observe(server: ServerBorrow<'_>, event: &Notification, item: QueueItemId) {
            let target = observer_target(server, item);
            let link = target
                .winlink
                .unwrap();
            let state = server
                .mux()
                .with_registry(|registry| {
                    let owner = registry
                        .session(
                            target
                                .session
                                .unwrap(),
                        )
                        .unwrap();
                    let alerts = registry
                        .winlink(link)
                        .map(|link| link.flags() & WinLinkFlags::ALERTS);
                    (
                        owner
                            .winlink_at_index(3)
                            .is_some(),
                        owner
                            .last_windows()
                            .contains(&link),
                        alerts,
                    )
                });
            S::record_tag(server, &snapshot_tag(event.name(), state));
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            observe,
        );
        // Given
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        enable_focus_events(fixture.borrow());
        let server = fixture.borrow();
        let source = session_lifecycle::create_session(server, session_init());
        let member = session_lifecycle::create_session(server, session_init());
        let links = [1, 2, 3].map(|index| attach(server, source, quiet_window(server), index).unwrap());
        attach(server, member, quiet_window(server), 1).unwrap();
        for (session, index) in [(source, 2), (source, 3), (member, 1)] {
            select(server, session, index);
        }
        add_alerts(server.mux(), links[2], WinLinkFlags::BELL);
        let group = SessionGroups::new(server.mux()).ensure(b"detach-order");
        session_groups::add(server, group, source);
        session_groups::add(server, group, member);
        for name in [b"session-window-changed".as_slice(), b"window-linked", b"window-unlinked"] {
            add_observer(
                server,
                name,
                ResolvedTarget {
                    session: Some(source),
                    winlink: Some(links[2]),
                    ..ResolvedTarget::EMPTY
                },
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
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, state)| snapshot_tag(name, state))
            .collect();
        assert_eq!(S::tags(server), expected);
    }

    /// Destroying unindexes the session before session-closed, leaves the group before clearing history,
    /// and announces each link while it is still linked.
    #[test]
    fn destroy_orders_close_group_leave_history_clear_and_unlinks() {
        use soma_mux::session::session_groups::SessionGroups;

        use crate::session_lifecycle;

        fn observe(server: ServerBorrow<'_>, event: &Notification, item: QueueItemId) {
            let session = observer_target(server, item)
                .session
                .unwrap();
            let state = server
                .mux()
                .with_registry(|registry| {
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
            S::record_tag(server, &snapshot_tag(event.name(), state));
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            observe,
        );
        // Given
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        enable_focus_events(fixture.borrow());
        let mut init = session_init();
        init.name = Some(b"destroyed");
        let server = fixture.borrow();
        let session = session_lifecycle::create_session(server, init);
        for index in [1, 2] {
            attach(server, session, quiet_window(server), index).unwrap();
            select(server, session, index);
        }
        let group = SessionGroups::new(server.mux()).ensure(b"destroy-order");
        session_groups::add(server, group, session);
        for name in [b"session-closed".as_slice(), b"session-removed-from-group", b"window-unlinked"] {
            add_observer(
                server,
                name,
                ResolvedTarget {
                    session: Some(session),
                    ..ResolvedTarget::EMPTY
                },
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
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, state)| snapshot_tag(name, state))
            .collect();
        assert_eq!(S::tags(server), expected);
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
            });
        assert!(
            Sessions::new(server.mux())
                .take_reclaimable_session(session)
                .is_some(),
            "destroy must release the final session pin"
        );
    }

    #[test]
    fn destroy_without_a_current_link_keeps_the_existing_early_return() {
        use crate::session_lifecycle;
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        let key = session_lifecycle::create_session(server, session_init());
        destroy(server, key, true, "test");
        destroy(server, key, false, "test");
        server
            .mux()
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .unwrap();
                assert_eq!(registry.session_key_by_name(session.name()), Some(key));
            });
        let sessions = Sessions::new(server.mux());
        assert!(
            sessions
                .take_reclaimable_session(key)
                .is_none()
        );
        sessions.unpin(key, b"test");
        assert!(
            sessions
                .take_reclaimable_session(key)
                .is_some()
        );
    }

    mod window_contracts {
        use soma_mux::session::sessions::Sessions;
        use soma_mux::window::flags::WinLinkFlags;

        use super::{quiet_window, session_init};
        use crate::{session_links, test_fixtures as S};

        /// Renumbering preserves shared ownership, the marked target and MRU order without publishing events.
        #[test]
        fn renumbering_remaps_mark_history_and_shared_links_without_notifications() {
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_id::resolved_target::ResolvedTarget;

            use super::add_alerts;
            use crate::event_dispatch::{self, SinkExecutor};
            use crate::server_borrow::ServerBorrow;
            use crate::session_lifecycle;

            fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                S::record_tag(server, notification.name());
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let session = session_lifecycle::create_session(fixture.borrow(), session_init());
            let peer = session_lifecycle::create_session(fixture.borrow(), session_init());
            let mux = fixture
                .borrow()
                .mux();
            let windows = [(); 3].map(|()| quiet_window(fixture.borrow()));
            let links = [(3, windows[0]), (8, windows[1]), (11, windows[0]), (19, windows[2])]
                .map(|(index, window)| session_links::attach(fixture.borrow(), session, window, index).unwrap());
            let peer_link = session_links::attach(fixture.borrow(), peer, windows[0], 7).unwrap();
            let alerts =
                [WinLinkFlags::BELL, WinLinkFlags::ACTIVITY, WinLinkFlags::SILENCE, WinLinkFlags::ALERTS];
            // Committing this visit order constructs MRU history and VISITED through the real data step.
            for link in [links[0], links[1], links[3], links[2]] {
                Sessions::new(mux).commit_current(session, Some(link));
            }
            mux.with_registry_mut(|registry| {
                let owner = registry
                    .session_mut(session)
                    .unwrap();
                owner
                    .options_mut()
                    .set_number(b"base-index", 1);
            });
            for (link, flags) in links
                .into_iter()
                .zip(alerts)
            {
                add_alerts(mux, link, flags);
            }
            mux.mux()
                .set_marked(Some(session), Some(links[1]), None);
            let mark = mux
                .mux()
                .marked()
                .snapshot();
            let usages = mux.with_registry(|registry| windows.map(|window| registry.window_usage(window)));
            for name in
                [b"window-linked".as_slice(), b"window-unlinked", b"session-window-changed", b"window-closed"]
            {
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(name, SinkKind::HookEvent);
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
                    ResolvedTarget {
                        winlink: Some(replacements[1]),
                        ..mark
                    }
                );
            });
            assert!(S::tags(fixture.borrow()).is_empty(), "renumbering must not publish notifications");
        }

        #[test]
        fn renumbering_at_the_index_limit_keeps_overfull_maps_and_fills_the_last_slot() {
            use soma_config::options;

            use crate::session_lifecycle;
            let fixture = S::ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let globals = mux.globals();
            let focus = options::option_def::OptionDef::find(b"focus-events").unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_default(focus, None);
            let session = session_lifecycle::create_session(fixture.borrow(), session_init());
            let first =
                session_links::attach(fixture.borrow(), session, quiet_window(fixture.borrow()), 3).unwrap();
            let second =
                session_links::attach(fixture.borrow(), session, quiet_window(fixture.borrow()), 8).unwrap();
            Sessions::new(mux).commit_current(session, Some(first));
            Sessions::new(mux).commit_current(session, Some(second));
            mux.with_registry_mut(|registry| {
                let owner = registry
                    .session_mut(session)
                    .unwrap();
                owner.set_current_key(Some(second));
                owner
                    .options_mut()
                    .set_number(b"base-index", i32::MAX.into());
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
        use soma_cell::geometry::Size;
        use soma_mux::session::sessions::Sessions;
        use soma_mux::window::flags::WinLinkFlags;

        use crate::test_fixtures as S;

        /// Given alerts on a link outside the last-window stack, when renumbered, then only the alert bits transfer
        /// to the replacement. VISITED always means stack membership, and the stack rebuild re-applies it to
        /// replacements of stacked links (C session.c:772,791), so the copy is observed on an unstacked link.
        #[test]
        fn renumbering_copies_only_alert_bits() {
            use soma_config::options;

            use crate::session_links;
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
                .set_default(options::option_def::OptionDef::find(b"base-index").unwrap(), None);
            let server = fixture.borrow();
            let session = S::session(server, b"alerts");
            let link = session_links::attach(server, session, S::window(server, Size::default()), 3).unwrap();
            let other = session_links::attach(server, session, S::window(server, Size::default()), 4).unwrap();
            Sessions::new(mux).commit_current(session, Some(other));
            super::add_alerts(mux, link, WinLinkFlags::ALERTS);

            // When
            session_links::renumber_windows(fixture.borrow(), session);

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
        mod object_notifications {
            /// C session.c:503–524 and control-notify.c:297–315 report each winlink just made current.
            #[test]
            fn session_window_notifications_report_each_selected_window_before_dynamic_sinks() {
                use std::ffi::OsStr;
                use std::fs::{self, File};
                use std::os::unix::ffi::OsStrExt;

                use soma_client::client_flags::ClientFlags;
                use soma_client::client_messages::ClientIdentify;
                use soma_control::control_clients::ControlClients;
                use soma_events::events::Events;
                use soma_events::payload::notification::Notification;
                use soma_mux::session::sessions::WindowSelection;
                use soma_runtime::witness::descriptor::Descriptor;
                use soma_test_harness::child_run;

                use crate::event_dispatch::{self, SinkExecutor};
                use crate::server_borrow::ServerBorrow;
                use crate::{session_links, test_fixtures as S};

                fn observe(server: ServerBorrow<'_>, event: &Notification) {
                    ControlClients::new(server.control()).dispatch();
                    let path = S::observer_value(server, b"@output-path");
                    let bytes = fs::read(OsStr::from_bytes(&path)).unwrap();
                    assert_eq!(bytes, S::observer_value(server, b"@expected-output"));
                    S::record_tag(server, event.name());
                }
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    observe,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                let fixture = S::ServerFixture::with_sinks(&SINKS);
                let server = fixture.borrow();
                S::install_non_command_defaults(
                    server
                        .mux()
                        .globals(),
                );
                let session = S::session(server, b"session");
                let other = S::session(server, b"other");
                let (old_window, _) = S::window_with_pane(server);
                let old_link = session_links::attach(server, session, old_window, 0).unwrap();
                session_links::set_current(server, session, Some(old_link));
                let (next_window, _) = S::window_with_pane(server);
                session_links::attach(server, other, next_window, 0).unwrap();
                let next_link = session_links::attach(server, session, next_window, 1).unwrap();
                let observer = fixture
                    .ui()
                    .client_with(b"client-\xff", ClientFlags::CONTROL, Some(session));
                let root = child_run::new_run_root("session-links-output");
                let path = root.join("stdout");
                let output = File::create(&path).unwrap();
                let identify = ClientIdentify::new(server.clients(), observer);
                identify.stdin(Some(Descriptor::owned(
                    File::open("/dev/null")
                        .unwrap()
                        .into(),
                )));
                identify.stdout(Some(Descriptor::owned(output.into())));
                ControlClients::new(server.control())
                    .context(observer)
                    .start();
                ControlClients::new(server.control()).build_events();
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .build_hooks();
                let expected = server
                    .mux()
                    .with_registry(|registry| {
                        let session = registry
                            .session(session)
                            .unwrap()
                            .id();
                        [next_window, old_window].map(|window| {
                            let window = registry
                                .window(window)
                                .unwrap()
                                .id();
                            format!("%session-window-changed {session} {window}\n").into_bytes()
                        })
                    });
                S::set_observer_value(
                    server,
                    b"@output-path",
                    path.as_os_str()
                        .as_bytes(),
                );
                // C fires synchronously after setting curw, with control first: no earlier sink can change it.
                // Capturing each selected window also prevents buffered notices from all reporting the final one.
                // The observer is the hook sink `build_hooks` registered after the control sinks.
                S::set_observer_value(server, b"@expected-output", &expected[0]);
                assert_eq!(
                    session_links::set_current(server, session, Some(next_link)),
                    WindowSelection::Changed
                );
                assert_eq!(fs::read(&path).unwrap(), expected[0]);
                let expected = expected.concat();
                S::set_observer_value(server, b"@expected-output", &expected);
                assert_eq!(
                    session_links::set_current(server, session, Some(old_link)),
                    WindowSelection::Changed
                );
                assert_eq!(fs::read(&path).unwrap(), expected);
                assert_eq!(
                    S::tags(server),
                    [b"session-window-changed".to_vec(), b"session-window-changed".to_vec()]
                );
                fs::remove_dir_all(root).unwrap();
            }
        }
    }
}
