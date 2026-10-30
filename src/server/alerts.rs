use super::ServerBorrow;
use crate::config::options::OptionOwner;
use crate::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{SessionKey, WinLinkKey, WindowKey};
use crate::kernel::option_choices::VisualAlert;
use crate::mux::MuxEffects;
use crate::mux::alerts::{ALERT_RULES, AlertFlags, AlertRule, Alerts};
use crate::server::mux_effects::flush;
use crate::tty::{TtyCode, TtyOutputCommand};
use crate::ui::status::status_message_plain;

use smallvec::SmallVec;

/// Dispatches queued alerts only for the role's alert deadline.
/// Adapts `alerts_callback()` to deadline delivery; other owner/kind pairs are ignored.
pub fn handle_dispatch_due(server: ServerBorrow<'_>, due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::AlertsDispatch {
        return;
    }
    dispatch(server);
}

/// Checks a session's window snapshot without retaining a borrow across delivery.
/// Port of `alerts_check_session()`; the session must be registered. Links are
/// visited in window-index order, including repeated links to the same window.
pub(crate) fn check_session(server: ServerBorrow<'_>, key: SessionKey) {
    let windows: SmallVec<[WindowKey; 4]> = server
        .mux()
        .with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("alert session is registered");
            session
                .winlink_keys()
                .filter_map(|key| {
                    registry
                        .winlink(key)?
                        .window_key()
                })
                .collect()
        });
    for window in windows {
        check(server, window);
    }
}

/// Checks queued windows in FIFO order, clearing flags only after notification delivery.
/// Port of `alerts_callback()`; captures each successor before re-entrant
/// delivery, then clears queue state and releases that window's pin. Windows
/// appended by callbacks beyond the captured traversal are not visited here.
fn dispatch(server: ServerBorrow<'_>) {
    let mux = server.mux();
    let alerts = Alerts::new(mux);
    let state = mux
        .mux()
        .alerts();
    let mut current = state.queued_window(0);
    while let Some(key) = current {
        // Capture C's SAFE-traversal successor before callbacks can append to the tail.
        let next = state.queued_window(1);
        let fired = check(server, key);
        alerts.finish_alerts(key, fired);
        crate::server::window_lifecycle::release_window(server, key, b"alerts_dispatch");
        current = next;
    }
    alerts.finish_dispatch();
}

/// Delivers enabled bell, activity and silence alerts in their fixed rule order.
/// Port of `alerts_check_all()`; the window must remain registered. The return
/// bits indicate pending, enabled rules checked, even if no session action applies.
fn check(server: ServerBorrow<'_>, window: WindowKey) -> AlertFlags {
    let mut fired = AlertFlags::empty();
    let mut effects = MuxEffects::new();
    for rule in &ALERT_RULES {
        if check_rule(server, window, rule, &mut effects) {
            fired.insert(rule.flag());
        }
    }
    fired
}

/// Applies `alerts_check_bell()`, `alerts_check_activity()`, and `alerts_check_silence()` to live links.
/// Returns false only when the window flag is absent or monitoring is disabled.
/// Resets session message suppression first, marks non-current or detached links,
/// then fires eligible notifications before emitting at most one message per session.
/// Bells repeat; activity and silence skip already flagged links. Delivery may re-enter.
fn check_rule(server: ServerBorrow<'_>, window: WindowKey, rule: &AlertRule, effects: &mut MuxEffects) -> bool {
    let alerts = Alerts::new(server.mux());
    // Step 1: reject absent or disabled alerts before resetting session message suppression.
    if !alerts.rule_enabled(window, rule) {
        return false;
    }
    let winlinks = alerts.reset_session_alerts(window);
    // Step 2: visit the captured link order, marking status before reading each session's action.
    for winlink in winlinks {
        let session = alerts.step_link(winlink, rule, effects);
        // Step 3: notify before rechecking message suppression; callbacks may re-enter the session.
        flush(server, effects);
        let Some(session) = session else { continue };
        if alerts.mark_alerted(session) {
            set_message(server, winlink, rule);
        }
    }
    true
}

/// Fans out `alerts_set_message()` to the session's non-control clients in accept order.
/// Missing link/session state is ignored. Emits a TTY bell before the status message
/// when both are enabled, with registry borrows ended before either output effect.
fn set_message(server: ServerBorrow<'_>, winlink: WinLinkKey, rule: &AlertRule) {
    let inputs = server.clients();
    // Step 1: sample the link's current-window wording and visual policy after notice delivery.
    let target = server
        .mux()
        .with_registry(|registry| {
            let link = registry.winlink(winlink)?;
            let session = link.session_key()?;
            let is_current = registry
                .session(session)?
                .current_key()
                == Some(winlink);
            Some((session, link.index(), is_current))
        });
    let Some((session, window_index, is_current)) = target else {
        return;
    };
    let visual = VisualAlert::from(
        server
            .formats()
            .options(OptionOwner::Session(session))
            .number(rule.visual()),
    );
    // Step 2: preserve client accept order and exclude control clients before output begins.
    let clients = inputs.with_clients(|clients| {
        let keys = clients.client_keys();
        let mut targets = SmallVec::<[_; 4]>::new();
        for key in keys {
            let client = clients
                .client(key)
                .expect("active client is registered");
            if client.session_key() == Some(session)
                && !client
                    .flags()
                    .contains(ClientFlags::CONTROL)
            {
                targets.push(key);
            }
        }
        targets
    });
    // Step 3: recheck liveness, then emit bell before status message with every borrow released.
    for key in clients {
        if !inputs.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }) {
            continue;
        }
        if matches!(visual, VisualAlert::Off | VisualAlert::Both) {
            inputs
                .output()
                .send(key, TtyOutputCommand::Code(TtyCode::TTYC_BEL));
        }
        if visual == VisualAlert::Off {
            continue;
        }
        status_message_plain(server.ui(), Some(key), |message| {
            message.bytes(rule.message());
            if is_current {
                message.bytes(b" in current window");
            } else {
                write!(message, " in window {window_index}");
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use crate::deadline::Deadlines;
    use crate::events::Events;
    use crate::kernel::geometry::Size;
    use crate::kernel::model_key::SessionKey;
    use crate::mux::test_support::window as test_window;
    use crate::mux::test_support::{alerts as mux_alerts, session, window, window_registry_mut};
    use crate::mux::window::{WinLinkFlags, WindowFlags};
    use crate::server::test_support::{ServerFixture, probe};
    use std::sync::{Arc, Mutex};

    use super::*;

    mod action_choices {
        use super::*;

        /// Given each action choice, when a shared window alerts, then notifications select the current link.
        #[test]
        fn action_choices_select_the_expected_links() {
            for (name, option) in [
                (b"alert-bell".as_slice(), b"bell-action".as_slice()),
                (b"alert-activity".as_slice(), b"activity-action".as_slice()),
                (b"alert-silence".as_slice(), b"silence-action".as_slice()),
            ] {
                // Given
                for (action, expected) in [(0, vec![]), (1, vec![0, 1]), (2, vec![0]), (3, vec![1])] {
                    let fixture = ServerFixture::new();
                    let (window, session, links) = linked_window(fixture.borrow());
                    fixture
                        .borrow()
                        .mux()
                        .with_registry_mut(|registry| {
                            let session = registry
                                .session_mut(session)
                                .unwrap();
                            session.set_current_key(Some(links[0]));
                            session
                                .options_mut()
                                .set_number(option, action);
                        });
                    let notifications = Arc::new(Mutex::new(Vec::new()));
                    Events::new(
                        fixture
                            .borrow()
                            .events()
                            .dispatch(),
                    )
                    .add_sink(
                        name,
                        probe::sink({
                            let notifications = Arc::clone(&notifications);
                            move |context| {
                                let server = context.server();
                                let mut index = None;
                                for field in context
                                    .data()
                                    .public_fields()
                                {
                                    if field.name() == b"window_index".as_slice() {
                                        index = Some(
                                            field
                                                .render(
                                                    server
                                                        .control()
                                                        .events(),
                                                )
                                                .into_owned(),
                                        );
                                    }
                                }
                                notifications
                                    .lock()
                                    .unwrap()
                                    .push(index.unwrap());
                            }
                        }),
                    );

                    // When
                    check(fixture.borrow(), window);

                    // Then
                    let expected: Vec<_> = expected
                        .into_iter()
                        .map(|index: i32| {
                            index
                                .to_string()
                                .into_bytes()
                        })
                        .collect();
                    assert_eq!(
                        *notifications
                            .lock()
                            .unwrap(),
                        expected,
                        "{name:?} action {action}"
                    );
                }
            }
        }
    }

    fn linked_window(server: ServerBorrow<'_>) -> (WindowKey, SessionKey, [WinLinkKey; 2]) {
        let session = crate::mux::test_support::register_session(server.mux(), 1, b"alerts", 1);
        let window = server
            .mux()
            .with_registry_mut(|registry| {
                let mut window = test_window(server.mux(), Size::default());
                window::add_alerts(&mut window, AlertFlags::all());
                for (rule, (monitor, action)) in ALERT_RULES
                    .iter()
                    .zip([
                        (b"monitor-bell".as_slice(), b"bell-action".as_slice()),
                        (b"monitor-activity".as_slice(), b"activity-action".as_slice()),
                        (b"monitor-silence".as_slice(), b"silence-action".as_slice()),
                    ])
                {
                    window
                        .options_mut()
                        .set_number(monitor, 1);
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session
                        .options_mut()
                        .set_number(action, 1);
                    session
                        .options_mut()
                        .set_number(rule.visual(), 0);
                }
                window_registry_mut::create_window(&mut registry.window_registry_mut(), window)
            });
        let links = [0, 1].map(|index| {
            let key = server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(session, index)
                        .unwrap()
                });
            crate::server::window_lifecycle::set_link_window(server, key, window);
            key
        });
        (window, session, links)
    }

    mod deadline_dispatch {
        use super::*;

        /// Given unrelated deadlines, when alert handlers receive them, then no window is queued or delivered.
        #[test]
        fn unrelated_deadlines_leave_alerts_untouched() {
            // Given
            let fixture = ServerFixture::new();
            let (window, _, _) = linked_window(fixture.borrow());
            let revision = Deadlines::default().revision_cutoff();
            let due = DueDeadline {
                owner: DeadlineOwner::Role,
                kind: DeadlineKind::AlertsDispatch,
                revision,
            };

            // When
            Alerts::new(
                fixture
                    .borrow()
                    .mux(),
            )
            .handle_silence_due(window, due);
            handle_dispatch_due(
                fixture.borrow(),
                DueDeadline {
                    owner: DeadlineOwner::Window(window),
                    ..due
                },
            );

            // Then
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    let window = registry
                        .window(window)
                        .unwrap();
                    assert!(!window::alerts_queued(window), "unrelated deadline queued the window");
                    assert_eq!(window.flags() & WindowFlags::ALERTFLAGS, WindowFlags::ALERTFLAGS);
                });
        }

        /// Given a silence deadline, when dispatched, then the retained window is delivered and released once.
        #[test]
        fn silence_deadline_queues_and_dispatch_releases_the_window() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let (window, _, _) = linked_window(fixture.borrow());
            let revision = Deadlines::default().revision_cutoff();

            // When
            Alerts::new(mux).handle_silence_due(
                window,
                DueDeadline {
                    owner: DeadlineOwner::Window(window),
                    kind: DeadlineKind::WindowSilenceAlert,
                    revision,
                },
            );
            mux.with_registry(|registry| {
                assert!(window::alerts_queued(
                    registry
                        .window(window)
                        .unwrap()
                ))
            });
            handle_dispatch_due(
                fixture.borrow(),
                DueDeadline {
                    owner: DeadlineOwner::Role,
                    kind: DeadlineKind::AlertsDispatch,
                    revision,
                },
            );

            // Then
            mux.with_registry(|registry| {
                assert!(!window::alerts_queued(
                    registry
                        .window(window)
                        .unwrap()
                ));
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .pins,
                    0,
                    "dispatch leaked its pin"
                );
            });
        }
    }

    mod silence_reset {
        use super::*;

        /// Given all alert bits, when silence monitoring is disabled and reset, then other alerts survive.
        #[test]
        fn resetting_silence_preserves_bell_and_activity() {
            // Given
            let fixture = ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let (window, _, _) = linked_window(fixture.borrow());
            mux.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .unwrap();
                window
                    .options_mut()
                    .set_number(b"monitor-silence", 0);
            });

            // When
            Alerts::new(mux).reset_all();

            // Then
            mux.with_registry(|registry| {
                let flags = registry
                    .window(window)
                    .unwrap()
                    .flags();
                assert_eq!(
                    flags & crate::mux::window::WindowFlags::ALERTFLAGS,
                    crate::mux::window::WindowFlags::BELL | crate::mux::window::WindowFlags::ACTIVITY,
                    "reset must clear only silence"
                );
            });
        }
    }

    mod session_flags {
        use super::*;

        /// Given repeated enabled alerts, when queued and dispatched, then the window is pinned only once.
        #[test]
        fn repeated_queueing_releases_its_single_pin_after_dispatch() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = ServerFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let (window, _, _) = linked_window(fixture.borrow());
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .options_mut()
                    .set_number(b"monitor-silence", 0);
            });
            let alerts = Alerts::new(mux);

            // When
            alerts.queue(window, AlertFlags::BELL);
            alerts.queue(window, AlertFlags::ACTIVITY);

            // Then
            mux.with_registry(|registry| {
                assert!(window::alerts_queued(
                    registry
                        .window(window)
                        .unwrap()
                ));
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .pins,
                    1
                );
            });
            dispatch(fixture.borrow());
            mux.with_registry(|registry| {
                let state = registry
                    .window(window)
                    .unwrap();
                assert!(!window::alerts_queued(state));
                assert!(
                    !state
                        .flags()
                        .intersects(crate::mux::window::WindowFlags::ALERTFLAGS),
                    "dispatch retained alert flags"
                );
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .pins,
                    0
                );
            });
        }

        /// Given a shared window in two sessions, when each alert is checked,
        /// then an attached current link stays clear while a detached current link is marked.
        #[test]
        fn shared_window_flags_follow_each_sessions_attachment() {
            // Given
            let fixture = ServerFixture::new();
            let (window, attached_session, links) = linked_window(fixture.borrow());
            let detached_session = crate::mux::test_support::register_session(
                fixture
                    .borrow()
                    .mux(),
                2,
                b"detached",
                1,
            );
            let detached_link = fixture
                .borrow()
                .mux()
                .with_registry_mut(|registry| {
                    let key = registry
                        .winlinks_mut()
                        .add_winlink(detached_session, 0)
                        .unwrap();
                    let session = registry
                        .session_mut(detached_session)
                        .unwrap();
                    session.set_current_key(Some(key));
                    for option in [b"bell-action".as_slice(), b"activity-action", b"silence-action"] {
                        session
                            .options_mut()
                            .set_number(option, 0);
                    }
                    let session = registry
                        .session_mut(attached_session)
                        .unwrap();
                    session.set_current_key(Some(links[0]));
                    session.note_attached_client();
                    for option in [b"bell-action".as_slice(), b"activity-action", b"silence-action"] {
                        session
                            .options_mut()
                            .set_number(option, 0);
                    }
                    key
                });
            crate::server::window_lifecycle::set_link_window(fixture.borrow(), detached_link, window);

            // When
            let fired = check(fixture.borrow(), window);
            check_session(fixture.borrow(), attached_session);

            // Then
            assert_eq!(fired, AlertFlags::all(), "{fired:?}");
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .winlink(links[0])
                            .unwrap()
                            .flags()
                            & WinLinkFlags::ALERTS,
                        WinLinkFlags::empty()
                    );
                    assert_eq!(
                        registry
                            .winlink(links[1])
                            .unwrap()
                            .flags()
                            & WinLinkFlags::ALERTS,
                        WinLinkFlags::ALERTS
                    );
                    assert_eq!(
                        registry
                            .winlink(detached_link)
                            .unwrap()
                            .flags()
                            & WinLinkFlags::ALERTS,
                        WinLinkFlags::ALERTS
                    );
                });
        }
    }

    #[test]
    fn alert_rules_keep_order_repeat_bells_and_suppress_existing_activity_and_silence() {
        let fixture = ServerFixture::new();
        let (window, session, links) = linked_window(fixture.borrow());
        let notifications = Arc::new(Mutex::new(Vec::new()));
        for name in [b"alert-bell".as_slice(), b"alert-activity", b"alert-silence"] {
            let notifications = Arc::clone(&notifications);
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(
                name,
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    assert_eq!(
                        context
                            .data()
                            .session_key(b"session"),
                        Some(session)
                    );
                    assert_eq!(
                        context
                            .data()
                            .window_key(b"window"),
                        Some(window)
                    );
                    mux.with_registry_mut(|registry| {
                        assert!(
                            registry
                                .session(session)
                                .is_some()
                        );
                    });
                    notifications
                        .lock()
                        .unwrap()
                        .push(
                            context
                                .name()
                                .to_vec(),
                        );
                }),
            );
        }
        assert_eq!(check(fixture.borrow(), window), AlertFlags::all());
        assert_eq!(
            *notifications
                .lock()
                .unwrap(),
            [
                b"alert-bell".as_slice(),
                b"alert-bell",
                b"alert-activity",
                b"alert-activity",
                b"alert-silence",
                b"alert-silence"
            ]
        );
        notifications
            .lock()
            .unwrap()
            .clear();
        assert_eq!(check(fixture.borrow(), window), AlertFlags::all());
        assert_eq!(
            *notifications
                .lock()
                .unwrap(),
            [b"alert-bell".as_slice(), b"alert-bell"]
        );
        fixture
            .borrow()
            .mux()
            .with_registry(|registry| {
                for key in links {
                    assert_eq!(
                        registry
                            .winlink(key)
                            .unwrap()
                            .flags()
                            & WinLinkFlags::ALERTS,
                        WinLinkFlags::ALERTS
                    );
                }
            });
    }

    #[test]
    fn disabled_monitor_and_current_only_action_keep_existing_alert_semantics() {
        let fixture = ServerFixture::new();
        let (window, session, links) = linked_window(fixture.borrow());
        fixture
            .borrow()
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .options_mut()
                    .set_number(b"monitor-activity", 0);
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session.set_current_key(Some(links[0]));
                session
                    .options_mut()
                    .set_number(b"bell-action", 2);
                session
                    .options_mut()
                    .set_number(b"silence-action", 0);
            });
        let notifications = Arc::new(Mutex::new(Vec::new()));
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(
            b"alert-bell",
            probe::sink({
                let notifications = Arc::clone(&notifications);
                move |context| {
                    notifications
                        .lock()
                        .unwrap()
                        .push(
                            context
                                .data()
                                .get(b"event")
                                .unwrap()
                                .to_vec(),
                        )
                }
            }),
        );
        assert_eq!(check(fixture.borrow(), window), AlertFlags::BELL | AlertFlags::SILENCE);
        assert_eq!(
            *notifications
                .lock()
                .unwrap(),
            [b"alert-bell"]
        );
        fixture
            .borrow()
            .mux()
            .with_registry(|registry| {
                for key in links {
                    assert_eq!(
                        registry
                            .winlink(key)
                            .unwrap()
                            .flags()
                            & WinLinkFlags::ACTIVITY,
                        WinLinkFlags::empty()
                    );
                }
            });
    }

    #[test]
    fn queued_alerts_pin_once_keep_the_silence_timer_and_clear_only_after_dispatch() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let fixture = ServerFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        let (window, _, _) = linked_window(fixture.borrow());
        mux.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            assert!(window::silence_deadline_order(window).is_some(), "created window has no silence order");
            window
                .options_mut()
                .set_number(b"monitor-silence", 2);
        });
        let pins = mux.with_registry(|registry| {
            registry
                .window_usage(window)
                .unwrap()
                .pins
        });
        let alerts = Alerts::new(mux);
        alerts.queue(window, AlertFlags::BELL);
        alerts.queue(window, AlertFlags::ACTIVITY);
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert)
        );
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Role, DeadlineKind::AlertsDispatch)
        );
        assert_eq!(
            mux.with_registry(|registry| registry
                .window_usage(window)
                .unwrap()
                .pins),
            pins + 1
        );
        let state = mux
            .mux()
            .alerts();
        assert_eq!(state.queued_window(0), Some(window));
        assert_eq!(state.queued_window(1), None);
        mux.deadlines()
            .disarm(DeadlineOwner::Role, DeadlineKind::AlertsDispatch);
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(
            b"alert-bell",
            probe::sink(move |context| {
                let mux = context
                    .server()
                    .mux();
                mux.with_registry(|registry| {
                    let queued = registry
                        .window(window)
                        .unwrap();
                    assert!(window::alerts_queued(queued), "delivery must precede dequeue");
                    assert!(
                        queued
                            .flags()
                            .contains(WindowFlags::BELL)
                    );
                    assert!(
                        registry
                            .window_usage(window)
                            .unwrap()
                            .pins
                            > pins,
                        "queue pin released before delivery"
                    );
                });
            }),
        );
        dispatch(fixture.borrow());
        assert_eq!(
            mux.with_registry(|registry| registry
                .window_usage(window)
                .unwrap()
                .pins),
            pins
        );
        mux.with_registry(|registry| {
            let window = registry
                .window(window)
                .unwrap();
            assert!(!window::alerts_queued(window));
            assert_eq!(
                window.flags() & crate::mux::window::WindowFlags::ALERTFLAGS,
                crate::mux::window::WindowFlags::empty()
            );
        });
        assert!(!mux_alerts::is_fired(state));
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert)
        );
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .options_mut()
                .set_number(b"monitor-silence", 0);
        });
        mux_alerts::reset(&alerts, window);
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert)
        );
    }

    /// Real output diagnostics witness each link's notice, then each client's bell before its message.
    #[test]
    fn per_link_delivery_keeps_notice_bell_message_and_client_accept_order() {
        use crate::platform::log::{log_add_level, log_close, log_open};
        use crate::tty::test_support::term_caps;
        use soma_test_harness::{child_log, new_run_root, run_child};

        const CHILD_ENV: &str = "SOMA_ALERT_ORDER_CHILD";
        if std::env::var_os(CHILD_ENV).is_none() {
            let root = new_run_root("alert-order")
                .canonicalize()
                .unwrap();
            let test = format!(
                "{}::per_link_delivery_keeps_notice_bell_message_and_client_accept_order",
                module_path!()
            );
            // The test's path inside its crate: libtest names tests without the crate.
            let (_, test) = test
                .split_once("::")
                .unwrap();
            let output = run_child(&root, CHILD_ENV, test);
            assert!(
                output
                    .status
                    .success(),
                "{output:?}"
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"), "{output:?}");
            let log = child_log(&root, "tmux-alert-order-");
            let order: Vec<_> = log
                .lines()
                .filter_map(|line| {
                    let (_, text) = line.split_once(' ')?;
                    (text.starts_with("alert witness ")
                        || text.ends_with(": BELL")
                        || text.starts_with("status_message_set: Bell"))
                    .then_some(text)
                })
                .collect();
            assert_eq!(
                order,
                [
                    "alert witness 0",
                    "first: BELL",
                    "status_message_set: Bell in window 0",
                    "second: BELL",
                    "status_message_set: Bell in window 0",
                    "alert witness 1",
                    "alert witness 2",
                    "third: BELL",
                    "status_message_set: Bell in window 2",
                ]
            );
            return;
        }

        log_add_level();
        log_open(b"alert-order");
        let fixture = ServerFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        let globals = mux.globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
        let (window, session, _) = linked_window(fixture.borrow());
        let other = crate::mux::test_support::register_session(mux, 2, b"other", 1);
        let link = mux.with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .add_winlink(other, 2)
                .unwrap()
        });
        crate::server::window_lifecycle::set_link_window(fixture.borrow(), link, window);
        for session in [session, other] {
            mux.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session
                    .options_mut()
                    .set_number(b"bell-action", 1);
                session
                    .options_mut()
                    .set_number(b"visual-bell", 2);
                session
                    .options_mut()
                    .set_number(b"display-time", 0);
            });
        }
        for (name, session, flags) in [
            (b"first".as_slice(), session, ClientFlags::empty()),
            (b"control".as_slice(), session, ClientFlags::CONTROL),
            (b"second".as_slice(), session, ClientFlags::empty()),
            (b"third".as_slice(), other, ClientFlags::empty()),
        ] {
            let key = fixture
                .ui()
                .client_with(name, flags, Some(session));
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    let mut term = term_caps::unregistered(b"alert-test");
                    term.apply(b"bel=BELL", true);
                    clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .install_term(Box::new(term));
                });
        }
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(
            b"alert-bell",
            probe::sink(|context| {
                let server = context.server();
                let clients = server.clients();
                for field in context
                    .data()
                    .public_fields()
                {
                    if field.name() == b"window_index".as_slice() {
                        let value = field.render(
                            server
                                .control()
                                .events(),
                        );
                        crate::log_debug!("alert witness {}", crate::platform::log::LogBytes::new(&value));
                    }
                }
                clients.with_clients(|clients| {
                    for key in clients.client_keys() {
                        let client = clients
                            .client(key)
                            .unwrap();
                        if client.session_key()
                            == context
                                .data()
                                .session_key(b"session")
                        {
                            assert!(
                                client
                                    .flags()
                                    .contains(ClientFlags::REDRAW_STATUS),
                                "status invalidation follows notice"
                            );
                        }
                    }
                });
            }),
        );
        // Only bell is checked here so later rules cannot obscure the per-link witness.
        check_rule(fixture.borrow(), window, &ALERT_RULES[0], &mut MuxEffects::new());
        log_close();
    }

    /// A synchronous subscriber may mark the session alerted; the caller must recheck after delivery.
    #[test]
    fn reentrant_notice_suppresses_the_outer_message() {
        let fixture = ServerFixture::new();
        let (window, session, _) = linked_window(fixture.borrow());
        let client = fixture
            .ui()
            .client_with(b"suppressed", ClientFlags::empty(), Some(session));
        fixture
            .borrow()
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .options_mut()
                    .set_number(b"visual-bell", 2);
            });
        let notices = Arc::new(Mutex::new(0));
        let seen = Arc::clone(&notices);
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(
            b"alert-bell",
            probe::sink(move |context| {
                let mux = context
                    .server()
                    .mux();
                mux.with_registry_mut(|registry| {
                    session::mark_alerted(
                        registry
                            .session_mut(session)
                            .unwrap(),
                    );
                });
                *seen
                    .lock()
                    .unwrap() += 1;
            }),
        );
        check_rule(fixture.borrow(), window, &ALERT_RULES[0], &mut MuxEffects::new());
        assert_eq!(
            *notices
                .lock()
                .unwrap(),
            2
        );
        fixture
            .borrow()
            .clients()
            .with_clients(|clients| {
                let client = clients
                    .client(client)
                    .unwrap();
                assert_eq!(
                    client
                        .tty()
                        .output_len(),
                    0
                );
                assert!(
                    fixture
                        .borrow()
                        .ui()
                        .with_client_view(
                            client
                                .key()
                                .unwrap(),
                            |view| view
                                .message_string()
                                .is_none()
                        )
                        .unwrap()
                );
            });
    }
}
