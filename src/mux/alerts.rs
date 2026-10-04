use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::app::server_client::dispatch_client_tty_output;
use crate::config::options::{OptionOwner, number as option_number};
use crate::mux::model::{SessionKey, WinLinkKey, WindowKey};
use crate::mux::window::{WinLink, WinLinkFlags, WindowFlags};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::tty::TtyCode;
use crate::terminal::tty::TtyOutputCommand;
use crate::ui::status::status_message_plain;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

use crate::events::{Events, Notification, NotificationData};
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlertAction {
    Off,
    Any,
    Current,
    Other,
}

impl From<i64> for AlertAction {
    fn from(value: i64) -> Self {
        match value {
            1 => Self::Any,
            2 => Self::Current,
            3 => Self::Other,
            _ => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VisualAlert {
    Off,
    On,
    Both,
}

impl From<i64> for VisualAlert {
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Off,
            2 => Self::Both,
            _ => Self::On,
        }
    }
}

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct AlertFlags: i32 {
        const BELL = WindowFlags::BELL.bits();
        const ACTIVITY = WindowFlags::ACTIVITY.bits();
        const SILENCE = WindowFlags::SILENCE.bits();
    }
}

struct AlertRule {
    flag: AlertFlags,
    monitor: &'static [u8],
    action: &'static [u8],
    visual: &'static [u8],
    message: &'static [u8],
    notification: fn(Box<NotificationData>) -> Notification,
    repeats: bool,
}

const ALERT_RULES: [AlertRule; 3] = [
    AlertRule {
        flag: AlertFlags::BELL,
        monitor: b"monitor-bell",
        action: b"bell-action",
        visual: b"visual-bell",
        message: b"Bell",
        notification: Notification::AlertBell,
        repeats: true,
    },
    AlertRule {
        flag: AlertFlags::ACTIVITY,
        monitor: b"monitor-activity",
        action: b"activity-action",
        visual: b"visual-activity",
        message: b"Activity",
        notification: Notification::AlertActivity,
        repeats: false,
    },
    AlertRule {
        flag: AlertFlags::SILENCE,
        monitor: b"monitor-silence",
        action: b"silence-action",
        visual: b"visual-silence",
        message: b"Silence",
        notification: Notification::AlertSilence,
        repeats: false,
    },
];

#[derive(Default)]
pub(crate) struct AlertState {
    fired: Cell<bool>,
    queued_windows: RefCell<VecDeque<WindowKey>>,
}

/// Window alert scheduling and per-session delivery over one role root.
#[derive(Clone, Copy)]
pub(crate) struct Alerts<'a> {
    core: &'a CoreState,
}

impl<'a> Alerts<'a> {
    /// Borrows the role root for alert scheduling and delivery.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Queues silence only for this window's silence deadline.
    pub(crate) fn handle_silence_due(&self, key: WindowKey, due: DueDeadline) {
        if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowSilenceAlert {
            return;
        }
        self.core
            .with_registry(|registry| {
                let window = registry
                    .window(key)
                    .expect("silence alert window is registered");
                crate::log_debug!(
                    "@{} alerts timer expired",
                    window
                        .id()
                        .get()
                );
            });
        self.queue(key, AlertFlags::SILENCE);
    }

    /// Dispatches queued alerts only for the role's alert deadline.
    pub(crate) fn handle_dispatch_due(&self, due: DueDeadline) {
        if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::AlertsDispatch {
            return;
        }
        self.dispatch();
    }

    /// Checks a session's window snapshot without retaining a borrow across delivery.
    pub(crate) fn check_session(&self, key: SessionKey) {
        let windows: SmallVec<[WindowKey; 4]> = self
            .core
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
            self.check(window);
        }
    }

    /// Restarts silence monitoring for every indexed window.
    pub(crate) fn reset_all(&self) {
        let windows: SmallVec<[WindowKey; 8]> = self
            .core
            .with_registry(|registry| {
                std::iter::successors(registry.first_window_key(), |&key| {
                    let window = registry
                        .window_storage(key)
                        .expect("indexed window is registered");
                    registry.next_window_key(window.id())
                })
                .collect()
            });
        for key in windows {
            self.reset(key);
        }
    }

    /// Restarts the window's silence timer and clears its pending silence flag.
    pub(crate) fn reset(&self, key: WindowKey) {
        let core = self.core;
        let (id, order) = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("alert window is registered");
            window.clear_silence();
            (window.id(), window.silence_deadline_order())
        });
        let owner = DeadlineOwner::Window(key);
        core.disarm(owner, DeadlineKind::WindowSilenceAlert);
        let delay = option_number(core, OptionOwner::Window(key), b"monitor-silence") as u64;
        crate::log_debug!("@{} alerts timer reset {}", id.get(), delay as u32);
        if delay == 0 {
            return;
        }
        let order = order.expect("registered window has no silence deadline order");
        core.arm(owner, DeadlineKind::WindowSilenceAlert, order, Instant::now() + Duration::from_secs(delay));
    }

    /// Records alert flags and queues one retained window for this turn's dispatch.
    pub(crate) fn queue(&self, key: WindowKey, flags: AlertFlags) {
        let core = self.core;
        self.reset(key);
        let (id, is_queued, added_flags) = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("alert window is registered");
            let added_flags = !window
                .flags()
                .contains(WindowFlags::from(flags));
            if added_flags {
                window.add_alerts(flags);
            }
            (window.id(), window.alerts_queued(), added_flags)
        });
        if added_flags {
            crate::log_debug!("@{} alerts flags added {:#x}", id.get(), flags.bits());
        }
        let is_enabled = ALERT_RULES
            .iter()
            .any(|rule| {
                flags.contains(rule.flag) && option_number(core, OptionOwner::Window(key), rule.monitor) != 0
            });
        if !is_enabled {
            return;
        }
        if !is_queued {
            core.with_alert_state(|state| {
                let mut queue = state
                    .queued_windows
                    .borrow_mut();
                queue.push_back(key);
            });
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("alert window is registered")
                    .mark_alerts_queued();
                registry
                    .pin_window(key)
                    .unwrap_or_else(|_| crate::fatalx!("failed to pin window"));
            });
        }
        if core.with_alert_state(|state| {
            state
                .fired
                .get()
        }) {
            return;
        }
        crate::log_debug!("alerts check queued (by @{})", id.get());
        let order = core.role_deadline_order(DeadlineKind::AlertsDispatch);
        core.arm(DeadlineOwner::Role, DeadlineKind::AlertsDispatch, order, Instant::now());
        core.with_alert_state(|state| {
            state
                .fired
                .set(true)
        });
    }

    /// Checks queued windows in FIFO order, clearing flags only after notification delivery.
    pub(crate) fn dispatch(&self) {
        let core = self.core;
        let mut current = core.with_alert_state(|state| {
            state
                .queued_windows
                .borrow()
                .front()
                .copied()
        });
        while let Some(key) = current {
            // Capture C's SAFE-traversal successor before callbacks can append to the tail.
            let next = core.with_alert_state(|state| {
                state
                    .queued_windows
                    .borrow()
                    .get(1)
                    .copied()
            });
            let alerts = self.check(key);
            let id = core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("queued alert window is registered");
                window.finish_alerts();
                window.id()
            });
            crate::log_debug!("@{} alerts check, alerts {:#x}", id.get(), alerts.bits());
            let removed = core.with_alert_state(|state| {
                state
                    .queued_windows
                    .borrow_mut()
                    .pop_front()
            });
            debug_assert_eq!(removed, Some(key));
            core.windows()
                .release_window(key, b"alerts_dispatch");
            current = next;
        }
        core.with_alert_state(|state| {
            state
                .fired
                .set(false)
        });
    }

    /// Delivers enabled bell, activity and silence alerts in their fixed rule order.
    pub(crate) fn check(&self, window: WindowKey) -> AlertFlags {
        let mut fired = AlertFlags::empty();
        for rule in &ALERT_RULES {
            if self.check_rule(window, rule) {
                fired.insert(rule.flag);
            }
        }
        fired
    }

    fn check_rule(&self, window: WindowKey, rule: &AlertRule) -> bool {
        let core = self.core;
        let has_alert = core.with_registry(|registry| {
            let window = registry
                .window_storage(window)
                .expect("alert window is registered");
            window
                .flags()
                .contains(WindowFlags::from(rule.flag))
        });
        if !has_alert || option_number(core, OptionOwner::Window(window), rule.monitor) == 0 {
            return false;
        }
        let winlinks: SmallVec<[WinLinkKey; 4]> = core.with_registry_mut(|registry| {
            let window = registry
                .window_storage(window)
                .expect("alert window is registered");
            let winlinks: SmallVec<[WinLinkKey; 4]> = window
                .winlink_keys()
                .collect();
            for &key in &winlinks {
                let session = registry
                    .winlink(key)
                    .and_then(WinLink::session_key)
                    .expect("alert link has a session");
                registry
                    .session_mut(session)
                    .expect("alert session is registered")
                    .clear_alerted();
            }
            winlinks
        });
        for winlink in winlinks {
            let target = core.with_registry_mut(|registry| {
                let link = registry.winlink(winlink)?;
                if !rule.repeats
                    && link
                        .flags()
                        .intersects(WinLinkFlags::from(rule.flag))
                {
                    return None;
                }
                let session_key = link.session_key()?;
                let session = registry.session(session_key)?;
                let is_current = session.current_key() == Some(winlink);
                let mark_status = !is_current || session.attached() == 0;
                if mark_status {
                    registry
                        .winlink_mut(winlink)
                        .expect("selected alert link is registered")
                        .add_alerts(WinLinkFlags::from(rule.flag));
                }
                Some((session_key, mark_status))
            });
            let Some((session, mark_status)) = target else { continue };
            if mark_status {
                crate::app::server_actions::ServerActions::new(core).status_session(session);
            }
            let action = AlertAction::from(option_number(core, OptionOwner::Session(session), rule.action));
            let is_current = core.with_registry(|registry| {
                registry
                    .session(session)
                    .is_some_and(|session| session.current_key() == Some(winlink))
            });
            let applies = match action {
                AlertAction::Any => true,
                AlertAction::Current => is_current,
                AlertAction::Other => !is_current,
                AlertAction::Off => false,
            };
            if !applies {
                continue;
            }
            Events::new(core).fire((rule.notification)(NotificationData::for_winlink_key(core, winlink)));
            let needs_message = core.with_registry_mut(|registry| {
                let Some(session) = registry.session_mut(session) else {
                    return false;
                };
                session.mark_alerted()
            });
            if needs_message {
                self.set_message(winlink, rule);
            }
        }
        true
    }

    fn set_message(&self, winlink: WinLinkKey, rule: &AlertRule) {
        let core = self.core;
        let target = core.with_registry(|registry| {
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
        let visual = VisualAlert::from(option_number(core, OptionOwner::Session(session), rule.visual));
        let clients = core.with_registry(|registry| {
            let keys = registry.client_keys();
            let mut clients = SmallVec::<[_; 4]>::new();
            for key in keys {
                let client = registry
                    .client(key)
                    .expect("active client is registered");
                if client.session_key() == Some(session)
                    && !client
                        .flags()
                        .contains(ClientFlags::CONTROL)
                {
                    clients.push(key);
                }
            }
            clients
        });
        for key in clients {
            if !core.with_registry(|registry| {
                registry
                    .client(key)
                    .is_some()
            }) {
                continue;
            }
            if matches!(visual, VisualAlert::Off | VisualAlert::Both) {
                dispatch_client_tty_output(core, key, TtyOutputCommand::Code(TtyCode::TTYC_BEL));
            }
            if visual == VisualAlert::Off {
                continue;
            }
            status_message_plain(core, Some(key), |message| {
                message.bytes(rule.message);
                if is_current {
                    message.bytes(b" in current window");
                } else {
                    write!(message, " in window {window_index}");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::mux::model::SessionKey;
    use crate::mux::window::test_support::window as test_window;
    use crate::runtime::slots::GenerationalKey;
    use std::sync::{Arc, Mutex};

    use super::*;

    mod action_choices {
        use super::*;

        /// Given stored visual choices, when decoded, then off, on and both retain their option numbers.
        #[test]
        fn visual_choices_keep_the_option_mapping() {
            // When / Then
            for (number, expected) in [(0, VisualAlert::Off), (1, VisualAlert::On), (2, VisualAlert::Both)] {
                assert_eq!(VisualAlert::from(number), expected);
                assert_eq!(expected as i64, number);
            }
        }

        /// Given each action choice, when a shared window alerts, then notifications select the current link.
        #[test]
        fn action_choices_select_the_expected_links() {
            // Given
            for (action, expected) in [(0, vec![]), (1, vec![0, 1]), (2, vec![0]), (3, vec![1])] {
                let core = crate::app::core::test_support::test_core();
                let (window, session, links) = linked_window(&core);
                core.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(session)
                        .unwrap();
                    session.set_current_key(Some(links[0]));
                    session
                        .options_mut()
                        .set_number(b"bell-action", action);
                });
                let notifications = Arc::new(Mutex::new(Vec::new()));
                Events::new(&core).add_sink(b"alert-bell", {
                    let notifications = Arc::clone(&notifications);
                    move |context| {
                        let mut index = None;
                        context
                            .data()
                            .visit_public(context.core(), |name, value| {
                                if name == b"window_index".as_slice() {
                                    index = Some(value.to_vec());
                                }
                            });
                        notifications
                            .lock()
                            .unwrap()
                            .push(index.unwrap());
                    }
                });

                // When
                Alerts::new(&core).check(window);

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
                    "action {action}"
                );
            }
        }
    }

    fn linked_window(core: &CoreState) -> (WindowKey, SessionKey, [WinLinkKey; 2]) {
        let session = crate::mux::session::fixtures::register_session(core, 1, b"alerts", 1);
        let window = core.with_registry_mut(|registry| {
            let mut window = Box::new(test_window(core, crate::geometry::Size::default()));
            window.add_alerts(AlertFlags::all());
            for rule in &ALERT_RULES {
                window
                    .options_mut()
                    .set_number(rule.monitor, 1);
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session
                    .options_mut()
                    .set_number(rule.action, 1);
                session
                    .options_mut()
                    .set_number(rule.visual, 0);
            }
            registry
                .window_registry_mut()
                .create_window(window)
        });
        let links = [0, 1].map(|index| {
            let key = core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(session, index)
                    .unwrap()
            });
            core.windows()
                .set_link_window(key, window);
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
            let core = crate::app::core::test_support::test_core();
            let (window, _, _) = linked_window(&core);
            let revision = crate::runtime::deadline::Deadlines::default().revision_cutoff();
            let due = DueDeadline {
                owner: DeadlineOwner::Role,
                kind: DeadlineKind::AlertsDispatch,
                revision,
            };

            // When
            Alerts::new(&core).handle_silence_due(window, due);
            Alerts::new(&core).handle_dispatch_due(DueDeadline {
                owner: DeadlineOwner::Window(window),
                ..due
            });

            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(window)
                    .unwrap();
                assert!(!window.alerts_queued(), "unrelated deadline queued the window");
                assert_eq!(window.flags() & WindowFlags::ALERTFLAGS, WindowFlags::ALERTFLAGS);
            });
        }

        /// Given a silence deadline, when dispatched, then the retained window is delivered and released once.
        #[test]
        fn silence_deadline_queues_and_dispatch_releases_the_window() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let (window, _, _) = linked_window(&core);
            let revision = crate::runtime::deadline::Deadlines::default().revision_cutoff();

            // When
            Alerts::new(&core).handle_silence_due(
                window,
                DueDeadline {
                    owner: DeadlineOwner::Window(window),
                    kind: DeadlineKind::WindowSilenceAlert,
                    revision,
                },
            );
            core.with_registry(|registry| {
                assert!(
                    registry
                        .window(window)
                        .unwrap()
                        .alerts_queued()
                )
            });
            Alerts::new(&core).handle_dispatch_due(DueDeadline {
                owner: DeadlineOwner::Role,
                kind: DeadlineKind::AlertsDispatch,
                revision,
            });

            // Then
            core.with_registry(|registry| {
                assert!(
                    !registry
                        .window(window)
                        .unwrap()
                        .alerts_queued()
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
            let core = crate::app::core::test_support::test_core();
            let (window, _, _) = linked_window(&core);
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .unwrap();
                window
                    .options_mut()
                    .set_number(b"monitor-silence", 0);
            });

            // When
            Alerts::new(&core).reset_all();

            // Then
            core.with_registry(|registry| {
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
            let core = crate::app::core::test_support::test_core();
            let (window, _, _) = linked_window(&core);
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .options_mut()
                    .set_number(b"monitor-silence", 0);
            });
            let alerts = Alerts::new(&core);

            // When
            alerts.queue(window, AlertFlags::BELL);
            alerts.queue(window, AlertFlags::ACTIVITY);

            // Then
            core.with_registry(|registry| {
                assert!(
                    registry
                        .window(window)
                        .unwrap()
                        .alerts_queued()
                );
                assert_eq!(
                    registry
                        .window_usage(window)
                        .unwrap()
                        .pins,
                    1
                );
            });
            alerts.dispatch();
            core.with_registry(|registry| {
                let state = registry
                    .window(window)
                    .unwrap();
                assert!(!state.alerts_queued());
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
            let core = crate::app::core::test_support::test_core();
            let (window, attached_session, links) = linked_window(&core);
            let detached_session = crate::mux::session::fixtures::register_session(&core, 2, b"detached", 1);
            let detached_link = core.with_registry_mut(|registry| {
                let key = registry
                    .winlinks_mut()
                    .add_winlink(detached_session, 0)
                    .unwrap();
                let session = registry
                    .session_mut(detached_session)
                    .unwrap();
                session.set_current_key(Some(key));
                for rule in &ALERT_RULES {
                    session
                        .options_mut()
                        .set_number(rule.action, 0);
                }
                let session = registry
                    .session_mut(attached_session)
                    .unwrap();
                session.set_current_key(Some(links[0]));
                session.note_attached_client();
                for rule in &ALERT_RULES {
                    session
                        .options_mut()
                        .set_number(rule.action, 0);
                }
                key
            });
            core.windows()
                .set_link_window(detached_link, window);

            // When
            let fired = Alerts::new(&core).check(window);
            Alerts::new(&core).check_session(attached_session);

            // Then
            assert_eq!(fired, AlertFlags::all(), "{fired:?}");
            core.with_registry(|registry| {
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
        let core = crate::app::core::test_support::test_core();
        let (window, session, links) = linked_window(&core);
        let notifications = Arc::new(Mutex::new(Vec::new()));
        for rule in &ALERT_RULES {
            let notifications = Arc::clone(&notifications);
            let name = (rule.notification)(NotificationData::new())
                .name()
                .to_vec();
            Events::new(&core).add_sink(&name, move |context| {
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
                context
                    .core()
                    .with_registry_mut(|registry| {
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
            });
        }
        assert_eq!(Alerts::new(&core).check(window), AlertFlags::all());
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
        assert_eq!(Alerts::new(&core).check(window), AlertFlags::all());
        assert_eq!(
            *notifications
                .lock()
                .unwrap(),
            [b"alert-bell".as_slice(), b"alert-bell"]
        );
        core.with_registry(|registry| {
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
        let core = crate::app::core::test_support::test_core();
        let (window, session, links) = linked_window(&core);
        core.with_registry_mut(|registry| {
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
        Events::new(&core).add_sink(b"alert-bell", {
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
        });
        assert_eq!(Alerts::new(&core).check(window), AlertFlags::BELL | AlertFlags::SILENCE);
        assert_eq!(
            *notifications
                .lock()
                .unwrap(),
            [b"alert-bell"]
        );
        core.with_registry(|registry| {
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
        let core = crate::app::core::test_support::test_core();
        let (window, _, _) = linked_window(&core);
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            assert!(
                window
                    .silence_deadline_order()
                    .is_some(),
                "created window has no silence order"
            );
            window
                .options_mut()
                .set_number(b"monitor-silence", 2);
        });
        let pins = core.with_registry(|registry| {
            registry
                .window_usage(window)
                .unwrap()
                .pins
        });
        let alerts = Alerts::new(&core);
        alerts.queue(window, AlertFlags::BELL);
        alerts.queue(window, AlertFlags::ACTIVITY);
        assert!(core.is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert));
        assert!(core.is_armed(DeadlineOwner::Role, DeadlineKind::AlertsDispatch));
        assert_eq!(
            core.with_registry(|registry| registry
                .window_usage(window)
                .unwrap()
                .pins),
            pins + 1
        );
        assert_eq!(
            core.with_alert_state(|state| state
                .queued_windows
                .borrow()
                .len()),
            1
        );
        core.disarm(DeadlineOwner::Role, DeadlineKind::AlertsDispatch);
        alerts.dispatch();
        assert_eq!(
            core.with_registry(|registry| registry
                .window_usage(window)
                .unwrap()
                .pins),
            pins
        );
        core.with_registry(|registry| {
            let window = registry
                .window(window)
                .unwrap();
            assert!(!window.alerts_queued());
            assert_eq!(
                window.flags() & crate::mux::window::WindowFlags::ALERTFLAGS,
                crate::mux::window::WindowFlags::empty()
            );
        });
        assert!(!core.with_alert_state(|state| {
            state
                .fired
                .get()
        }));
        assert!(core.is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert));
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .options_mut()
                .set_number(b"monitor-silence", 0);
        });
        alerts.reset(window);
        assert!(!core.is_armed(DeadlineOwner::Window(window), DeadlineKind::WindowSilenceAlert));
    }

    #[test]
    fn alert_schedule_state_is_fifo_and_role_local() {
        let first = CoreState::new();
        let second = CoreState::new();
        let first_window = WindowKey::from_parts(1, 1).unwrap();
        let second_window = WindowKey::from_parts(2, 1).unwrap();

        {
            first.with_alert_state(|state| {
                state
                    .fired
                    .set(true);
                state
                    .queued_windows
                    .borrow_mut()
                    .extend([first_window, second_window]);
            });
            assert!(first.with_alert_state(|state| {
                state
                    .fired
                    .get()
            }));
            assert!(!second.with_alert_state(|state| {
                state
                    .fired
                    .get()
            }));
            assert_eq!(
                first.with_alert_state(|state| state
                    .queued_windows
                    .borrow_mut()
                    .pop_front()),
                Some(first_window)
            );
            assert_eq!(
                first.with_alert_state(|state| state
                    .queued_windows
                    .borrow_mut()
                    .pop_front()),
                Some(second_window)
            );
        }
    }
}
