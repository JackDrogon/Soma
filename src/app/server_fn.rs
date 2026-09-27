pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_remove_pane, server_client_set_session};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_pane};
use crate::config::options::{options_get_number, options_get_string};
use crate::format::draw::format_draw;
use crate::format::format_single;
pub use crate::mux::session::session;
use crate::mux::session::{
    session_attach, session_destroy, session_detach, session_group, session_group_contains, session_group_count,
    session_has, session_next_session, session_previous_session, session_renumber_windows, session_select,
    sessions_first, sessions_next,
};
use crate::mux::window::PaneFlags;

pub use crate::mux::window::{window, window_pane, winlink};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, grid_default_cell};
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::tty::tty_stop_tty;
use crate::ui::sort::{sort_criteria, sort_order};
use std::ffi::CStr;
use std::ptr;

use crate::app::server::{clients as server_clients, marked_pane_state};
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_string,
    event_payload_set_target, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_winlink};
use crate::mux::layout::layout_close_pane;

use crate::mux::window::{
    PaneLifecycleResult, window_add_ref, window_count_panes, window_pane_request_server_destroy,
    window_pop_zoom, window_push_zoom, window_remove_pane, window_remove_ref, window_unzoom,
    winlink_find_by_index, winlink_find_by_window, winlink_remove, winlink_stack_remove,
};
use crate::terminal::screen_write::{screen_write_cursormove, screen_write_linefeed, screen_write_scrollregion};

use crate::app::tmux::sig2name;
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
use crate::mux::resize::recalculate_sizes;
use crate::platform::libc_bindings::{free, memcpy, strlen, time};
use crate::platform::xmalloc::xasprintf;
pub const WINLINK_BELL: i32 = 0x1 as i32;
pub const WINLINK_ACTIVITY: i32 = 0x2 as i32;
pub const WINLINK_SILENCE: i32 = 0x4 as i32;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const CLIENT_EXIT: i32 = 0x4 as i32;
pub const CLIENT_REDRAWWINDOW: i32 = 0x8 as i32;
pub const CLIENT_REDRAWSTATUS: i32 = 0x10 as i32;
pub const CLIENT_SUSPENDED: i32 = 0x40 as i32;
pub const CLIENT_REDRAWBORDERS: i32 = 0x400 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_REDRAWSTATUSALWAYS: i32 = 0x1000000 as i32;
pub const CLIENT_REDRAWOVERLAY: i32 = 0x2000000 as i32;
pub const CLIENT_REDRAWMENU: i32 = 0x20000000 as i32;
pub const CLIENT_NO_DETACH_ON_DESTROY: u64 = 0x8000000000 as u64;
pub const CLIENT_ALLREDRAWFLAGS: i32 = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
unsafe extern "C" fn server_fire_pane_exit(mut name: *const ::core::ffi::c_char, mut wp: *mut window_pane) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    let mut status: i32 = (*wp).status;
    let mut signame: *const ::core::ffi::c_char = ptr::null();
    // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
    if ((status & 0x7f) + 1) as i8 as i32 >> 1 as i32 > 0 as i32 {
        signame = sig2name(status & 0x7f as i32);
    }
    ep = event_payload_create();
    cmd_find_from_pane(&mut target, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    let pane = &*wp;
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, pane.window());
    if status & 0x7f as i32 == 0 as i32 {
        event_payload_set_int(
            ep,
            b"exit_status\0".as_ptr() as *const ::core::ffi::c_char,
            (status & 0xff00 as i32) >> 8 as i32,
        );
    } else if ((status & 0x7f) + 1) as i8 as i32 >> 1 as i32 > 0 as i32 {
        event_payload_set_string(ep, c"exit_signal".as_ptr(), |value| value.c_str(signame));
    }
    event_payload_set_int(
        ep,
        b"exit_success\0".as_ptr() as *const ::core::ffi::c_char,
        (status == 0 as i32) as i32,
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_client(mut c: *mut client) {
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as u64;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_client(mut c: *mut client) {
    (*c).flags |= CLIENT_REDRAWSTATUS as u64;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_session(mut s: *mut session) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_redraw_client(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_redraw_session(s);
    } else {
        s = crate::mux::session::session_group_member(sg, 0);
        while !s.is_null() {
            server_redraw_session(s);
            s = crate::mux::session::session_group_next_member(sg, s);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_session(mut s: *mut session) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_status_client(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_status_session(s);
    } else {
        s = crate::mux::session::session_group_member(sg, 0);
        while !s.is_null() {
            server_status_session(s);
            s = crate::mux::session::session_group_next_member(sg, s);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window(mut w: *mut window) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if let Some(session) = (*c)
            .session
            .as_ref()
            && let Some(current) = session
                .current()
                .as_ref()
            && current.window() == w
        {
            server_redraw_client(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window_menu(mut w: *mut window) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if let Some(session) = (*c)
            .session
            .as_ref()
            && let Some(current) = session
                .current()
                .as_ref()
            && current.window() == w
        {
            (*c).flags |= CLIENT_REDRAWMENU as u64;
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window_borders(mut w: *mut window) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if let Some(session) = (*c)
            .session
            .as_ref()
            && let Some(current) = session
                .current()
                .as_ref()
            && current.window() == w
        {
            (*c).flags |= CLIENT_REDRAWBORDERS as u64;
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_window(mut w: *mut window) {
    let mut s: *mut session = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        if session_has(s, w) != 0 {
            server_status_session(s);
        }
        s = sessions_next(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock() {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c)
            .session
            .is_null()
        {
            server_lock_client(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock_session(mut s: *mut session) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_lock_client(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock_client(mut c: *mut client) {
    let mut cmd: *const ::core::ffi::c_char = ptr::null();
    let client = &mut *c;
    if client.flags & CLIENT_CONTROL as u64 != 0 {
        return;
    }
    if client.flags & CLIENT_SUSPENDED as u64 != 0 {
        return;
    }
    let session = &*client.session;
    cmd = options_get_string(session.options, b"lock-command\0".as_ptr() as *const ::core::ffi::c_char);
    if *cmd as i32 == '\0' as i32 || strlen(cmd) + 1 > (MAX_IMSGSIZE as usize) - WIRE_HEADER_LEN {
        return;
    }
    let tty = &mut client.tty;
    tty_stop_tty(&raw mut *tty);
    let native_tty = &mut *tty.native;
    native_tty.pending_lock = Some(
        CStr::from_ptr(cmd)
            .to_bytes_with_nul()
            .to_vec(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_kill_pane(mut wp: *mut window_pane) {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    if window_count_panes(w, 1 as i32) == 1 as u32 {
        server_kill_window(w, 1 as i32);
        recalculate_sizes();
    } else {
        window_push_zoom(
            w,
            0 as i32,
            pane.flags
                .contains(PaneFlags::FLOATOVERZOOM) as i32,
        );
        server_client_remove_pane(wp);
        layout_close_pane(wp);
        window_remove_pane(w, wp);
        window_pop_zoom(w);
        server_redraw_window(w);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_kill_window(mut w: *mut window, mut renumber: ::core::ffi::c_int) {
    let mut s: *mut session = ptr::null_mut();
    let mut s1: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    window_add_ref(w, b"server_kill_window\0".as_ptr() as *const ::core::ffi::c_char);
    s = sessions_first();
    while !s.is_null() && {
        s1 = sessions_next(s);
        1 as i32 != 0
    } {
        if session_has(s, w) != 0 {
            server_unzoom_window(w);
            loop {
                wl = winlink_find_by_window(&raw mut (*s).windows, w);
                if wl.is_null() {
                    break;
                }
                if session_detach(s, wl) != 0 {
                    server_destroy_session_group(s);
                    break;
                } else {
                    server_redraw_session_group(s);
                }
            }
            if renumber != 0 {
                server_renumber_session(s);
            }
        }
        s = s1;
    }
    recalculate_sizes();
    window_remove_ref(w, b"server_kill_window\0".as_ptr() as *const ::core::ffi::c_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_renumber_session(mut s: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    if options_get_number((*s).options, b"renumber-windows\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        sg = session_group_contains(s);
        if !sg.is_null() {
            s = crate::mux::session::session_group_member(sg, 0);
            while !s.is_null() {
                session_renumber_windows(s);
                s = crate::mux::session::session_group_next_member(sg, s);
            }
        } else {
            session_renumber_windows(s);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_renumber_all() {
    let mut s: *mut session = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        server_renumber_session(s);
        s = sessions_next(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_link_window(
    mut src: *mut session,
    mut srcwl: *mut winlink,
    mut dst: *mut session,
    mut dstidx: ::core::ffi::c_int,
    mut killflag: ::core::ffi::c_int,
    mut selectflag: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut dstwl: *mut winlink = ptr::null_mut();
    let mut srcsg: *mut session_group = ptr::null_mut();
    let mut dstsg: *mut session_group = ptr::null_mut();
    srcsg = session_group_contains(src);
    dstsg = session_group_contains(dst);
    if src != dst && !srcsg.is_null() && !dstsg.is_null() && srcsg == dstsg {
        xasprintf(cause, b"sessions are grouped\0".as_ptr() as *const ::core::ffi::c_char);
        return -1 as i32;
    }
    // Only the destination link and session change below; the source link is read.
    let source = &*srcwl;
    dstwl = ptr::null_mut();
    if dstidx != -1 as i32 {
        dstwl = winlink_find_by_index(&raw mut (*dst).windows, dstidx);
    }
    if let Some(existing) = dstwl.as_ref() {
        if existing.window() == source.window() {
            xasprintf(cause, b"same index: %d\0".as_ptr() as *const ::core::ffi::c_char, dstidx);
            return -1 as i32;
        }
        if killflag != 0 {
            events_fire_winlink(b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char, dstwl);
            (*dstwl).flags &= !WINLINK_ALERTFLAGS;
            winlink_stack_remove(&raw mut (*dst).lastw, dstwl);
            winlink_remove(&raw mut (*dst).windows, dstwl);
            let destination = &mut *dst;
            if dstwl == destination.current() {
                selectflag = 1 as i32;
                destination.assign_current(None);
            }
        }
    }
    if dstidx == -1 as i32 {
        dstidx = (-1 as i64
            - options_get_number((*dst).options, b"base-index\0".as_ptr() as *const ::core::ffi::c_char))
            as i32;
    }
    dstwl = session_attach(dst, source.window(), dstidx, cause);
    if dstwl.is_null() {
        return -1 as i32;
    }
    let marked = marked_pane_state();
    if marked.winlink() == srcwl {
        marked.set_winlink(dstwl.as_ref());
    }
    if selectflag != 0 {
        session_select(dst, (*dstwl).idx);
    }
    server_redraw_session_group(dst);
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_unlink_window(mut s: *mut session, mut wl: *mut winlink) {
    if session_detach(s, wl) != 0 {
        server_destroy_session_group(s);
    } else {
        server_redraw_session_group(s);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_destroy_pane(mut wp: *mut window_pane, mut notify: ::core::ffi::c_int) {
    match window_pane_request_server_destroy(wp, notify != 0) {
        PaneLifecycleResult::Ready => server_destroy_pane_after_close(wp, notify),
        PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
    }
}

pub(crate) unsafe fn server_destroy_pane_after_close(mut wp: *mut window_pane, mut notify: i32) {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut ctx = ScreenWriter::default();
    let mut gc: Cell = Cell::default();
    let mut remain_on_exit: i32 = 0;
    let mut s: *const ::core::ffi::c_char = ptr::null();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let grid = &*pane
        .base
        .grid;
    let mut sx: u32 = grid.width;
    let mut sy: u32 = grid.height;
    if !pane
        .flags
        .contains(PaneFlags::STATUSREADY)
    {
        return;
    }
    remain_on_exit =
        options_get_number((*wp).options, b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    's_157: {
        match remain_on_exit {
            2 | 4 => {
                if (*wp).status & 0x7f as i32 == 0 as i32
                    && ((*wp).status & 0xff00 as i32) >> 8 as i32 == 0 as i32
                {
                    break 's_157;
                }
            }
            1 | 3 => {}
            0 | _ => {
                break 's_157;
            }
        }
        if (*wp)
            .flags
            .contains(PaneFlags::STATUSDRAWN)
        {
            return;
        }
        (*wp)
            .flags
            .insert(PaneFlags::STATUSDRAWN);
        (*wp).dead_time = Some(time(ptr::null_mut()));
        if notify != 0 {
            server_fire_pane_exit(b"pane-died\0".as_ptr() as *const ::core::ffi::c_char, wp);
        }
        s = options_get_string((*wp).options, b"remain-on-exit-format\0".as_ptr() as *const ::core::ffi::c_char);
        if *s as i32 != '\0' as i32 {
            ctx = ScreenWriter::start_pane(wp, &raw mut (*wp).base);
            let last_row = sy - 1;
            screen_write_scrollregion(&raw mut ctx, 0, last_row);
            screen_write_cursormove(&raw mut ctx, Some(0), Some(last_row), false);
            screen_write_linefeed(&raw mut ctx, 1 as i32, Colour::Default);
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                size_of::<Cell>(),
            );
            expanded = format_single(
                (*wp)
                    .model
                    .expect("remain-on-exit pane missing model handle"),
                ptr::null_mut(),
                s,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                wp,
            );
            format_draw(&raw mut ctx, &raw mut gc, sx, expanded, ptr::null_mut(), 0 as i32);
            free(expanded as *mut ::core::ffi::c_void);
            ctx.finish();
        }
        (*wp)
            .base
            .mode
            .remove(ScreenMode::CURSOR);
        (*wp)
            .flags
            .insert(PaneFlags::REDRAW);
        return;
    }
    if notify != 0 {
        server_fire_pane_exit(b"pane-exited\0".as_ptr() as *const ::core::ffi::c_char, wp);
    }
    window_push_zoom(
        w,
        0 as i32,
        (*wp)
            .flags
            .contains(PaneFlags::FLOATOVERZOOM) as i32,
    );
    server_client_remove_pane(wp);
    layout_close_pane(wp);
    window_remove_pane(w, wp);
    if crate::mux::window::window_pane_first(w).is_null() {
        server_kill_window(w, 1 as i32);
    } else {
        window_pop_zoom(w);
        server_redraw_window(w);
    };
}
unsafe extern "C" fn server_destroy_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ptr::null_mut();
    let mut s1: *mut session = ptr::null_mut();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_destroy_session(s);
        session_destroy(s, 1 as i32, b"server_destroy_session_group\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        s = crate::mux::session::session_group_member(sg, 0);
        while !s.is_null() && {
            s1 = crate::mux::session::session_group_next_member(sg, s);
            1 as i32 != 0
        } {
            server_destroy_session(s);
            session_destroy(
                s,
                1 as i32,
                b"server_destroy_session_group\0".as_ptr() as *const ::core::ffi::c_char,
            );
            s = s1;
        }
    };
}
unsafe extern "C" fn server_find_session(
    mut s: *mut session,
    mut f: Option<unsafe extern "C" fn(*mut session, *mut session) -> i32>,
) -> *mut session {
    let mut s_loop: *mut session = ptr::null_mut();
    let mut s_out: *mut session = ptr::null_mut();
    s_loop = sessions_first();
    while !s_loop.is_null() {
        if s_loop != s && f.expect("non-null function pointer")(s_loop, s_out) != 0 {
            s_out = s_loop;
        }
        s_loop = sessions_next(s_loop);
    }
    return s_out;
}
unsafe extern "C" fn server_newer_session(mut s_loop: *mut session, mut s_out: *mut session) -> i32 {
    if s_out.is_null() {
        return 1 as i32;
    }
    return if (*s_loop)
        .activity_time
        .tv_sec
        == (*s_out)
            .activity_time
            .tv_sec
    {
        ((*s_loop)
            .activity_time
            .tv_usec
            > (*s_out)
                .activity_time
                .tv_usec) as i32
    } else {
        ((*s_loop)
            .activity_time
            .tv_sec
            > (*s_out)
                .activity_time
                .tv_sec) as i32
    };
}
unsafe extern "C" fn server_newer_detached_session(mut s_loop: *mut session, mut s_out: *mut session) -> i32 {
    if (*s_loop).attached != 0 {
        return 0 as i32;
    }
    return server_newer_session(s_loop, s_out);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_destroy_session(mut s: *mut session) {
    let mut c: *mut client = ptr::null_mut();
    let mut s_new: *mut session = ptr::null_mut();
    let mut cs_new: *mut session = ptr::null_mut();
    let mut use_s: *mut session = ptr::null_mut();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_NAME,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let mut detach_on_destroy: i32 = 0;
    detach_on_destroy =
        options_get_number((*s).options, b"detach-on-destroy\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    if detach_on_destroy == 0 as i32 {
        s_new = server_find_session(
            s,
            Some(server_newer_session as unsafe extern "C" fn(*mut session, *mut session) -> i32),
        );
    } else if detach_on_destroy == 2 as i32 {
        s_new = server_find_session(
            s,
            Some(server_newer_detached_session as unsafe extern "C" fn(*mut session, *mut session) -> i32),
        );
    } else if detach_on_destroy == 3 as i32 {
        s_new = session_previous_session(s, &raw mut sort_crit);
    } else if detach_on_destroy == 4 as i32 {
        s_new = session_next_session(s, &raw mut sort_crit);
    }
    if s_new == s {
        s_new = ptr::null_mut();
    }
    if s_new.is_null() && (detach_on_destroy == 1 as i32 || detach_on_destroy == 2 as i32) {
        cs_new = server_find_session(
            s,
            Some(server_newer_session as unsafe extern "C" fn(*mut session, *mut session) -> i32),
        );
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            use_s = s_new;
            if use_s.is_null() && (*c).flags as u64 & CLIENT_NO_DETACH_ON_DESTROY != 0 {
                use_s = cs_new;
            }
            (*c).session = ptr::null_mut();
            (*c).last_session = ptr::null_mut();
            server_client_set_session(c, use_s);
            if use_s.is_null() {
                (*c).flags |= CLIENT_EXIT as u64;
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    recalculate_sizes();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_check_unattached() {
    let mut s: *mut session = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    s = sessions_first();
    while !s.is_null() {
        's_8: {
            if (*s).attached == 0 as u32 {
                match options_get_number(
                    (*s).options,
                    b"destroy-unattached\0".as_ptr() as *const ::core::ffi::c_char,
                ) {
                    0 => {
                        break 's_8;
                    }
                    2 => {
                        sg = session_group_contains(s);
                        if sg.is_null() || session_group_count(sg) <= 1 as u32 {
                            break 's_8;
                        }
                    }
                    3 => {
                        sg = session_group_contains(s);
                        if !sg.is_null() && session_group_count(sg) == 1 as u32 {
                            break 's_8;
                        }
                    }
                    1 | _ => {}
                }
                server_destroy_session(s);
                session_destroy(
                    s,
                    1 as i32,
                    b"server_check_unattached\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        s = sessions_next(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_unzoom_window(mut w: *mut window) {
    if window_unzoom(w, 1 as i32) == 0 as i32 {
        server_redraw_window(w);
    }
}
