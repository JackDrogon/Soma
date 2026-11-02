use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::iter;
use std::time::Duration;

use smallvec::SmallVec;
use soma_config::option_choices::AlertAction;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::invalidation::Invalidation;
use soma_id::model_key::{SessionKey, WinLinkKey, WindowKey};
use soma_timer::deadlines::DeadlineDispatchOrder;

use crate::mux_borrow::MuxBorrow;
use crate::mux_effects::{MuxEffect, MuxEffects, MuxNotice};
use crate::mux_timer::{MuxDue, MuxTimer, MuxTimerOwner, MuxTimers};
use crate::options::option_views::OptionViews;
use crate::window::flags::{WinLinkFlags, WindowFlags};
use crate::window::win_link::WinLink;

bitflags::bitflags! {
    /// Pending bell, activity, and silence kinds using tmux's `WINDOW_ALERTFLAGS` bits.
    /// These values describe window state; queueing, pins, and per-link delivery are separate.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct AlertFlags: i32 {
        /// Records a pending terminal bell using tmux's `WINDOW_BELL` bit.
        const BELL = WindowFlags::BELL.bits();
        /// Records pending pane activity using tmux's `WINDOW_ACTIVITY` bit.
        const ACTIVITY = WindowFlags::ACTIVITY.bits();
        /// Records an expired silence interval using tmux's `WINDOW_SILENCE` bit.
        const SILENCE = WindowFlags::SILENCE.bits();
    }
}

/// The notification selected by one of the three fixed alert rules.
#[derive(Clone, Copy)]
pub enum AlertKind {
    /// Reports that a pane in the linked window rang the terminal bell.
    Bell,
    /// Reports monitored activity in the linked window.
    Activity,
    /// Reports that the linked window exceeded its configured inactivity interval.
    Silence,
}

/// Static policy shared by scheduling, domain steps and per-session delivery.
/// Option names, message bytes and notification kind describe the same rule; only bells repeat.
pub struct AlertRule {
    flag: AlertFlags,
    monitor: &'static [u8],
    action: &'static [u8],
    visual: &'static [u8],
    message: &'static [u8],
    notification: AlertKind,
    repeats: bool,
}

impl AlertRule {
    /// Returns the pending alert flag selected by this rule.
    pub fn flag(&self) -> AlertFlags {
        self.flag
    }

    /// Returns the session option selecting bell and message delivery.
    pub fn visual(&self) -> &'static [u8] {
        self.visual
    }

    /// Returns the message prefix displayed for this alert.
    pub fn message(&self) -> &'static [u8] {
        self.message
    }
}

/// Policies in tmux's delivery order: bell, activity, then silence; only bell alerts repeat.
pub const ALERT_RULES: [AlertRule; 3] = [
    AlertRule {
        flag: AlertFlags::BELL,
        monitor: b"monitor-bell",
        action: b"bell-action",
        visual: b"visual-bell",
        message: b"Bell",
        notification: AlertKind::Bell,
        repeats: true,
    },
    AlertRule {
        flag: AlertFlags::ACTIVITY,
        monitor: b"monitor-activity",
        action: b"activity-action",
        visual: b"visual-activity",
        message: b"Activity",
        notification: AlertKind::Activity,
        repeats: false,
    },
    AlertRule {
        flag: AlertFlags::SILENCE,
        monitor: b"monitor-silence",
        action: b"silence-action",
        visual: b"visual-silence",
        message: b"Silence",
        notification: AlertKind::Silence,
        repeats: false,
    },
];

/// Role-owned FIFO and dispatch marker; each queued window owns one pin through delivery.
#[derive(Default)]
pub struct AlertState {
    fired: Cell<bool>,
    queued_windows: RefCell<VecDeque<WindowKey>>,
    dispatch_order: Cell<Option<DeadlineDispatchOrder>>,
}

impl AlertState {
    /// The dispatch timer's rank, allocated on first use and kept across rearming like tmux's one static event.
    fn dispatch_order(&self, timers: MuxTimers<'_>) -> DeadlineDispatchOrder {
        if let Some(order) = self
            .dispatch_order
            .get()
        {
            return order;
        }
        let order = timers.new_order();
        self.dispatch_order
            .set(Some(order));
        order
    }

    /// Copies one queued identity without retaining a borrow across delivery.
    pub fn queued_window(&self, index: usize) -> Option<WindowKey> {
        self.queued_windows
            .borrow()
            .get(index)
            .copied()
    }

    /// Whether a dispatch has been scheduled and has not finished its captured traversal.
    pub(crate) fn is_fired(&self) -> bool {
        self.fired
            .get()
    }
}

/// Alert state and rule steps over live mux and runtime data.
/// Delivery belongs to the server use case and never runs inside a domain step.
#[derive(Clone, Copy)]
pub struct Alerts<'a> {
    input: MuxBorrow<'a>,
}

impl<'a> Alerts<'a> {
    /// Borrows live mux data and the role's persistent alert dispatch rank issuer.
    pub fn new(input: MuxBorrow<'a>) -> Self {
        Self {
            input,
        }
    }

    /// Queues silence only for this window's silence deadline.
    /// Port of `alerts_timer()`; unrelated deadlines do nothing. A matching owner must be live.
    pub fn handle_silence_due(&self, key: WindowKey, due: MuxDue) {
        if due.owner != MuxTimerOwner::Window(key) || due.kind != MuxTimer::WindowSilenceAlert {
            return;
        }
        self.input
            .with_registry(|registry| {
                let window = registry
                    .window(key)
                    .expect("silence alert window is registered");
                soma_log::log_debug!(
                    "@{} alerts timer expired",
                    window
                        .id()
                        .get()
                );
            });
        self.queue(key, AlertFlags::SILENCE);
    }

    /// Restarts silence monitoring for every indexed window in public window-ID order.
    /// Port of `alerts_reset_all()`.
    pub fn reset_all(&self) {
        let windows: SmallVec<[WindowKey; 8]> = self
            .input
            .with_registry(|registry| {
                iter::successors(registry.first_window_key(), |&key| {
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

    /// Restarts a live window's silence timer and clears only its pending silence flag.
    /// Port of `alerts_reset()`; zero `monitor-silence` disarms monitoring.
    pub(crate) fn reset(&self, key: WindowKey) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let (id, order) = input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(key)
                .expect("alert window is registered");
            window.clear_silence();
            (window.id(), window.silence_deadline_order())
        });
        let owner = MuxTimerOwner::Window(key);
        input
            .timers()
            .disarm(owner, MuxTimer::WindowSilenceAlert);
        let delay = options
            .at(OptionOwner::Window(key))
            .number(b"monitor-silence") as u64;
        soma_log::log_debug!("@{} alerts timer reset {}", id.get(), delay as u32);
        if delay == 0 {
            return;
        }
        let order = order.expect("registered window has no silence deadline order");
        let timers = input.timers();
        timers.arm(owner, MuxTimer::WindowSilenceAlert, order, timers.now() + Duration::from_secs(delay));
    }

    /// Records flags and queues one retained live window for this turn's dispatch.
    /// Port of `alerts_queue()`; silence resets even when disabled, and repeat queueing adds no pin.
    pub fn queue(&self, key: WindowKey, flags: AlertFlags) {
        self.reset(key);
        let (id, is_queued, added_flags) = self
            .input
            .with_registry_mut(|registry| {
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
            soma_log::log_debug!("@{} alerts flags added {:#x}", id.get(), flags.bits());
        }
        let options = OptionViews::new(
            self.input
                .mux(),
            self.input
                .globals(),
        );
        let is_enabled = ALERT_RULES
            .iter()
            .any(|rule| {
                flags.contains(rule.flag)
                    && options
                        .at(OptionOwner::Window(key))
                        .number(rule.monitor)
                        != 0
            });
        if !is_enabled {
            return;
        }
        let state = self
            .input
            .mux()
            .alerts();
        if !is_queued {
            state
                .queued_windows
                .borrow_mut()
                .push_back(key);
            self.input
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(key)
                        .expect("alert window is registered")
                        .mark_alerts_queued();
                    registry
                        .pin_window(key)
                        .unwrap_or_else(|_| soma_log::fatalx!("failed to pin window"));
                });
        }
        if state.is_fired() {
            return;
        }
        soma_log::log_debug!("alerts check queued (by @{})", id.get());
        let timers = self
            .input
            .timers();
        timers.arm(
            MuxTimerOwner::AlertQueue,
            MuxTimer::AlertsDispatch,
            state.dispatch_order(timers),
            timers.now(),
        );
        state
            .fired
            .set(true);
    }

    /// Tests pending flags and monitoring before session suppression is reset.
    pub fn rule_enabled(&self, window: WindowKey, rule: &AlertRule) -> bool {
        let has_alert = self
            .input
            .with_registry(|registry| {
                let window = registry
                    .window_storage(window)
                    .expect("alert window is registered");
                window
                    .flags()
                    .contains(WindowFlags::from(rule.flag))
            });
        let options = OptionViews::new(
            self.input
                .mux(),
            self.input
                .globals(),
        );
        has_alert
            && options
                .at(OptionOwner::Window(window))
                .number(rule.monitor)
                != 0
    }

    /// Captures link order and clears each linked session's suppression before delivery begins.
    /// Repeated links still clear the same session at each original traversal position.
    pub fn reset_session_alerts(&self, window: WindowKey) -> SmallVec<[WinLinkKey; 4]> {
        self.input
            .with_registry_mut(|registry| {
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
            })
    }

    /// Marks one eligible link, reads its action, then records its notice at the original effect point.
    /// Returns the notice's session for suppression recheck only after the caller flushes every effect.
    pub fn step_link(
        &self,
        winlink: WinLinkKey,
        rule: &AlertRule,
        effects: &mut MuxEffects,
    ) -> Option<SessionKey> {
        // Step 1: bells repeat; other rules skip existing flags before marking status.
        let (session, mark_status) = self
            .input
            .with_registry_mut(|registry| {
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
                let mark_status = session.current_key() != Some(winlink) || session.attached() == 0;
                if mark_status {
                    registry
                        .winlink_mut(winlink)
                        .expect("selected alert link is registered")
                        .add_alerts(WinLinkFlags::from(rule.flag));
                }
                Some((session_key, mark_status))
            })?;
        if mark_status {
            effects.push(MuxEffect::Invalidate(Invalidation::StatusSession(session)));
        }

        // Step 2: sample action before notice delivery; suppression must be rechecked afterwards.
        let options = OptionViews::new(
            self.input
                .mux(),
            self.input
                .globals(),
        );
        let action = AlertAction::from(
            options
                .at(OptionOwner::Session(session))
                .number(rule.action),
        );
        let is_current = self
            .input
            .with_registry(|registry| {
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
            return None;
        }
        effects.push(MuxEffect::Notice(MuxNotice::Alert {
            kind: rule.notification,
            winlink,
        }));
        Some(session)
    }

    /// Rechecks suppression after synchronous notification subscribers have returned.
    pub fn mark_alerted(&self, session: SessionKey) -> bool {
        self.input
            .with_registry_mut(|registry| {
                let Some(session) = registry.session_mut(session) else {
                    return false;
                };
                session.mark_alerted()
            })
    }

    /// Clears a delivered window's flags and removes its FIFO entry, without releasing its pin.
    /// The server must finish effects before this step, then release the pin through the window lifecycle.
    pub fn finish_alerts(&self, key: WindowKey, alerts: AlertFlags) {
        let id = self
            .input
            .with_registry_mut(|registry| {
                let window = registry
                    .window_mut(key)
                    .expect("queued alert window is registered");
                window.finish_alerts();
                window.id()
            });
        soma_log::log_debug!("@{} alerts check, alerts {:#x}", id.get(), alerts.bits());
        let state = self
            .input
            .mux()
            .alerts();
        let removed = state
            .queued_windows
            .borrow_mut()
            .pop_front();
        debug_assert_eq!(removed, Some(key));
    }

    /// Clears the role's pending marker only after the captured dispatch traversal has completed.
    pub fn finish_dispatch(&self) {
        let state = self
            .input
            .mux()
            .alerts();
        state
            .fired
            .set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{MuxFixture, issued_keys};

    /// Queueing and rearming alerts reuse the role rank without allocating a second order.
    #[test]
    fn queue_rearms_with_the_cached_role_order() {
        use soma_runtime::runtime_startup;

        use crate::test_fixtures;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = MuxFixture::bare();
        let window = test_fixtures::quiet_window(fixture.mux());
        let mux = fixture.mux();
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .options_mut()
                .set_number(b"monitor-bell", 1);
        });
        let timers = mux.timers();
        let alerts = Alerts::new(mux);

        for _ in 0..2 {
            alerts.queue(window, AlertFlags::BELL);
            assert!(timers.is_armed(MuxTimerOwner::AlertQueue, MuxTimer::AlertsDispatch));
            assert!(timers.disarm(MuxTimerOwner::AlertQueue, MuxTimer::AlertsDispatch));
            alerts.finish_dispatch();
        }
        // The window took ranks 1 to 3 and both queueings shared rank 4.
        assert_eq!(timers.new_order(), DeadlineDispatchOrder::new(5).unwrap());
    }

    #[test]
    fn alert_schedule_state_is_fifo_and_role_local() {
        let first = MuxFixture::bare();
        let second = MuxFixture::bare();
        let [first_window, second_window] = issued_keys::<WindowKey, 2>();
        let first = first
            .mux()
            .mux()
            .alerts();
        let second = second
            .mux()
            .mux()
            .alerts();
        first
            .fired
            .set(true);
        first
            .queued_windows
            .borrow_mut()
            .extend([first_window, second_window]);
        assert!(
            first
                .fired
                .get()
        );
        assert!(
            !second
                .fired
                .get()
        );
        assert_eq!(
            first
                .queued_windows
                .borrow_mut()
                .pop_front(),
            Some(first_window)
        );
        assert_eq!(
            first
                .queued_windows
                .borrow_mut()
                .pop_front(),
            Some(second_window)
        );
    }
}
