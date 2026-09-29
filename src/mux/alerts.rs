use crate::app::core::CoreHandle;
use crate::app::server::server_clients;
use crate::app::server_fn::server_status_session;
use crate::config::options::{OptionOwner, number as option_number};
use crate::mux::model::WindowKey;
pub use crate::mux::session::Session;

pub use crate::mux::window::{WinLink, Window};
use crate::mux::window::{
    window_add_ref, window_remove_ref, window_winlinks_first, window_winlinks_next, windows_first, windows_next,
    winlinks_first, winlinks_next,
};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::tty::TtyCode;
use crate::terminal::tty::tty_putcode;
use crate::ui::status::status_message_set;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

use crate::events::{Notification, NotificationData, events_fire};

pub const ALERT_ANY: i32 = 1;
pub const ALERT_CURRENT: i32 = 2;
pub const ALERT_OTHER: i32 = 3;
pub const VISUAL_OFF: i32 = 0;
pub const VISUAL_BOTH: i32 = 2;
pub const WINDOW_BELL: i32 = 0x1;
pub const WINDOW_ACTIVITY: i32 = 0x2;
pub const WINDOW_SILENCE: i32 = 0x4;
pub const WINDOW_ALERTFLAGS: i32 = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
use crate::mux::session::SessionFlags;

#[derive(Default)]
pub(crate) struct AlertState {
    fired: Cell<bool>,
    queued_windows: RefCell<VecDeque<WindowKey>>,
}

pub(crate) unsafe fn alerts_handle_silence_due(window_pointer: *mut Window, due: DueDeadline) {
    let Some(key) = (*window_pointer).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowSilenceAlert {
        return;
    }
    crate::log_debug!(
        "@{} alerts timer expired",
        (*window_pointer)
            .id
            .get()
    );
    alerts_queue(window_pointer, WINDOW_SILENCE);
}
pub(crate) unsafe fn alerts_handle_dispatch_due(model: CoreHandle, due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::AlertsDispatch {
        return;
    }
    let mut current_key = model
        .state()
        .with_alert_state(|state| {
            state
                .queued_windows
                .borrow()
                .front()
                .copied()
        });
    while let Some(key) = current_key {
        // C's SAFE traversal captures the next item before callbacks can append to the tail.
        let next_key = model
            .state()
            .with_alert_state(|state| {
                state
                    .queued_windows
                    .borrow()
                    .get(1)
                    .copied()
            });
        let window_pointer = alerts_find_window(model, key);
        let alerts = alerts_check_all(window_pointer);
        {
            let window = &mut *window_pointer;
            crate::log_debug!(
                "@{} alerts check, alerts {alerts:#x}",
                window
                    .id
                    .get()
            );
            window.alerts_queued = false;
        }
        let removed = model
            .state()
            .with_alert_state(|state| {
                state
                    .queued_windows
                    .borrow_mut()
                    .pop_front()
                    .expect("alert queue shortened during dispatch")
            });
        debug_assert_eq!(removed, key);
        (*window_pointer).flags &= !WINDOW_ALERTFLAGS;
        window_remove_ref(window_pointer, c"alerts_dispatch".as_ptr());
        current_key = next_key;
    }
    model
        .state()
        .with_alert_state(|state| {
            state
                .fired
                .set(false)
        });
}

unsafe fn alerts_find_window(model: CoreHandle, key: WindowKey) -> *mut Window {
    let window_pointer = model.with_registry(|registry| {
        registry
            .window_storage(key)
            .map(|window| (window as *const Window).cast_mut())
    });
    match window_pointer {
        Some(window_pointer) => window_pointer,
        None => crate::fatalx!("alert queue window is not registered"),
    }
}
unsafe fn alerts_action_applies(winlink_pointer: *mut WinLink, name: &[u8]) -> bool {
    let winlink = &*winlink_pointer;
    let session = &*winlink.session();
    let action = option_number(
        winlink
            .model
            .state(),
        OptionOwner::Session(winlink.session),
        name,
    ) as i32;
    if action == ALERT_ANY {
        return true;
    }
    if action == ALERT_CURRENT {
        return winlink_pointer == session.current();
    }
    if action == ALERT_OTHER {
        return winlink_pointer != session.current();
    }
    false
}
unsafe fn alerts_check_all(window_pointer: *mut Window) -> i32 {
    let mut alerts = alerts_check_bell(window_pointer);
    alerts |= alerts_check_activity(window_pointer);
    alerts |= alerts_check_silence(window_pointer);
    alerts
}
pub unsafe fn alerts_check_session(session_pointer: *mut Session) {
    let mut winlink_pointer = winlinks_first(&raw mut (*session_pointer).windows);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        alerts_check_all(winlink.window());
        winlink_pointer = winlinks_next(winlink_pointer);
    }
}
unsafe fn alerts_enabled(window: &Window, flags: i32) -> bool {
    let model = window.model();
    let owner = window.option_owner();
    if flags & WINDOW_BELL != 0 {
        if option_number(model.state(), owner, b"monitor-bell") != 0 {
            return true;
        }
    }
    if flags & WINDOW_ACTIVITY != 0 {
        if option_number(model.state(), owner, b"monitor-activity") != 0 {
            return true;
        }
    }
    if flags & WINDOW_SILENCE != 0 {
        if option_number(model.state(), owner, b"monitor-silence") != 0 {
            return true;
        }
    }
    false
}
pub unsafe fn alerts_reset_all() {
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        alerts_reset(&mut *window_pointer);
        window_pointer = windows_next(window_pointer);
    }
}
unsafe fn alerts_reset(window: &mut Window) {
    let model = window.model();
    let key = window
        .key
        .expect("registered window has no model key");
    let owner = DeadlineOwner::Window(key);
    window.flags &= !WINDOW_SILENCE;
    model.disarm(owner, DeadlineKind::WindowSilenceAlert);
    let delay = option_number(model.state(), OptionOwner::Window(key), b"monitor-silence") as u64;
    crate::log_debug!(
        "@{} alerts timer reset {}",
        window
            .id
            .get(),
        delay as u32
    );
    if delay != 0 {
        let order = window
            .silence_deadline_order
            .expect("registered window has no silence deadline order");
        if model
            .try_arm(owner, DeadlineKind::WindowSilenceAlert, order, Instant::now() + Duration::from_secs(delay))
            .is_err()
        {
            crate::fatalx!("out of memory");
        }
    }
}
pub unsafe fn alerts_queue(window_pointer: *mut Window, flags: i32) {
    alerts_reset(&mut *window_pointer);
    {
        let window = &mut *window_pointer;
        if window.flags & flags != flags {
            window.flags |= flags;
            crate::log_debug!(
                "@{} alerts flags added {flags:#x}",
                window
                    .id
                    .get()
            );
        }
    }
    if alerts_enabled(&*window_pointer, flags) {
        let model = (*window_pointer).model();
        if !(*window_pointer).alerts_queued {
            let key = (*window_pointer)
                .key
                .expect("registered window has no model key");
            model
                .state()
                .with_alert_state(|state| {
                    let mut queue = state
                        .queued_windows
                        .borrow_mut();
                    if queue
                        .try_reserve(1)
                        .is_err()
                    {
                        crate::fatalx!("out of memory");
                    }
                    (*window_pointer).alerts_queued = true;
                    queue.push_back(key);
                });
            window_add_ref(window_pointer, c"alerts_queue".as_ptr());
        }
        if !model
            .state()
            .with_alert_state(|state| {
                state
                    .fired
                    .get()
            })
        {
            crate::log_debug!(
                "alerts check queued (by @{})",
                (*window_pointer)
                    .id
                    .get()
            );
            let order = match model.role_deadline_order(DeadlineKind::AlertsDispatch) {
                Ok(order) => order,
                Err(_) => crate::fatalx!("out of memory"),
            };
            if model
                .try_arm(DeadlineOwner::Role, DeadlineKind::AlertsDispatch, order, Instant::now())
                .is_err()
            {
                crate::fatalx!("out of memory");
            }
            model
                .state()
                .with_alert_state(|state| {
                    state
                        .fired
                        .set(true)
                });
        }
    }
}
// Each check re-arms the per-session "alerted" latch for every session linking the window.
unsafe fn alerts_clear_session_alerted(window: *mut Window) {
    let mut winlink_pointer = window_winlinks_first(window);
    while let Some(winlink) = winlink_pointer.as_ref() {
        let session = &mut *winlink.session();
        session
            .flags
            .remove(SessionFlags::ALERTED);
        winlink_pointer = window_winlinks_next(window, winlink_pointer);
    }
}
unsafe fn alerts_check_bell(window_pointer: *mut Window) -> i32 {
    if !(*window_pointer).flags & WINDOW_BELL != 0 {
        return 0 as i32;
    }
    let window = &*window_pointer;
    let model = window.model();
    let owner = window.option_owner();
    if option_number(model.state(), owner, b"monitor-bell") == 0 {
        return 0 as i32;
    }
    alerts_clear_session_alerted(window_pointer);
    let mut winlink_pointer = window_winlinks_first(window_pointer);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        let session_pointer = winlink.session();
        let session = &*session_pointer;
        if session.current() != winlink_pointer || session.attached == 0 as u32 {
            (*winlink_pointer).flags |= WINLINK_BELL;
            server_status_session(session_pointer);
        }
        if alerts_action_applies(winlink_pointer, b"bell-action") {
            events_fire(Notification::AlertBell(NotificationData::for_winlink(&mut *winlink_pointer)));
            if !(*session_pointer)
                .flags
                .contains(SessionFlags::ALERTED)
            {
                (*session_pointer)
                    .flags
                    .insert(SessionFlags::ALERTED);
                alerts_set_message(winlink_pointer, b"Bell", b"visual-bell");
            }
        }
        winlink_pointer = window_winlinks_next(window_pointer, winlink_pointer);
    }
    WINDOW_BELL
}
unsafe fn alerts_check_activity(window_pointer: *mut Window) -> i32 {
    if !(*window_pointer).flags & WINDOW_ACTIVITY != 0 {
        return 0 as i32;
    }
    let window = &*window_pointer;
    let model = window.model();
    let owner = window.option_owner();
    if option_number(model.state(), owner, b"monitor-activity") == 0 {
        return 0 as i32;
    }
    alerts_clear_session_alerted(window_pointer);
    let mut winlink_pointer = window_winlinks_first(window_pointer);
    while !winlink_pointer.is_null() {
        if (*winlink_pointer).flags & WINLINK_ACTIVITY == 0 {
            let winlink = &*winlink_pointer;
            let session_pointer = winlink.session();
            let session = &*session_pointer;
            if session.current() != winlink_pointer || session.attached == 0 as u32 {
                (*winlink_pointer).flags |= WINLINK_ACTIVITY;
                server_status_session(session_pointer);
            }
            if alerts_action_applies(winlink_pointer, b"activity-action") {
                events_fire(Notification::AlertActivity(NotificationData::for_winlink(&mut *winlink_pointer)));
                if !(*session_pointer)
                    .flags
                    .contains(SessionFlags::ALERTED)
                {
                    (*session_pointer)
                        .flags
                        .insert(SessionFlags::ALERTED);
                    alerts_set_message(winlink_pointer, b"Activity", b"visual-activity");
                }
            }
        }
        winlink_pointer = window_winlinks_next(window_pointer, winlink_pointer);
    }
    WINDOW_ACTIVITY
}
unsafe fn alerts_check_silence(window_pointer: *mut Window) -> i32 {
    if !(*window_pointer).flags & WINDOW_SILENCE != 0 {
        return 0 as i32;
    }
    let window = &*window_pointer;
    let model = window.model();
    let owner = window.option_owner();
    if option_number(model.state(), owner, b"monitor-silence") == 0 {
        return 0 as i32;
    }
    alerts_clear_session_alerted(window_pointer);
    let mut winlink_pointer = window_winlinks_first(window_pointer);
    while !winlink_pointer.is_null() {
        if (*winlink_pointer).flags & WINLINK_SILENCE == 0 {
            let winlink = &*winlink_pointer;
            let session_pointer = winlink.session();
            let session = &*session_pointer;
            if session.current() != winlink_pointer || session.attached == 0 as u32 {
                (*winlink_pointer).flags |= WINLINK_SILENCE;
                server_status_session(session_pointer);
            }
            if alerts_action_applies(winlink_pointer, b"silence-action") {
                events_fire(Notification::AlertSilence(NotificationData::for_winlink(&mut *winlink_pointer)));
                if !(*session_pointer)
                    .flags
                    .contains(SessionFlags::ALERTED)
                {
                    (*session_pointer)
                        .flags
                        .insert(SessionFlags::ALERTED);
                    alerts_set_message(winlink_pointer, b"Silence", b"visual-silence");
                }
            }
        }
        winlink_pointer = window_winlinks_next(window_pointer, winlink_pointer);
    }
    WINDOW_SILENCE
}
unsafe fn alerts_set_message(winlink_pointer: *mut WinLink, alert_type: &[u8], option: &[u8]) {
    // Messaging clients changes neither the link nor its session.
    let winlink = &*winlink_pointer;
    let session_pointer = winlink.session();
    let session = &*session_pointer;
    let visual = option_number(
        winlink
            .model
            .state(),
        OptionOwner::Session(winlink.session),
        option,
    ) as i32;
    for client_pointer in server_clients!(snapshot) {
        if !((*client_pointer).session() != session_pointer
            || (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL))
        {
            if visual == VISUAL_OFF || visual == VISUAL_BOTH {
                tty_putcode(&raw mut (*client_pointer).tty, TtyCode::TTYC_BEL);
            }
            if visual != VISUAL_OFF {
                if session.current() == winlink_pointer {
                    status_message_set(client_pointer, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                        message.bytes(alert_type);
                        message.bytes(b" in current window");
                    });
                } else {
                    status_message_set(client_pointer, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                        message.bytes(alert_type);
                        write!(message, " in window {}", winlink.idx);
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::runtime::slots::GenerationalKey;

    use super::*;

    #[test]
    fn alert_schedule_state_is_fifo_and_role_local() {
        let first = CoreState::new();
        let second = CoreState::new();
        let first_handle = first.handle();
        let second_handle = second.handle();
        let first_window = WindowKey::from_parts(1, 1).unwrap();
        let second_window = WindowKey::from_parts(2, 1).unwrap();

        unsafe {
            first_handle
                .state()
                .with_alert_state(|state| {
                    state
                        .fired
                        .set(true);
                    state
                        .queued_windows
                        .borrow_mut()
                        .extend([first_window, second_window]);
                });
            assert!(
                first_handle
                    .state()
                    .with_alert_state(|state| {
                        state
                            .fired
                            .get()
                    })
            );
            assert!(
                !second_handle
                    .state()
                    .with_alert_state(|state| {
                        state
                            .fired
                            .get()
                    })
            );
            assert_eq!(
                first_handle
                    .state()
                    .with_alert_state(|state| state
                        .queued_windows
                        .borrow_mut()
                        .pop_front()),
                Some(first_window)
            );
            assert_eq!(
                first_handle
                    .state()
                    .with_alert_state(|state| state
                        .queued_windows
                        .borrow_mut()
                        .pop_front()),
                Some(second_window)
            );
        }
    }
}
