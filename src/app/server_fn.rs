pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_remove_pane, server_client_set_session};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
use crate::format::draw::{format_draw, style_ranges};
use crate::format::format_single;
pub use crate::mux::session::session;
use crate::mux::session::{
    session_attach, session_destroy, session_detach, session_group, session_group_contains,
    session_group_count, session_has, session_next_session, session_previous_session,
    session_renumber_windows, session_select, sessions, sessions_RB_MINMAX, sessions_RB_NEXT,
};
pub use crate::mux::window::{window, window_pane, winlink, winlink_stack, winlinks};
use crate::terminal::grid::{grid_cell, utf8_data};
pub use crate::terminal::screen::screen;
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::tty::tty_stop_tty;
use crate::ui::sort::{sort_criteria, sort_order};
use std::ffi::CStr;

pub use crate::terminal::screen_write::screen_write_citem;

use crate::app::server::clients as server_clients;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_string,
    event_payload_set_target, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_winlink};

use crate::mux::window::{PaneLifecycleResult, window_pane_request_server_destroy};

unsafe extern "C" {
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn sig2name(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_find_from_pane(
        _: *mut cmd_find_state,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    static mut marked_pane: cmd_find_state;
    unsafe fn recalculate_sizes();
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start_pane(
        _: *mut screen_write_ctx,
        _: *mut window_pane,
        _: *mut screen,
    );
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_scrollregion(_: *mut screen_write_ctx, _: u_int, _: u_int);
    unsafe fn screen_write_linefeed(_: *mut screen_write_ctx, _: ::core::ffi::c_int, _: u_int);
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_find_by_window(_: *mut winlinks, _: *mut window) -> *mut winlink;
    unsafe fn winlink_remove(_: *mut winlinks, _: *mut winlink);
    unsafe fn winlink_stack_remove(_: *mut winlink_stack, _: *mut winlink);
    unsafe fn window_unzoom(_: *mut window, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn window_push_zoom(
        _: *mut window,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_pop_zoom(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn window_remove_pane(_: *mut window, _: *mut window_pane);
    unsafe fn window_count_panes(_: *mut window, _: ::core::ffi::c_int) -> u_int;
    unsafe fn window_add_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_remove_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn layout_close_pane(_: *mut window_pane);
}
pub use crate::ipc::imsg::{IMSG_HEADER_SIZE, MAX_IMSGSIZE};
pub use crate::platform::libc_bindings::NULL;
use crate::platform::libc_bindings::{free, gettimeofday, memcpy, strlen};
pub use crate::platform::libc_bindings::{size_t, u_int, uint64_t};
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PANE_STATUSDRAWN: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PANE_FLOATOVERZOOM: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUSALWAYS: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWMENU: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const CLIENT_NO_DETACH_ON_DESTROY: ::core::ffi::c_ulonglong =
    0x8000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_ALLREDRAWFLAGS: ::core::ffi::c_int = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
unsafe extern "C" fn server_fire_pane_exit(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut status: ::core::ffi::c_int = (*wp).status;
    let mut signame: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int) as ::core::ffi::c_schar
        as ::core::ffi::c_int
        >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        signame = sig2name(status & 0x7f as ::core::ffi::c_int);
    }
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    if status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"exit_status\0".as_ptr() as *const ::core::ffi::c_char,
            (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int,
        );
    } else if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
        as ::core::ffi::c_schar as ::core::ffi::c_int
        >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        event_payload_set_string(
            ep,
            b"exit_signal\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            signame,
        );
    }
    event_payload_set_int(
        ep,
        b"exit_success\0".as_ptr() as *const ::core::ffi::c_char,
        (status == 0 as ::core::ffi::c_int) as ::core::ffi::c_int,
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_client(mut c: *mut client) {
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_client(mut c: *mut client) {
    (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_redraw_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_redraw_session(s);
    } else {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null() {
            server_redraw_session(s);
            s = (*s).gentry.tqe_next;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_status_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_status_session(s);
    } else {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null() {
            server_status_session(s);
            s = (*s).gentry.tqe_next;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null()
            && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            server_redraw_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window_menu(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null()
            && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            (*c).flags |= CLIENT_REDRAWMENU as uint64_t;
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_redraw_window_borders(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null()
            && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            (*c).flags |= CLIENT_REDRAWBORDERS as uint64_t;
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_status_window(mut w: *mut window) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if session_has(s, w) != 0 {
            server_status_session(s);
        }
        s = sessions_RB_NEXT(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() {
            server_lock_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            server_lock_client(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_lock_client(mut c: *mut client) {
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        return;
    }
    if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
        return;
    }
    cmd = options_get_string(
        (*(*c).session).options,
        b"lock-command\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if *cmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        || strlen(cmd).wrapping_add(1 as size_t)
            > (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE)
    {
        return;
    }
    tty_stop_tty(&raw mut (*c).tty);
    (*(*c).tty.native).pending_lock = Some(CStr::from_ptr(cmd).to_bytes_with_nul().to_vec());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_kill_pane(mut wp: *mut window_pane) {
    let mut w: *mut window = (*wp).window;
    if window_count_panes(w, 1 as ::core::ffi::c_int) == 1 as u_int {
        server_kill_window(w, 1 as ::core::ffi::c_int);
        recalculate_sizes();
    } else {
        window_push_zoom(w, 0 as ::core::ffi::c_int, (*wp).flags & PANE_FLOATOVERZOOM);
        server_client_remove_pane(wp);
        layout_close_pane(wp);
        window_remove_pane(w, wp);
        window_pop_zoom(w);
        server_redraw_window(w);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_kill_window(mut w: *mut window, mut renumber: ::core::ffi::c_int) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut s1: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    window_add_ref(
        w,
        b"server_kill_window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() && {
        s1 = sessions_RB_NEXT(s);
        1 as ::core::ffi::c_int != 0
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
    window_remove_ref(
        w,
        b"server_kill_window\0".as_ptr() as *const ::core::ffi::c_char,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_renumber_session(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    if options_get_number(
        (*s).options,
        b"renumber-windows\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        sg = session_group_contains(s);
        if !sg.is_null() {
            s = (*sg).sessions.tqh_first as *mut session;
            while !s.is_null() {
                session_renumber_windows(s);
                s = (*s).gentry.tqe_next;
            }
        } else {
            session_renumber_windows(s);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_renumber_all() {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        server_renumber_session(s);
        s = sessions_RB_NEXT(s);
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
    let mut dstwl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut srcsg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut dstsg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    srcsg = session_group_contains(src);
    dstsg = session_group_contains(dst);
    if src != dst && !srcsg.is_null() && !dstsg.is_null() && srcsg == dstsg {
        xasprintf(
            cause,
            b"sessions are grouped\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return -1 as ::core::ffi::c_int;
    }
    dstwl = ::core::ptr::null_mut::<winlink>();
    if dstidx != -1 as ::core::ffi::c_int {
        dstwl = winlink_find_by_index(&raw mut (*dst).windows, dstidx);
    }
    if !dstwl.is_null() {
        if (*dstwl).window == (*srcwl).window {
            xasprintf(
                cause,
                b"same index: %d\0".as_ptr() as *const ::core::ffi::c_char,
                dstidx,
            );
            return -1 as ::core::ffi::c_int;
        }
        if killflag != 0 {
            events_fire_winlink(
                b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
                dstwl,
            );
            (*dstwl).flags &= !WINLINK_ALERTFLAGS;
            winlink_stack_remove(&raw mut (*dst).lastw, dstwl);
            winlink_remove(&raw mut (*dst).windows, dstwl);
            if dstwl == (*dst).curw {
                selectflag = 1 as ::core::ffi::c_int;
                (*dst).curw = ::core::ptr::null_mut::<winlink>();
            }
        }
    }
    if dstidx == -1 as ::core::ffi::c_int {
        dstidx = (-1 as ::core::ffi::c_longlong
            - options_get_number(
                (*dst).options,
                b"base-index\0".as_ptr() as *const ::core::ffi::c_char,
            )) as ::core::ffi::c_int;
    }
    dstwl = session_attach(dst, (*srcwl).window, dstidx, cause);
    if dstwl.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if marked_pane.wl == srcwl {
        marked_pane.wl = dstwl;
    }
    if selectflag != 0 {
        session_select(dst, (*dstwl).idx);
    }
    server_redraw_session_group(dst);
    return 0 as ::core::ffi::c_int;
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
pub unsafe extern "C" fn server_destroy_pane(
    mut wp: *mut window_pane,
    mut notify: ::core::ffi::c_int,
) {
    match window_pane_request_server_destroy(wp, notify != 0) {
        PaneLifecycleResult::Ready => server_destroy_pane_after_close(wp, notify),
        PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
    }
}

pub(crate) unsafe fn server_destroy_pane_after_close(
    mut wp: *mut window_pane,
    mut notify: ::core::ffi::c_int,
) {
    let mut w: *mut window = (*wp).window;
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut remain_on_exit: ::core::ffi::c_int = 0;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut sx: u_int = (*(*wp).base.grid).sx;
    let mut sy: u_int = (*(*wp).base.grid).sy;
    if !(*wp).flags & PANE_STATUSREADY != 0 {
        return;
    }
    remain_on_exit = options_get_number(
        (*wp).options,
        b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    's_157: {
        match remain_on_exit {
            2 | 4 => {
                if (*wp).status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int
                    && ((*wp).status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int
                        == 0 as ::core::ffi::c_int
                {
                    break 's_157;
                }
            }
            1 | 3 => {}
            0 | _ => {
                break 's_157;
            }
        }
        if (*wp).flags & PANE_STATUSDRAWN != 0 {
            return;
        }
        (*wp).flags |= PANE_STATUSDRAWN;
        gettimeofday(&raw mut (*wp).dead_time, NULL);
        if notify != 0 {
            server_fire_pane_exit(b"pane-died\0".as_ptr() as *const ::core::ffi::c_char, wp);
        }
        s = options_get_string(
            (*wp).options,
            b"remain-on-exit-format\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            screen_write_start_pane(&raw mut ctx, wp, &raw mut (*wp).base);
            screen_write_scrollregion(&raw mut ctx, 0 as u_int, sy.wrapping_sub(1 as u_int));
            screen_write_cursormove(
                &raw mut ctx,
                0 as ::core::ffi::c_int,
                sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            screen_write_linefeed(&raw mut ctx, 1 as ::core::ffi::c_int, 8 as u_int);
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            expanded = format_single(
                (*wp)
                    .model
                    .expect("remain-on-exit pane missing model handle"),
                ::core::ptr::null_mut::<cmdq_item>(),
                s,
                ::core::ptr::null_mut::<client>(),
                ::core::ptr::null_mut::<session>(),
                ::core::ptr::null_mut::<winlink>(),
                wp,
            );
            format_draw(
                &raw mut ctx,
                &raw mut gc,
                sx,
                expanded,
                ::core::ptr::null_mut::<style_ranges>(),
                0 as ::core::ffi::c_int,
            );
            free(expanded as *mut ::core::ffi::c_void);
            screen_write_stop(&raw mut ctx);
        }
        (*wp).base.mode &= !MODE_CURSOR;
        (*wp).flags |= PANE_REDRAW;
        return;
    }
    if notify != 0 {
        server_fire_pane_exit(b"pane-exited\0".as_ptr() as *const ::core::ffi::c_char, wp);
    }
    window_push_zoom(w, 0 as ::core::ffi::c_int, (*wp).flags & PANE_FLOATOVERZOOM);
    server_client_remove_pane(wp);
    layout_close_pane(wp);
    window_remove_pane(w, wp);
    if (*w).panes.tqh_first.is_null() {
        server_kill_window(w, 1 as ::core::ffi::c_int);
    } else {
        window_pop_zoom(w);
        server_redraw_window(w);
    };
}
unsafe extern "C" fn server_destroy_session_group(mut s: *mut session) {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut s1: *mut session = ::core::ptr::null_mut::<session>();
    sg = session_group_contains(s);
    if sg.is_null() {
        server_destroy_session(s);
        session_destroy(
            s,
            1 as ::core::ffi::c_int,
            b"server_destroy_session_group\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        s = (*sg).sessions.tqh_first as *mut session;
        while !s.is_null() && {
            s1 = (*s).gentry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            server_destroy_session(s);
            session_destroy(
                s,
                1 as ::core::ffi::c_int,
                b"server_destroy_session_group\0".as_ptr() as *const ::core::ffi::c_char,
            );
            s = s1;
        }
    };
}
unsafe extern "C" fn server_find_session(
    mut s: *mut session,
    mut f: Option<unsafe extern "C" fn(*mut session, *mut session) -> ::core::ffi::c_int>,
) -> *mut session {
    let mut s_loop: *mut session = ::core::ptr::null_mut::<session>();
    let mut s_out: *mut session = ::core::ptr::null_mut::<session>();
    s_loop = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s_loop.is_null() {
        if s_loop != s && f.expect("non-null function pointer")(s_loop, s_out) != 0 {
            s_out = s_loop;
        }
        s_loop = sessions_RB_NEXT(s_loop);
    }
    return s_out;
}
unsafe extern "C" fn server_newer_session(
    mut s_loop: *mut session,
    mut s_out: *mut session,
) -> ::core::ffi::c_int {
    if s_out.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    return if (*s_loop).activity_time.tv_sec == (*s_out).activity_time.tv_sec {
        ((*s_loop).activity_time.tv_usec > (*s_out).activity_time.tv_usec) as ::core::ffi::c_int
    } else {
        ((*s_loop).activity_time.tv_sec > (*s_out).activity_time.tv_sec) as ::core::ffi::c_int
    };
}
unsafe extern "C" fn server_newer_detached_session(
    mut s_loop: *mut session,
    mut s_out: *mut session,
) -> ::core::ffi::c_int {
    if (*s_loop).attached != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return server_newer_session(s_loop, s_out);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_destroy_session(mut s: *mut session) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s_new: *mut session = ::core::ptr::null_mut::<session>();
    let mut cs_new: *mut session = ::core::ptr::null_mut::<session>();
    let mut use_s: *mut session = ::core::ptr::null_mut::<session>();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_NAME,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    let mut detach_on_destroy: ::core::ffi::c_int = 0;
    detach_on_destroy = options_get_number(
        (*s).options,
        b"detach-on-destroy\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if detach_on_destroy == 0 as ::core::ffi::c_int {
        s_new = server_find_session(
            s,
            Some(
                server_newer_session
                    as unsafe extern "C" fn(*mut session, *mut session) -> ::core::ffi::c_int,
            ),
        );
    } else if detach_on_destroy == 2 as ::core::ffi::c_int {
        s_new = server_find_session(
            s,
            Some(
                server_newer_detached_session
                    as unsafe extern "C" fn(*mut session, *mut session) -> ::core::ffi::c_int,
            ),
        );
    } else if detach_on_destroy == 3 as ::core::ffi::c_int {
        s_new = session_previous_session(s, &raw mut sort_crit);
    } else if detach_on_destroy == 4 as ::core::ffi::c_int {
        s_new = session_next_session(s, &raw mut sort_crit);
    }
    if s_new == s {
        s_new = ::core::ptr::null_mut::<session>();
    }
    if s_new.is_null()
        && (detach_on_destroy == 1 as ::core::ffi::c_int
            || detach_on_destroy == 2 as ::core::ffi::c_int)
    {
        cs_new = server_find_session(
            s,
            Some(
                server_newer_session
                    as unsafe extern "C" fn(*mut session, *mut session) -> ::core::ffi::c_int,
            ),
        );
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).session == s {
            use_s = s_new;
            if use_s.is_null()
                && (*c).flags as ::core::ffi::c_ulonglong & CLIENT_NO_DETACH_ON_DESTROY != 0
            {
                use_s = cs_new;
            }
            (*c).session = ::core::ptr::null_mut::<session>();
            (*c).last_session = ::core::ptr::null_mut::<session>();
            server_client_set_session(c, use_s);
            if use_s.is_null() {
                (*c).flags |= CLIENT_EXIT as uint64_t;
            }
        }
        c = (*c).entry.tqe_next;
    }
    recalculate_sizes();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_check_unattached() {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        's_8: {
            if (*s).attached == 0 as u_int {
                match options_get_number(
                    (*s).options,
                    b"destroy-unattached\0".as_ptr() as *const ::core::ffi::c_char,
                ) {
                    0 => {
                        break 's_8;
                    }
                    2 => {
                        sg = session_group_contains(s);
                        if sg.is_null() || session_group_count(sg) <= 1 as u_int {
                            break 's_8;
                        }
                    }
                    3 => {
                        sg = session_group_contains(s);
                        if !sg.is_null() && session_group_count(sg) == 1 as u_int {
                            break 's_8;
                        }
                    }
                    1 | _ => {}
                }
                server_destroy_session(s);
                session_destroy(
                    s,
                    1 as ::core::ffi::c_int,
                    b"server_check_unattached\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        s = sessions_RB_NEXT(s);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_unzoom_window(mut w: *mut window) {
    if window_unzoom(w, 1 as ::core::ffi::c_int) == 0 as ::core::ffi::c_int {
        server_redraw_window(w);
    }
}
