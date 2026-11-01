use smallvec::SmallVec;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::model_key::{SessionKey, WinLinkKey, WindowKey};
use soma_kernel::option_choices::VisualAlert;
use soma_mux::alerts::{ALERT_RULES, AlertFlags, AlertRule, Alerts};
use soma_mux::mux_effects::MuxEffects;
use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
use soma_tty::term::TtyCode;
use soma_ui::status::status_line::status_message_plain;

use super::server_borrow::ServerBorrow;
use crate::mux_effects::flush;
use crate::window_lifecycle;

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
        window_lifecycle::release_window(server, key, b"alerts_dispatch");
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
    use soma_deadline::deadline_state::Deadlines;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_kernel::geometry::Size;
    use soma_kernel::model_key::SessionKey;
    use soma_mux::window::flags::{WinLinkFlags, WindowFlags};

    use super::*;
    use crate::event_dispatch::{self, SinkExecutor};
    use crate::test_fixtures::{self as S, ServerFixture};
    use crate::window_lifecycle;

    mod action_choices {
        use super::{Events, RECORD_SINKS, S, ServerFixture, SinkKind, check, linked_window};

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
                    let fixture = ServerFixture::with_sinks(&RECORD_SINKS);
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
                    Events::new(
                        fixture
                            .borrow()
                            .events()
                            .dispatch(),
                    )
                    .add_sink(name, SinkKind::HookEvent);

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
                    let actual: Vec<_> = S::observations(fixture.borrow())
                        .into_iter()
                        .map(|mut record| {
                            record
                                .remove(b"window_index".as_slice())
                                .unwrap()
                        })
                        .collect();
                    assert_eq!(actual, expected, "{name:?} action {action}");
                }
            }
        }
    }

    static RECORD_SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        S::record_notification,
        event_dispatch::hook_monitor,
        event_dispatch::wait_for,
    );

    fn linked_window(server: ServerBorrow<'_>) -> (WindowKey, SessionKey, [WinLinkKey; 2]) {
        let session = S::session(server, b"alerts");
        let window = S::window(server, Size::default());
        let monitors = [b"monitor-bell".as_slice(), b"monitor-activity", b"monitor-silence"];
        server
            .mux()
            .with_registry_mut(|registry| {
                for monitor in monitors {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_number(monitor, 0);
                }
            });
        // Disabled monitoring records real input flags without enqueueing a dispatch.
        Alerts::new(server.mux()).queue(window, AlertFlags::all());
        server
            .mux()
            .with_registry_mut(|registry| {
                for (rule, (monitor, action)) in ALERT_RULES
                    .iter()
                    .zip([
                        (b"monitor-bell".as_slice(), b"bell-action".as_slice()),
                        (b"monitor-activity".as_slice(), b"activity-action".as_slice()),
                        (b"monitor-silence".as_slice(), b"silence-action".as_slice()),
                    ])
                {
                    registry
                        .window_mut(window)
                        .unwrap()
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
            window_lifecycle::set_link_window(server, key, window);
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
                    assert_eq!(
                        fixture
                            .borrow()
                            .mux()
                            .mux()
                            .alerts()
                            .queued_window(0),
                        None,
                        "unrelated deadline queued the window"
                    );
                    assert_eq!(window.flags() & WindowFlags::ALERTFLAGS, WindowFlags::ALERTFLAGS);
                });
        }

        /// Given a silence deadline, when dispatched, then the retained window is delivered and released once.
        #[test]
        fn silence_deadline_queues_and_dispatch_releases_the_window() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            assert_eq!(
                mux.mux()
                    .alerts()
                    .queued_window(0),
                Some(window)
            );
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
                assert_eq!(
                    mux.mux()
                        .alerts()
                        .queued_window(0),
                    None
                );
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
                    flags & WindowFlags::ALERTFLAGS,
                    WindowFlags::BELL | WindowFlags::ACTIVITY,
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
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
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
                assert_eq!(
                    mux.mux()
                        .alerts()
                        .queued_window(0),
                    Some(window)
                );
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
                assert_eq!(
                    mux.mux()
                        .alerts()
                        .queued_window(0),
                    None
                );
                assert!(
                    !state
                        .flags()
                        .intersects(WindowFlags::ALERTFLAGS),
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
            use crate::window_lifecycle;
            // Given
            let fixture = ServerFixture::new();
            let (window, attached_session, links) = linked_window(fixture.borrow());
            let detached_session = S::session(fixture.borrow(), b"detached");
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
            window_lifecycle::set_link_window(fixture.borrow(), detached_link, window);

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
        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let session = notification
                .data()
                .session_key(b"session")
                .unwrap();
            let window = notification
                .data()
                .window_key(b"window")
                .unwrap();
            server
                .mux()
                .with_registry_mut(|registry| {
                    assert!(
                        registry
                            .session(session)
                            .is_some()
                    );
                    assert!(
                        registry
                            .window(window)
                            .is_some()
                    );
                    assert!(
                        registry
                            .window(window)
                            .unwrap()
                            .winlink_keys()
                            .all(|key| {
                                registry
                                    .winlink(key)
                                    .unwrap()
                                    .session_key()
                                    == Some(session)
                            })
                    );
                });
            S::record_tag(server, notification.name());
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = ServerFixture::with_sinks(&SINKS);
        let (window, session, links) = linked_window(fixture.borrow());
        assert!(
            fixture
                .borrow()
                .mux()
                .with_registry(|registry| registry
                    .session(session)
                    .is_some())
        );
        for name in [b"alert-bell".as_slice(), b"alert-activity", b"alert-silence"] {
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(name, SinkKind::HookEvent);
        }
        assert_eq!(check(fixture.borrow(), window), AlertFlags::all());
        assert_eq!(
            S::tags(fixture.borrow()),
            [
                b"alert-bell".as_slice(),
                b"alert-bell",
                b"alert-activity",
                b"alert-activity",
                b"alert-silence",
                b"alert-silence"
            ]
        );
        assert_eq!(check(fixture.borrow(), window), AlertFlags::all());
        assert_eq!(&S::tags(fixture.borrow())[6..], [b"alert-bell".as_slice(), b"alert-bell"]);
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
        let fixture = ServerFixture::with_sinks(&RECORD_SINKS);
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
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"alert-bell", SinkKind::HookEvent);
        assert_eq!(check(fixture.borrow(), window), AlertFlags::BELL | AlertFlags::SILENCE);
        let notifications: Vec<_> = S::observations(fixture.borrow())
            .into_iter()
            .map(|mut record| {
                record
                    .remove(b"event".as_slice())
                    .unwrap()
            })
            .collect();
        assert_eq!(notifications, [b"alert-bell"]);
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
        use tokio::runtime;
        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let mux = server.mux();
            let window = notification
                .data()
                .window_key(b"window")
                .unwrap();
            assert_eq!(
                mux.mux()
                    .alerts()
                    .queued_window(0),
                Some(window),
                "delivery must precede dequeue"
            );
            mux.with_registry(|registry| {
                assert!(
                    registry
                        .window(window)
                        .unwrap()
                        .flags()
                        .contains(WindowFlags::BELL)
                );
                let expected: usize = String::from_utf8(S::observer_value(server, b"@queue-pins"))
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .pins
                        > expected,
                    "queue pin released before delivery"
                );
            });
            S::record_tag(server, b"delivered");
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let runtime = runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let fixture = ServerFixture::with_sinks(&SINKS);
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
                .set_number(b"monitor-silence", 2);
        });
        let pins = mux.with_registry(|registry| {
            registry
                .window_usage(window)
                .unwrap()
                .pins
        });
        let alerts = Alerts::new(mux);
        S::set_observer_value(
            fixture.borrow(),
            b"@queue-pins",
            pins.to_string()
                .as_bytes(),
        );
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
        .add_sink(b"alert-bell", SinkKind::HookEvent);
        dispatch(fixture.borrow());
        assert!(!S::tags(fixture.borrow()).is_empty());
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
            assert_eq!(window.flags() & WindowFlags::ALERTFLAGS, WindowFlags::empty());
        });
        assert_eq!(state.queued_window(0), None);
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Role, DeadlineKind::AlertsDispatch)
        );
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
        alerts.reset_all();
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert)
        );
    }

    /// Real output diagnostics witness each link's notice, then each client's bell before its message.
    #[test]
    fn per_link_delivery_keeps_notice_bell_message_and_client_accept_order() {
        use std::env;

        use bstr::BString;
        use soma_config::options::option_def::OptionDef;
        use soma_platform::log::log_bytes::LogBytes;
        use soma_platform::log::logger::{log_add_level, log_close, log_open};
        use soma_test_harness::child_run::{child_log, new_run_root, run_child};
        use soma_tty::client_terminal::ClientTerminal;
        use soma_tty::term::{self, TermDiscoveryInput};

        use crate::window_lifecycle;

        const CHILD_ENV: &str = "SOMA_ALERT_ORDER_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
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
        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            for field in notification
                .data()
                .public_fields()
            {
                if field.name() == b"window_index" {
                    let value = field.render(server.events());
                    soma_platform::log_debug!("alert witness {}", LogBytes::new(&value));
                }
            }
            server
                .clients()
                .with_clients(|clients| {
                    for key in clients.client_keys() {
                        let client = clients
                            .client(key)
                            .unwrap();
                        if client.session_key()
                            == notification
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
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = ServerFixture::with_sinks(&SINKS);
        let mux = fixture
            .borrow()
            .mux();
        let globals = mux.globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(OptionDef::find(b"message-limit").unwrap(), None);
        let (window, session, _) = linked_window(fixture.borrow());
        let other = S::session(fixture.borrow(), b"other");
        let link = mux.with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .add_winlink(other, 2)
                .unwrap()
        });
        window_lifecycle::set_link_window(fixture.borrow(), link, window);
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
                    let mut terminal = ClientTerminal::new();
                    let discovery = term::tty_term_create(
                        fixture
                            .borrow()
                            .clients()
                            .tty(),
                        &mut terminal,
                        TermDiscoveryInput {
                            client_name: name,
                            name: b"alert-test",
                            capabilities: &[
                                BString::from(b"clear=CLEAR"),
                                BString::from(b"cup=CUP"),
                                BString::from(b"bel=BELL"),
                            ],
                            colorterm: None,
                            configured_features: Vec::new(),
                            overrides: Vec::new(),
                        },
                    );
                    clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut()
                        .install_term(
                            discovery
                                .term
                                .unwrap(),
                        );
                });
        }
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"alert-bell", SinkKind::HookEvent);
        // Only bell is checked here so later rules cannot obscure the per-link witness.
        check_rule(fixture.borrow(), window, &ALERT_RULES[0], &mut MuxEffects::new());
        log_close();
    }

    /// A synchronous subscriber may mark the session alerted; the caller must recheck after delivery.
    #[test]
    fn reentrant_notice_suppresses_the_outer_message() {
        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let session = notification
                .data()
                .session_key(b"session")
                .unwrap();
            Alerts::new(server.mux()).mark_alerted(session);
            S::record_tag(server, notification.name());
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = ServerFixture::with_sinks(&SINKS);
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
        Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        )
        .add_sink(b"alert-bell", SinkKind::HookEvent);
        check_rule(fixture.borrow(), window, &ALERT_RULES[0], &mut MuxEffects::new());
        assert_eq!(S::tags(fixture.borrow()), [b"alert-bell", b"alert-bell"]);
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
