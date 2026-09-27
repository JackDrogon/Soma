use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::app::server_fn::server_status_session;
use crate::config::options::options_get_number;
pub use crate::mux::session::session;

pub use crate::mux::window::{window, winlink};
use crate::mux::window::{
    window_add_ref, window_remove_ref, window_winlinks_first, window_winlinks_next, windows_first, windows_next,
    winlinks_first, winlinks_next,
};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::tty::tty_code_code;
use crate::terminal::tty::tty_putcode;
use crate::ui::status::status_message_set;
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

use crate::events::events_fire_winlink;

use crate::app::log::{fatalx, log_debug};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqh_first: *mut window,
    pub tqh_last: *mut *mut window,
}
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
pub const CLIENT_CONTROL: i32 = 0x2000;
static mut alerts_fired: i32 = 0;
static mut alerts_list: C2Rust_Unnamed_35 = C2Rust_Unnamed_35 {
    tqh_first: ptr::null_mut(),
    tqh_last: ptr::null_mut(),
};
pub(crate) unsafe fn alerts_handle_silence_due(w: *mut window, due: DueDeadline) {
    let Some(key) = (*w).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowSilenceAlert {
        return;
    }
    log_debug(
        b"@%u alerts timer expired\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
    );
    alerts_queue(w, WINDOW_SILENCE);
}
pub(crate) unsafe fn alerts_handle_dispatch_due(due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::AlertsDispatch {
        return;
    }
    let mut window_pointer: *mut window = ptr::null_mut();
    let mut next_window_pointer: *mut window = ptr::null_mut();
    let mut alerts: i32 = 0;
    window_pointer = alerts_list.tqh_first;
    while !window_pointer.is_null() && {
        let window = &*window_pointer;
        next_window_pointer = window
            .alerts_entry
            .tqe_next;
        1 as i32 != 0
    } {
        alerts = alerts_check_all(window_pointer);
        let window = &mut *window_pointer;
        log_debug(
            b"@%u alerts check, alerts %#x\0".as_ptr() as *const ::core::ffi::c_char,
            window
                .id
                .get(),
            alerts,
        );
        window.alerts_queued = 0 as i32;
        if !window
            .alerts_entry
            .tqe_next
            .is_null()
        {
            let next_window = &mut *window
                .alerts_entry
                .tqe_next;
            next_window
                .alerts_entry
                .tqe_prev = window
                .alerts_entry
                .tqe_prev;
        } else {
            alerts_list.tqh_last = window
                .alerts_entry
                .tqe_prev;
        }
        *window
            .alerts_entry
            .tqe_prev = window
            .alerts_entry
            .tqe_next;
        window.flags &= !WINDOW_ALERTFLAGS;
        window_remove_ref(window_pointer, b"alerts_dispatch\0".as_ptr() as *const ::core::ffi::c_char);
        window_pointer = next_window_pointer;
    }
    alerts_fired = 0 as i32;
}
unsafe fn alerts_action_applies(winlink_pointer: *mut winlink, name: *const ::core::ffi::c_char) -> i32 {
    let winlink = &*winlink_pointer;
    let session = &*winlink.session();
    let action = options_get_number(session.options, name) as i32;
    if action == ALERT_ANY {
        return 1 as i32;
    }
    if action == ALERT_CURRENT {
        return (winlink_pointer == session.current()) as i32;
    }
    if action == ALERT_OTHER {
        return (winlink_pointer != session.current()) as i32;
    }
    return 0 as i32;
}
unsafe fn alerts_check_all(w: *mut window) -> i32 {
    let mut alerts: i32 = 0;
    alerts = alerts_check_bell(w);
    alerts |= alerts_check_activity(w);
    alerts |= alerts_check_silence(w);
    return alerts;
}
pub unsafe fn alerts_check_session(mut s: *mut session) {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        let winlink = &*wl;
        alerts_check_all(winlink.window());
        wl = winlinks_next(wl);
    }
}
unsafe extern "C" fn alerts_enabled(mut w: *mut window, mut flags: i32) -> i32 {
    if flags & WINDOW_BELL != 0 {
        if options_get_number((*w).options, b"monitor-bell\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
            return 1 as i32;
        }
    }
    if flags & WINDOW_ACTIVITY != 0 {
        if options_get_number((*w).options, b"monitor-activity\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
            return 1 as i32;
        }
    }
    if flags & WINDOW_SILENCE != 0 {
        if options_get_number((*w).options, b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char)
            != 0 as i64
        {
            return 1 as i32;
        }
    }
    return 0 as i32;
}
pub unsafe fn alerts_reset_all() {
    let mut w: *mut window = ptr::null_mut();
    w = windows_first();
    while !w.is_null() {
        alerts_reset(w);
        w = windows_next(w);
    }
}
unsafe extern "C" fn alerts_reset(mut w: *mut window) {
    let model = (*w)
        .model
        .expect("registered window has no model handle");
    let key = (*w)
        .key
        .expect("registered window has no model key");
    let owner = DeadlineOwner::Window(key);
    (*w).flags &= !WINDOW_SILENCE;
    model.disarm(owner, DeadlineKind::WindowSilenceAlert);
    let delay =
        options_get_number((*w).options, b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char) as u64;
    log_debug(
        b"@%u alerts timer reset %u\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        delay as u32,
    );
    if delay != 0 {
        let order = (*w)
            .silence_deadline_order
            .expect("registered window has no silence deadline order");
        model
            .try_arm(owner, DeadlineKind::WindowSilenceAlert, order, Instant::now() + Duration::from_secs(delay))
            .unwrap_or_else(|_| {
                fatalx(
                    b"out of memory\0"
                        .as_ptr()
                        .cast(),
                )
            });
    }
}
pub unsafe fn alerts_queue(mut w: *mut window, mut flags: i32) {
    alerts_reset(w);
    if (*w).flags & flags != flags {
        (*w).flags |= flags;
        log_debug(
            b"@%u alerts flags added %#x\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
            flags,
        );
    }
    if alerts_enabled(w, flags) != 0 {
        if (*w).alerts_queued == 0 {
            (*w).alerts_queued = 1 as i32;
            (*w).alerts_entry
                .tqe_next = ptr::null_mut();
            (*w).alerts_entry
                .tqe_prev = alerts_list.tqh_last;
            *alerts_list.tqh_last = w;
            alerts_list.tqh_last = &raw mut (*w)
                .alerts_entry
                .tqe_next;
            window_add_ref(w, b"alerts_queue\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if alerts_fired == 0 {
            log_debug(
                b"alerts check queued (by @%u)\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id
                    .get(),
            );
            let model = (*w)
                .model
                .expect("registered window has no model handle");
            let order = model
                .role_deadline_order(DeadlineKind::AlertsDispatch)
                .unwrap_or_else(|_| {
                    fatalx(
                        b"out of memory\0"
                            .as_ptr()
                            .cast(),
                    )
                });
            model
                .try_arm(DeadlineOwner::Role, DeadlineKind::AlertsDispatch, order, Instant::now())
                .unwrap_or_else(|_| {
                    fatalx(
                        b"out of memory\0"
                            .as_ptr()
                            .cast(),
                    )
                });
            alerts_fired = 1 as i32;
        }
    }
}
// Each check re-arms the per-session "alerted" latch for every session linking the window.
unsafe fn alerts_clear_session_alerted(window: *mut window) {
    let mut winlink = window_winlinks_first(window);
    while let Some(link) = winlink.as_ref() {
        let session = &mut *link.session();
        session
            .flags
            .remove(SessionFlags::ALERTED);
        winlink = window_winlinks_next(window, winlink);
    }
}
unsafe extern "C" fn alerts_check_bell(mut w: *mut window) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    if !(*w).flags & WINDOW_BELL != 0 {
        return 0 as i32;
    }
    if options_get_number((*w).options, b"monitor-bell\0".as_ptr() as *const ::core::ffi::c_char) == 0 {
        return 0 as i32;
    }
    alerts_clear_session_alerted(w);
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        s = winlink.session();
        let session = &*s;
        if session.current() != wl || session.attached == 0 as u32 {
            (*wl).flags |= WINLINK_BELL;
            server_status_session(s);
        }
        if alerts_action_applies(wl, b"bell-action\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
            events_fire_winlink(b"alert-bell\0".as_ptr() as *const ::core::ffi::c_char, wl);
            if !(*s)
                .flags
                .contains(SessionFlags::ALERTED)
            {
                (*s).flags
                    .insert(SessionFlags::ALERTED);
                alerts_set_message(
                    wl,
                    b"Bell\0".as_ptr() as *const ::core::ffi::c_char,
                    b"visual-bell\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        wl = window_winlinks_next(w, wl);
    }
    return WINDOW_BELL;
}
unsafe extern "C" fn alerts_check_activity(mut w: *mut window) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    if !(*w).flags & WINDOW_ACTIVITY != 0 {
        return 0 as i32;
    }
    if options_get_number((*w).options, b"monitor-activity\0".as_ptr() as *const ::core::ffi::c_char) == 0 {
        return 0 as i32;
    }
    alerts_clear_session_alerted(w);
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ACTIVITY == 0 {
            let winlink = &*wl;
            s = winlink.session();
            let session = &*s;
            if session.current() != wl || session.attached == 0 as u32 {
                (*wl).flags |= WINLINK_ACTIVITY;
                server_status_session(s);
            }
            if alerts_action_applies(wl, b"activity-action\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
                events_fire_winlink(b"alert-activity\0".as_ptr() as *const ::core::ffi::c_char, wl);
                if !(*s)
                    .flags
                    .contains(SessionFlags::ALERTED)
                {
                    (*s).flags
                        .insert(SessionFlags::ALERTED);
                    alerts_set_message(
                        wl,
                        b"Activity\0".as_ptr() as *const ::core::ffi::c_char,
                        b"visual-activity\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
            }
        }
        wl = window_winlinks_next(w, wl);
    }
    return WINDOW_ACTIVITY;
}
unsafe extern "C" fn alerts_check_silence(mut w: *mut window) -> i32 {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    if !(*w).flags & WINDOW_SILENCE != 0 {
        return 0 as i32;
    }
    if options_get_number((*w).options, b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i64
    {
        return 0 as i32;
    }
    alerts_clear_session_alerted(w);
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        if (*wl).flags & WINLINK_SILENCE == 0 {
            let winlink = &*wl;
            s = winlink.session();
            let session = &*s;
            if session.current() != wl || session.attached == 0 as u32 {
                (*wl).flags |= WINLINK_SILENCE;
                server_status_session(s);
            }
            if alerts_action_applies(wl, b"silence-action\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
                events_fire_winlink(b"alert-silence\0".as_ptr() as *const ::core::ffi::c_char, wl);
                if !(*s)
                    .flags
                    .contains(SessionFlags::ALERTED)
                {
                    (*s).flags
                        .insert(SessionFlags::ALERTED);
                    alerts_set_message(
                        wl,
                        b"Silence\0".as_ptr() as *const ::core::ffi::c_char,
                        b"visual-silence\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
            }
        }
        wl = window_winlinks_next(w, wl);
    }
    return WINDOW_SILENCE;
}
unsafe extern "C" fn alerts_set_message(
    mut wl: *mut winlink,
    mut r#type: *const ::core::ffi::c_char,
    mut option: *const ::core::ffi::c_char,
) {
    let mut c: *mut client = ptr::null_mut();
    let mut visual: i32 = 0;
    // Messaging clients changes neither the link nor its session.
    let winlink = &*wl;
    let link_session = winlink.session();
    let session = &*link_session;
    visual = options_get_number(session.options, option) as i32;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !((*c).session != link_session || (*c).flags & CLIENT_CONTROL as u64 != 0) {
            if visual == VISUAL_OFF || visual == VISUAL_BOTH {
                tty_putcode(&raw mut (*c).tty, tty_code_code::TTYC_BEL);
            }
            if visual != VISUAL_OFF {
                if session.current() == wl {
                    status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                        message.c_str(r#type);
                        message.bytes(b" in current window");
                    });
                } else {
                    status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| {
                        message.c_str(r#type);
                        write!(message, " in window {}", winlink.idx);
                    });
                }
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    alerts_list = C2Rust_Unnamed_35 {
        tqh_first: ptr::null_mut(),
        tqh_last: &raw mut alerts_list.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
