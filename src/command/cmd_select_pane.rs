use crate::app::server::{clients as server_clients, marked_pane};
use crate::app::server::{
    server_check_marked, server_clear_marked, server_is_marked, server_set_marked,
};
pub use crate::app::server_client::client;
use crate::app::server_fn::{
    server_redraw_client, server_redraw_window, server_redraw_window_borders, server_status_window,
};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{
    cmd_find_from_pane, cmd_find_from_winlink, cmd_find_from_winlink_pane,
};
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_target, cmdq_insert_hook, cmdq_print_c_str,
};
pub use crate::config::options::options;
use crate::config::options::{options_get_string, options_set_string};
use crate::format::format_single_from_target;
pub use crate::mux::session::session;
use crate::mux::session::session_has;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_count_panes, window_pane_find_down, window_pane_find_left, window_pane_find_right,
    window_pane_find_up, window_pane_is_floating, window_pane_is_visible, window_panes,
    window_pop_zoom, window_push_zoom, window_redraw_active_switch, window_set_active_pane,
};
use crate::terminal::screen::screen_set_title;

pub use crate::config::options::options_entry;

use crate::events::events_fire;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_string,
    event_payload_set_target, event_payload_set_window,
};
use crate::terminal::tty::tty_window_bigger;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{u_char, u_int, uint64_t};
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_INPUTOFF: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_select_pane_entry: cmd_entry = cmd_entry {
    name: b"select-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"selectp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"DdegLlMmP:RT:t:UZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-DdeLlMmRUZ] [-T title] [-t target-pane]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_select_pane_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_last_pane_entry: cmd_entry = cmd_entry {
    name: b"last-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"lastp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"det:Z\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-deZ] [-t target-window]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_select_pane_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_select_pane_redraw(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !((*c).session.is_null() || (*c).flags & CLIENT_CONTROL as uint64_t != 0) {
            if (*(*(*c).session).curw).window == w && tty_window_bigger(&raw mut (*c).tty) != 0 {
                server_redraw_client(c);
            } else {
                if (*(*(*c).session).curw).window == w {
                    (*c).flags |= CLIENT_REDRAWBORDERS as uint64_t;
                }
                if session_has((*c).session, w) != 0 {
                    (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
                }
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn cmd_select_pane_marked_pane(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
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
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut lwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut mwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut s: *mut session = (*target).s;
    if args_has(args, 'm' as u_char) != 0 && window_pane_is_visible(wp) == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if server_check_marked() != 0 {
        lwp = marked_pane.wp;
    }
    if args_has(args, 'M' as u_char) != 0 || server_is_marked(s, wl, wp) != 0 {
        server_clear_marked();
    } else {
        server_set_marked(s, wl, wp);
    }
    mwp = marked_pane.wp;
    ep = event_payload_create();
    if !mwp.is_null() {
        cmd_find_from_pane(&raw mut fs, mwp, 0 as ::core::ffi::c_int);
    } else if !lwp.is_null() {
        cmd_find_from_pane(&raw mut fs, lwp, 0 as ::core::ffi::c_int);
    } else {
        cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    }
    event_payload_set_target(ep, &raw mut fs);
    if !mwp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, mwp);
        event_payload_set_pane(
            ep,
            b"new_pane\0".as_ptr() as *const ::core::ffi::c_char,
            mwp,
        );
        event_payload_set_window(
            ep,
            b"window\0".as_ptr() as *const ::core::ffi::c_char,
            (*mwp).window,
        );
    } else if !lwp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, lwp);
        event_payload_set_window(
            ep,
            b"window\0".as_ptr() as *const ::core::ffi::c_char,
            (*lwp).window,
        );
    } else {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
        event_payload_set_window(
            ep,
            b"window\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).window,
        );
    }
    if !lwp.is_null() {
        event_payload_set_pane(
            ep,
            b"old_pane\0".as_ptr() as *const ::core::ffi::c_char,
            lwp,
        );
    }
    event_payload_set_int(
        ep,
        b"marked\0".as_ptr() as *const ::core::ffi::c_char,
        !mwp.is_null() as ::core::ffi::c_int,
    );
    events_fire(
        b"marked-pane-changed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
    if !lwp.is_null() {
        (*lwp).flags |= PANE_REDRAW | PANE_STYLECHANGED | PANE_THEMECHANGED;
        server_redraw_window_borders((*lwp).window);
        server_status_window((*lwp).window);
    }
    if !mwp.is_null() {
        (*mwp).flags |= PANE_REDRAW | PANE_STYLECHANGED | PANE_THEMECHANGED;
        server_redraw_window_borders((*mwp).window);
        server_status_window((*mwp).window);
    }
    if window_pane_is_floating(wp) != 0 {
        window_redraw_active_switch((*wp).window, wp);
        window_set_active_pane((*wp).window, wp, 1 as ::core::ffi::c_int);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_select_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut entry: *const cmd_entry = cmd_get_entry(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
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
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut s: *mut session = (*target).s;
    let mut wp: *mut window_pane = (*target).wp;
    let mut lastwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut oo: *mut options = (*wp).options;
    let mut title: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut style: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut visible: ::core::ffi::c_int = 0;
    let mut Zflag: ::core::ffi::c_int = args_has(args, 'Z' as u_char);
    if entry == &raw const cmd_last_pane_entry || args_has(args, 'l' as u_char) != 0 {
        lastwp = (*w).last_panes.tqh_first;
        if lastwp.is_null() && window_count_panes(w, 1 as ::core::ffi::c_int) == 2 as u_int {
            lastwp = *(*((*(*w).active).entry.tqe_prev as *mut window_panes)).tqh_last;
            if lastwp.is_null() {
                lastwp = (*(*w).active).entry.tqe_next;
            }
        }
        if lastwp.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no last pane"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if args_has(args, 'e' as u_char) != 0 {
            (*lastwp).flags &= !PANE_INPUTOFF;
            server_redraw_window_borders((*lastwp).window);
            server_status_window((*lastwp).window);
        } else if args_has(args, 'd' as u_char) != 0 {
            (*lastwp).flags |= PANE_INPUTOFF;
            server_redraw_window_borders((*lastwp).window);
            server_status_window((*lastwp).window);
        } else {
            if !(*w).modal.is_null() && lastwp != (*w).modal {
                visible = 1 as ::core::ffi::c_int;
            } else {
                visible = window_pane_is_visible(lastwp);
            }
            if visible == 0 && window_push_zoom(w, 0 as ::core::ffi::c_int, Zflag) != 0 {
                server_redraw_window(w);
            }
            window_redraw_active_switch(w, lastwp);
            if window_set_active_pane(w, lastwp, 1 as ::core::ffi::c_int) != 0 {
                cmd_find_from_winlink(current, wl, 0 as ::core::ffi::c_int);
                cmd_select_pane_redraw(w);
            }
            if visible == 0 && window_pop_zoom(w) != 0 {
                server_redraw_window(w);
            }
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'm' as u_char) != 0 || args_has(args, 'M' as u_char) != 0 {
        return cmd_select_pane_marked_pane(self_0, item, io);
    }
    style = args_get(args, 'P' as u_char);
    if !style.is_null() {
        o = options_set_string(
            oo,
            b"window-style\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            style,
        );
        if o.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"bad style: ");
                message.c_str(style);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        options_set_string(
            oo,
            b"window-active-style\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            style,
        );
        (*wp).flags |= PANE_REDRAW | PANE_STYLECHANGED | PANE_THEMECHANGED;
    }
    if args_has(args, 'g' as u_char) != 0 {
        cmdq_print_c_str(
            item,
            options_get_string(oo, b"window-style\0".as_ptr() as *const ::core::ffi::c_char),
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'L' as u_char) != 0 {
        window_push_zoom(w, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
        wp = window_pane_find_left(wp);
        window_pop_zoom(w);
    } else if args_has(args, 'R' as u_char) != 0 {
        window_push_zoom(w, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
        wp = window_pane_find_right(wp);
        window_pop_zoom(w);
    } else if args_has(args, 'U' as u_char) != 0 {
        window_push_zoom(w, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
        wp = window_pane_find_up(wp);
        window_pop_zoom(w);
    } else if args_has(args, 'D' as u_char) != 0 {
        window_push_zoom(w, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
        wp = window_pane_find_down(wp);
        window_pop_zoom(w);
    }
    if wp.is_null() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'e' as u_char) != 0 {
        (*wp).flags &= !PANE_INPUTOFF;
        server_redraw_window_borders((*wp).window);
        server_status_window((*wp).window);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'd' as u_char) != 0 {
        (*wp).flags |= PANE_INPUTOFF;
        server_redraw_window_borders((*wp).window);
        server_status_window((*wp).window);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'T' as u_char) != 0 {
        title = format_single_from_target(io.core_handle(), item, args_get(args, 'T' as u_char));
        if screen_set_title(&raw mut (*wp).base, title, 0 as ::core::ffi::c_int) != 0 {
            ep = event_payload_create();
            cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
            event_payload_set_target(ep, &raw mut fs);
            event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
            event_payload_set_window(
                ep,
                b"window\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).window,
            );
            event_payload_set_string(
                ep,
                b"new_title\0".as_ptr() as *const ::core::ffi::c_char,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                title,
            );
            events_fire(
                b"pane-title-changed\0".as_ptr() as *const ::core::ffi::c_char,
                ep,
            );
            server_redraw_window_borders((*wp).window);
            server_status_window((*wp).window);
        }
        free(title as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if wp == (*w).active {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if !(*w).modal.is_null() && wp != (*w).modal {
        visible = 1 as ::core::ffi::c_int;
    } else {
        visible = window_pane_is_visible(wp);
    }
    if visible == 0 && window_push_zoom(w, 0 as ::core::ffi::c_int, Zflag) != 0 {
        server_redraw_window(w);
    }
    window_redraw_active_switch(w, wp);
    if window_set_active_pane(w, wp, 1 as ::core::ffi::c_int) != 0 {
        cmd_find_from_winlink_pane(current, wl, wp, 0 as ::core::ffi::c_int);
    }
    cmdq_insert_hook(
        s,
        item,
        current,
        b"after-select-pane\0".as_ptr() as *const ::core::ffi::c_char,
    );
    cmd_select_pane_redraw(w);
    if visible == 0 && window_pop_zoom(w) != 0 {
        server_redraw_window(w);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
