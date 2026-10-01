use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::app::server_client::dispatch_client_tty_output;
use crate::config::options::{OptionOwner, number as option_number};
use crate::mux::model::{SessionKey, WinLinkKey, WindowKey};
use crate::mux::window::WinLink;
use crate::mux::window::window_remove_ref;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::tty::TtyCode;
use crate::terminal::tty::TtyOutputCommand;
use crate::ui::status::status_message_set;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

use crate::events::{Events, Notification, NotificationData};
use smallvec::SmallVec;

pub const ALERT_ANY: i32 = 1;
pub const ALERT_CURRENT: i32 = 2;
pub const ALERT_OTHER: i32 = 3;
pub const VISUAL_OFF: i32 = 0;
pub const VISUAL_BOTH: i32 = 2;
pub const WINDOW_BELL: i32 = 0x1;
pub const WINDOW_ACTIVITY: i32 = 0x2;
pub const WINDOW_SILENCE: i32 = 0x4;
pub const WINDOW_ALERTFLAGS: i32 = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
use crate::mux::session::SessionFlags;

bitflags::bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct AlertFlags: i32 {
        const BELL = WINDOW_BELL;
        const ACTIVITY = WINDOW_ACTIVITY;
        const SILENCE = WINDOW_SILENCE;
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

pub(crate) fn alerts_handle_silence_due(core: &CoreState, key: WindowKey, due: DueDeadline) {
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowSilenceAlert {
        return;
    }
    core.with_registry(|registry| {
        let window = registry
            .window(key)
            .expect("silence alert window is registered");
        crate::log_debug!(
            "@{} alerts timer expired",
            window
                .id
                .get()
        );
    });
    Alerts::new(core).queue(key, AlertFlags::SILENCE);
}
pub(crate) fn alerts_handle_dispatch_due(core: &CoreState, due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::AlertsDispatch {
        return;
    }
    Alerts::new(core).dispatch();
}

pub fn alerts_check_session(core: &CoreState, key: SessionKey) {
    let windows: SmallVec<[WindowKey; 4]> = core.with_registry(|registry| {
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
        Alerts::new(core).check(window);
    }
}
pub fn alerts_reset_all(core: &CoreState) {
    let windows: SmallVec<[WindowKey; 8]> = core.with_registry(|registry| {
        std::iter::successors(registry.first_window_key(), |&key| {
            let window = registry
                .window_storage(key)
                .expect("indexed window is registered");
            registry.next_window_key(window.id)
        })
        .collect()
    });
    for key in windows {
        Alerts::new(core).reset(key);
    }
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

    /// Restarts the window's silence timer and clears its pending silence flag.
    pub(crate) fn reset(&self, key: WindowKey) {
        let core = self.core;
        let (id, order) = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("alert window is registered");
            window.flags &= !WINDOW_SILENCE;
            (window.id, window.silence_deadline_order)
        });
        let owner = DeadlineOwner::Window(key);
        core.disarm(owner, DeadlineKind::WindowSilenceAlert);
        let delay = option_number(core, OptionOwner::Window(key), b"monitor-silence") as u64;
        crate::log_debug!("@{} alerts timer reset {}", id.get(), delay as u32);
        if delay == 0 {
            return;
        }
        let order = order.expect("registered window has no silence deadline order");
        if core
            .try_arm(owner, DeadlineKind::WindowSilenceAlert, order, Instant::now() + Duration::from_secs(delay))
            .is_err()
        {
            crate::fatalx!("out of memory");
        }
    }

    /// Records alert flags and queues one retained window for this turn's dispatch.
    pub(crate) fn queue(&self, key: WindowKey, flags: AlertFlags) {
        let core = self.core;
        self.reset(key);
        let (id, is_queued, added_flags) = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("alert window is registered");
            let added_flags = window.flags & flags.bits() != flags.bits();
            if added_flags {
                window.flags |= flags.bits();
            }
            (window.id, window.alerts_queued, added_flags)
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
                queue
                    .try_reserve(1)
                    .unwrap_or_else(|_| crate::fatalx!("out of memory"));
                queue.push_back(key);
            });
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(key)
                    .expect("alert window is registered")
                    .alerts_queued = true;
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
        let order = core
            .role_deadline_order(DeadlineKind::AlertsDispatch)
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
        if core
            .try_arm(DeadlineOwner::Role, DeadlineKind::AlertsDispatch, order, Instant::now())
            .is_err()
        {
            crate::fatalx!("out of memory");
        }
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
                window.alerts_queued = false;
                window.flags &= !WINDOW_ALERTFLAGS;
                window.id
            });
            crate::log_debug!("@{} alerts check, alerts {:#x}", id.get(), alerts.bits());
            let removed = core.with_alert_state(|state| {
                state
                    .queued_windows
                    .borrow_mut()
                    .pop_front()
            });
            debug_assert_eq!(removed, Some(key));
            window_remove_ref(core, key, b"alerts_dispatch");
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
            AlertFlags::from_bits_retain(window.flags).contains(rule.flag)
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
                    .flags
                    .remove(SessionFlags::ALERTED);
            }
            winlinks
        });
        for winlink in winlinks {
            let target = core.with_registry_mut(|registry| {
                let link = registry.winlink(winlink)?;
                if !rule.repeats
                    && link.flags
                        & rule
                            .flag
                            .bits()
                        != 0
                {
                    return None;
                }
                let session_key = link.session_key()?;
                let session = registry.session(session_key)?;
                let is_current = session.current_key() == Some(winlink);
                let mark_status = !is_current || session.attached == 0;
                if mark_status {
                    registry
                        .winlink_mut(winlink)
                        .expect("selected alert link is registered")
                        .flags |= rule
                        .flag
                        .bits();
                }
                Some((session_key, mark_status))
            });
            let Some((session, mark_status)) = target else { continue };
            if mark_status {
                crate::app::server_actions::ServerActions::new(core).status_session(session);
            }
            let action = option_number(core, OptionOwner::Session(session), rule.action);
            let is_current = core.with_registry(|registry| {
                registry
                    .session(session)
                    .is_some_and(|session| session.current_key() == Some(winlink))
            });
            let applies = match action {
                value if value == i64::from(ALERT_ANY) => true,
                value if value == i64::from(ALERT_CURRENT) => is_current,
                value if value == i64::from(ALERT_OTHER) => !is_current,
                _ => false,
            };
            if !applies {
                continue;
            }
            Events::new(core).fire((rule.notification)(NotificationData::for_winlink_key(core, winlink)));
            let needs_message = core.with_registry_mut(|registry| {
                let Some(session) = registry.session_mut(session) else {
                    return false;
                };
                if session
                    .flags
                    .contains(SessionFlags::ALERTED)
                {
                    return false;
                }
                session
                    .flags
                    .insert(SessionFlags::ALERTED);
                true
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
            Some((session, link.idx, is_current))
        });
        let Some((session, window_index, is_current)) = target else {
            return;
        };
        let visual = option_number(core, OptionOwner::Session(session), rule.visual);
        let clients = core.with_registry(|registry| {
            let keys = registry.client_keys();
            let mut clients = SmallVec::<[_; 4]>::new();
            for key in keys {
                let client = registry
                    .client(key)
                    .expect("active client is registered");
                if client.session_key() == Some(session)
                    && !client
                        .flags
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
            if visual == i64::from(VISUAL_OFF) || visual == i64::from(VISUAL_BOTH) {
                dispatch_client_tty_output(core, key, TtyOutputCommand::Code(TtyCode::TTYC_BEL));
            }
            if visual == i64::from(VISUAL_OFF) {
                continue;
            }
            status_message_set(core, Some(key), -1, 1, 0, 0, |message| {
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
    use crate::mux::window::window_empty;
    use crate::runtime::slots::GenerationalKey;
    use std::sync::{Arc, Mutex};

    use super::*;

    fn linked_window(core: &CoreState) -> (WindowKey, SessionKey, [WinLinkKey; 2]) {
        let session = crate::mux::session::fixtures::register_session(core, 1, b"alerts", 1);
        core.with_registry_mut(|registry| {
            let mut window = Box::new(window_empty());
            window.model = Some(core.handle());
            window.id = registry.allocate_window_id();
            window.flags = WINDOW_ALERTFLAGS;
            for rule in &ALERT_RULES {
                window
                    .options
                    .set_number(rule.monitor, 1);
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session
                    .options
                    .set_number(rule.action, i64::from(ALERT_ANY));
                session
                    .options
                    .set_number(rule.visual, i64::from(VISUAL_OFF));
            }
            let window = registry
                .try_insert_window(window)
                .unwrap_or_else(|_| panic!("window fixture"));
            registry
                .window_mut(window)
                .unwrap()
                .key = Some(window);
            registry.index_window(window);
            let links = [0, 1].map(|index| {
                let link = Box::new(WinLink {
                    idx: index,
                    model: core.handle(),
                    key: None,
                    session,
                    window_key: Some(window),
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
                    .window_mut(window)
                    .unwrap()
                    .winlinks
                    .push(key);
                registry
                    .session_mut(session)
                    .unwrap()
                    .windows
                    .insert(index, key);
                registry
                    .retain_window_link(window)
                    .unwrap();
                key
            });
            (window, session, links)
        })
    }

    mod session_flags {
        use super::*;

        /// Given a shared window in two sessions, when each alert is checked,
        /// then an attached current link stays clear while a detached current link is marked.
        #[test]
        fn shared_window_flags_follow_each_sessions_attachment() {
            // Given
            let core = crate::app::core::test_core();
            let (window, attached_session, links) = linked_window(&core);
            let detached_session = crate::mux::session::fixtures::register_session(&core, 2, b"detached", 1);
            let detached_link = core.with_registry_mut(|registry| {
                let link = Box::new(WinLink {
                    idx: 0,
                    model: core.handle(),
                    key: None,
                    session: detached_session,
                    window_key: Some(window),
                    flags: 0,
                });
                let key = registry
                    .try_insert_winlink(link)
                    .unwrap_or_else(|_| panic!("detached link fixture"));
                registry
                    .winlink_mut(key)
                    .unwrap()
                    .key = Some(key);
                registry
                    .window_mut(window)
                    .unwrap()
                    .winlinks
                    .push(key);
                registry
                    .retain_window_link(window)
                    .unwrap();
                let session = registry
                    .session_mut(detached_session)
                    .unwrap();
                session
                    .windows
                    .insert(0, key);
                session.curw = Some(key);
                for rule in &ALERT_RULES {
                    session
                        .options
                        .set_number(rule.action, 0);
                }
                let session = registry
                    .session_mut(attached_session)
                    .unwrap();
                session.curw = Some(links[0]);
                session.attached = 1;
                for rule in &ALERT_RULES {
                    session
                        .options
                        .set_number(rule.action, 0);
                }
                key
            });

            // When
            let fired = Alerts::new(&core).check(window);

            // Then
            assert_eq!(fired, AlertFlags::all(), "{fired:?}");
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .winlink(links[0])
                        .unwrap()
                        .flags
                        & WINDOW_ALERTFLAGS,
                    0
                );
                assert_eq!(
                    registry
                        .winlink(links[1])
                        .unwrap()
                        .flags
                        & WINDOW_ALERTFLAGS,
                    WINDOW_ALERTFLAGS
                );
                assert_eq!(
                    registry
                        .winlink(detached_link)
                        .unwrap()
                        .flags
                        & WINDOW_ALERTFLAGS,
                    WINDOW_ALERTFLAGS
                );
            });
        }
    }

    #[test]
    fn alert_rules_keep_order_repeat_bells_and_suppress_existing_activity_and_silence() {
        let core = crate::app::core::test_core();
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
                        .flags
                        & WINDOW_ALERTFLAGS,
                    WINDOW_ALERTFLAGS
                );
            }
        });
    }

    #[test]
    fn disabled_monitor_and_current_only_action_keep_existing_alert_semantics() {
        let core = crate::app::core::test_core();
        let (window, session, links) = linked_window(&core);
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .options
                .set_number(b"monitor-activity", 0);
            let session = registry
                .session_mut(session)
                .unwrap();
            session.curw = Some(links[0]);
            session
                .options
                .set_number(b"bell-action", i64::from(ALERT_CURRENT));
            session
                .options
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
                        .flags
                        & crate::mux::session::WINLINK_ACTIVITY,
                    0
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
        let core = crate::app::core::test_core();
        let (window, _, _) = linked_window(&core);
        let order = core
            .allocate_deadline_order()
            .unwrap();
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            window.silence_deadline_order = Some(order);
            window
                .options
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
            assert!(!window.alerts_queued);
            assert_eq!(window.flags & WINDOW_ALERTFLAGS, 0);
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
                .options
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
