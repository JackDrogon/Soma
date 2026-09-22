use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
pub use crate::config::options::options;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, winlink, winlinks};
use crate::mux::window::{windows, windows_RB_MINMAX, windows_RB_NEXT};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::tty::tty_code_code;
use crate::terminal::tty::tty_putcode;
use crate::ui::status::status_message_set;
use std::time::Duration;
use tokio::time::Instant;

unsafe extern "C" {
    unsafe fn events_fire_winlink(_: *const ::core::ffi::c_char, _: *mut winlink);
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn server_status_session(_: *mut session);
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn window_add_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_remove_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqh_first: *mut window,
    pub tqh_last: *mut *mut window,
}
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const ALERT_ANY: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const ALERT_CURRENT: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const ALERT_OTHER: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const VISUAL_OFF: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const VISUAL_BOTH: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const WINDOW_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINDOW_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINDOW_ALERTFLAGS: ::core::ffi::c_int = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const SESSION_ALERTED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
static mut alerts_fired: ::core::ffi::c_int = 0;
static mut alerts_list: C2Rust_Unnamed_35 = C2Rust_Unnamed_35 {
    tqh_first: ::core::ptr::null_mut::<window>(),
    tqh_last: ::core::ptr::null_mut::<*mut window>(),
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
        (*w).id.get(),
    );
    alerts_queue(w, WINDOW_SILENCE);
}
pub(crate) unsafe fn alerts_handle_dispatch_due(due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::AlertsDispatch {
        return;
    }
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut w1: *mut window = ::core::ptr::null_mut::<window>();
    let mut alerts: ::core::ffi::c_int = 0;
    w = alerts_list.tqh_first;
    while !w.is_null() && {
        w1 = (*w).alerts_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        alerts = alerts_check_all(w);
        log_debug(
            b"@%u alerts check, alerts %#x\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            alerts,
        );
        (*w).alerts_queued = 0 as ::core::ffi::c_int;
        if !(*w).alerts_entry.tqe_next.is_null() {
            (*(*w).alerts_entry.tqe_next).alerts_entry.tqe_prev = (*w).alerts_entry.tqe_prev;
        } else {
            alerts_list.tqh_last = (*w).alerts_entry.tqe_prev;
        }
        *(*w).alerts_entry.tqe_prev = (*w).alerts_entry.tqe_next;
        (*w).flags &= !WINDOW_ALERTFLAGS;
        window_remove_ref(
            w,
            b"alerts_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
        );
        w = w1;
    }
    alerts_fired = 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn alerts_action_applies(
    mut wl: *mut winlink,
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut action: ::core::ffi::c_int = 0;
    action = options_get_number((*(*wl).session).options, name) as ::core::ffi::c_int;
    if action == ALERT_ANY {
        return 1 as ::core::ffi::c_int;
    }
    if action == ALERT_CURRENT {
        return (wl == (*(*wl).session).curw) as ::core::ffi::c_int;
    }
    if action == ALERT_OTHER {
        return (wl != (*(*wl).session).curw) as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn alerts_check_all(mut w: *mut window) -> ::core::ffi::c_int {
    let mut alerts: ::core::ffi::c_int = 0;
    alerts = alerts_check_bell(w);
    alerts |= alerts_check_activity(w);
    alerts |= alerts_check_silence(w);
    return alerts;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alerts_check_session(mut s: *mut session) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        alerts_check_all((*wl).window);
        wl = winlinks_RB_NEXT(wl);
    }
}
unsafe extern "C" fn alerts_enabled(
    mut w: *mut window,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if flags & WINDOW_BELL != 0 {
        if options_get_number(
            (*w).options,
            b"monitor-bell\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
        {
            return 1 as ::core::ffi::c_int;
        }
    }
    if flags & WINDOW_ACTIVITY != 0 {
        if options_get_number(
            (*w).options,
            b"monitor-activity\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
        {
            return 1 as ::core::ffi::c_int;
        }
    }
    if flags & WINDOW_SILENCE != 0 {
        if options_get_number(
            (*w).options,
            b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0 as ::core::ffi::c_longlong
        {
            return 1 as ::core::ffi::c_int;
        }
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alerts_reset_all() {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        alerts_reset(w);
        w = windows_RB_NEXT(w);
    }
}
unsafe extern "C" fn alerts_reset(mut w: *mut window) {
    let model = (*w).model.expect("registered window has no model handle");
    let key = (*w).key.expect("registered window has no model key");
    let owner = DeadlineOwner::Window(key);
    (*w).flags &= !WINDOW_SILENCE;
    model.disarm(owner, DeadlineKind::WindowSilenceAlert);
    let delay = options_get_number(
        (*w).options,
        b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u64;
    log_debug(
        b"@%u alerts timer reset %u\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        delay as u_int,
    );
    if delay != 0 {
        let order = (*w)
            .silence_deadline_order
            .expect("registered window has no silence deadline order");
        model
            .try_arm(
                owner,
                DeadlineKind::WindowSilenceAlert,
                order,
                Instant::now() + Duration::from_secs(delay),
            )
            .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn alerts_queue(mut w: *mut window, mut flags: ::core::ffi::c_int) {
    alerts_reset(w);
    if (*w).flags & flags != flags {
        (*w).flags |= flags;
        log_debug(
            b"@%u alerts flags added %#x\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            flags,
        );
    }
    if alerts_enabled(w, flags) != 0 {
        if (*w).alerts_queued == 0 {
            (*w).alerts_queued = 1 as ::core::ffi::c_int;
            (*w).alerts_entry.tqe_next = ::core::ptr::null_mut::<window>();
            (*w).alerts_entry.tqe_prev = alerts_list.tqh_last;
            *alerts_list.tqh_last = w;
            alerts_list.tqh_last = &raw mut (*w).alerts_entry.tqe_next;
            window_add_ref(w, b"alerts_queue\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if alerts_fired == 0 {
            log_debug(
                b"alerts check queued (by @%u)\0".as_ptr() as *const ::core::ffi::c_char,
                (*w).id.get(),
            );
            let model = (*w).model.expect("registered window has no model handle");
            let order = model
                .role_deadline_order(DeadlineKind::AlertsDispatch)
                .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
            model
                .try_arm(
                    DeadlineOwner::Role,
                    DeadlineKind::AlertsDispatch,
                    order,
                    Instant::now(),
                )
                .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
            alerts_fired = 1 as ::core::ffi::c_int;
        }
    }
}
unsafe extern "C" fn alerts_check_bell(mut w: *mut window) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if !(*w).flags & WINDOW_BELL != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if options_get_number(
        (*w).options,
        b"monitor-bell\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0
    {
        return 0 as ::core::ffi::c_int;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        (*(*wl).session).flags &= !SESSION_ALERTED;
        wl = (*wl).wentry.tqe_next;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        s = (*wl).session as *mut session;
        if (*s).curw != wl || (*s).attached == 0 as u_int {
            (*wl).flags |= WINLINK_BELL;
            server_status_session(s);
        }
        if alerts_action_applies(wl, b"bell-action\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
            events_fire_winlink(b"alert-bell\0".as_ptr() as *const ::core::ffi::c_char, wl);
            if (*s).flags & SESSION_ALERTED == 0 {
                (*s).flags |= SESSION_ALERTED;
                alerts_set_message(
                    wl,
                    b"Bell\0".as_ptr() as *const ::core::ffi::c_char,
                    b"visual-bell\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        wl = (*wl).wentry.tqe_next;
    }
    return WINDOW_BELL;
}
unsafe extern "C" fn alerts_check_activity(mut w: *mut window) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if !(*w).flags & WINDOW_ACTIVITY != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if options_get_number(
        (*w).options,
        b"monitor-activity\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0
    {
        return 0 as ::core::ffi::c_int;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        (*(*wl).session).flags &= !SESSION_ALERTED;
        wl = (*wl).wentry.tqe_next;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ACTIVITY == 0 {
            s = (*wl).session as *mut session;
            if (*s).curw != wl || (*s).attached == 0 as u_int {
                (*wl).flags |= WINLINK_ACTIVITY;
                server_status_session(s);
            }
            if alerts_action_applies(
                wl,
                b"activity-action\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
            {
                events_fire_winlink(
                    b"alert-activity\0".as_ptr() as *const ::core::ffi::c_char,
                    wl,
                );
                if (*s).flags & SESSION_ALERTED == 0 {
                    (*s).flags |= SESSION_ALERTED;
                    alerts_set_message(
                        wl,
                        b"Activity\0".as_ptr() as *const ::core::ffi::c_char,
                        b"visual-activity\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
            }
        }
        wl = (*wl).wentry.tqe_next;
    }
    return WINDOW_ACTIVITY;
}
unsafe extern "C" fn alerts_check_silence(mut w: *mut window) -> ::core::ffi::c_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if !(*w).flags & WINDOW_SILENCE != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if options_get_number(
        (*w).options,
        b"monitor-silence\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_longlong
    {
        return 0 as ::core::ffi::c_int;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        (*(*wl).session).flags &= !SESSION_ALERTED;
        wl = (*wl).wentry.tqe_next;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).flags & WINLINK_SILENCE == 0 {
            s = (*wl).session as *mut session;
            if (*s).curw != wl || (*s).attached == 0 as u_int {
                (*wl).flags |= WINLINK_SILENCE;
                server_status_session(s);
            }
            if alerts_action_applies(
                wl,
                b"silence-action\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
            {
                events_fire_winlink(
                    b"alert-silence\0".as_ptr() as *const ::core::ffi::c_char,
                    wl,
                );
                if (*s).flags & SESSION_ALERTED == 0 {
                    (*s).flags |= SESSION_ALERTED;
                    alerts_set_message(
                        wl,
                        b"Silence\0".as_ptr() as *const ::core::ffi::c_char,
                        b"visual-silence\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                }
            }
        }
        wl = (*wl).wentry.tqe_next;
    }
    return WINDOW_SILENCE;
}
unsafe extern "C" fn alerts_set_message(
    mut wl: *mut winlink,
    mut r#type: *const ::core::ffi::c_char,
    mut option: *const ::core::ffi::c_char,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut visual: ::core::ffi::c_int = 0;
    visual = options_get_number((*(*wl).session).options, option) as ::core::ffi::c_int;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !((*c).session != (*wl).session || (*c).flags & CLIENT_CONTROL as uint64_t != 0) {
            if visual == VISUAL_OFF || visual == VISUAL_BOTH {
                tty_putcode(&raw mut (*c).tty, tty_code_code::TTYC_BEL);
            }
            if visual != VISUAL_OFF {
                if (*(*c).session).curw == wl {
                    status_message_set(
                        c,
                        -1 as ::core::ffi::c_int,
                        1 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                        |message| {
                            message.c_str(r#type);
                            message.bytes(b" in current window");
                        },
                    );
                } else {
                    status_message_set(
                        c,
                        -1 as ::core::ffi::c_int,
                        1 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                        |message| {
                            message.c_str(r#type);
                            write!(message, " in window {}", (*wl).idx);
                        },
                    );
                }
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    alerts_list = C2Rust_Unnamed_35 {
        tqh_first: ::core::ptr::null_mut::<window>(),
        tqh_last: &raw mut alerts_list.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
