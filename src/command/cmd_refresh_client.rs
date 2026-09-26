use crate::app::log::log_debug;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_set_flags;
use crate::app::server_fn::{server_redraw_client, server_status_client};
use crate::platform::libc_bindings::{free, sscanf, strchr, strcmp, strlen, strtonum};
use crate::terminal::colour::Colour;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{tty_clipboard_query, tty_set_size, tty_update_client_offset};
use crate::terminal::tty_keys::tty_keys_colours;

pub use crate::command::arguments::args;
use crate::command::arguments::{
    args_count, args_first_value, args_get, args_has, args_next_value, args_string, args_value,
};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::control::{
    control_add_sub, control_clear_window_size, control_continue_pane, control_pause_pane,
    control_remove_sub, control_set_pane_off, control_set_pane_on, control_set_window_size,
};
use crate::events::monitor::monitor_parse;
pub use crate::events::monitor::monitor_type;
use crate::mux::PaneId;
use crate::mux::resize::recalculate_sizes_now;
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{window, window_pane};
use crate::platform::xmalloc::xstrdup;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{INT_MAX, NULL, size_t, u_char, u_int, uint64_t};
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WINDOW_MINIMUM: ::core::ffi::c_int = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_STATUSFORCE: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const CLIENT_SIZECHANGED: ::core::ffi::c_int = 0x400000 as ::core::ffi::c_int;
pub const CLIENT_WINDOWSIZECHANGED: ::core::ffi::c_ulonglong =
    0x400000000 as ::core::ffi::c_ulonglong;
#[unsafe(no_mangle)]
pub static mut cmd_refresh_client_entry: cmd_entry = cmd_entry {
    name: b"refresh-client\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"refresh\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"A:B:cC:Df:r:F:lLRSt:U\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_AFTERHOOK | CMD_CLIENT_TFLAG,
    exec: Some(cmd_refresh_client_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item, &mut crate::app::driver::IoContext<'_>) -> cmd_retval),
};
unsafe extern "C" fn cmd_refresh_client_update_subscription(
    mut tc: *mut client,
    mut value: *const ::core::ffi::c_char,
) {
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut format: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: ::core::ffi::c_int = 0;
    if monitor_parse(
        value,
        &raw mut name,
        &raw mut r#type,
        &raw mut id,
        &raw mut format,
    ) != 0 as ::core::ffi::c_int
    {
        control_remove_sub(tc, value);
        return;
    }
    control_add_sub(tc, name, r#type, id, format);
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_client_control_client_size(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut size: *const ::core::ffi::c_char = args_get(args, 'C' as u_char);
    let mut w: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if sscanf(
        size,
        b"@%u:%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut w,
        &raw mut x,
        &raw mut y,
    ) == 3 as ::core::ffi::c_int
    {
        if x < WINDOW_MINIMUM as u_int
            || x > WINDOW_MAXIMUM as u_int
            || y < WINDOW_MINIMUM as u_int
            || y > WINDOW_MAXIMUM as u_int
        {
            cmdq_error_fmt(item, |message| message.bytes(b"size too small or too big"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        log_debug(
            b"%s: client %s window @%u: size %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_refresh_client_control_client_size\0".as_ptr() as *const ::core::ffi::c_char,
            (*tc).name,
            w,
            x,
            y,
        );
        control_set_window_size(tc, w, x, y);
        (*tc).flags =
            ((*tc).flags as ::core::ffi::c_ulonglong | CLIENT_WINDOWSIZECHANGED) as uint64_t;
        recalculate_sizes_now(1 as ::core::ffi::c_int);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if sscanf(
        size,
        b"@%u:\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut w,
    ) == 1 as ::core::ffi::c_int
    {
        log_debug(
            b"%s: client %s window @%u: no size\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_refresh_client_control_client_size\0".as_ptr() as *const ::core::ffi::c_char,
            (*tc).name,
            w,
        );
        control_clear_window_size(tc, w);
        recalculate_sizes_now(1 as ::core::ffi::c_int);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if sscanf(
        size,
        b"%u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut x,
        &raw mut y,
    ) != 2 as ::core::ffi::c_int
        && sscanf(
            size,
            b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut x,
            &raw mut y,
        ) != 2 as ::core::ffi::c_int
    {
        cmdq_error_fmt(item, |message| message.bytes(b"bad size argument"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if x < WINDOW_MINIMUM as u_int
        || x > WINDOW_MAXIMUM as u_int
        || y < WINDOW_MINIMUM as u_int
        || y > WINDOW_MAXIMUM as u_int
    {
        cmdq_error_fmt(item, |message| message.bytes(b"size too small or too big"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    tty_set_size(&raw mut (*tc).tty, x, y, 0 as u_int, 0 as u_int);
    (*tc).flags |= CLIENT_SIZECHANGED as uint64_t;
    recalculate_sizes_now(1 as ::core::ffi::c_int);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_refresh_client_update_offset(
    mut tc: *mut client,
    mut value: *const ::core::ffi::c_char,
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut split: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut pane: u_int = 0;
    if *value as ::core::ffi::c_int != '%' as ::core::ffi::c_int {
        return;
    }
    copy = xstrdup(value);
    split = strchr(copy, ':' as ::core::ffi::c_int);
    if !split.is_null() {
        let c2rust_fresh0 = split;
        split = split.offset(1);
        *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
        if sscanf(
            copy,
            b"%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut pane,
        ) == 1 as ::core::ffi::c_int
        {
            wp = window_pane_find_by_id(PaneId::new(pane));
            if !wp.is_null() {
                if strcmp(split, b"on\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    control_set_pane_on(tc, wp);
                } else if strcmp(split, b"off\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    control_set_pane_off(tc, wp);
                } else if strcmp(split, b"continue\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    control_continue_pane(tc, wp);
                } else if strcmp(split, b"pause\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    control_pause_pane(tc, wp);
                }
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_report(mut tty: *mut tty, mut value: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut pane: u_int = 0;
    let mut fg: Option<Colour> = None;
    let mut bg: Option<Colour> = None;
    let mut size: size_t = 0 as size_t;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut split: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if *value as ::core::ffi::c_int != '%' as ::core::ffi::c_int {
        return;
    }
    copy = xstrdup(value);
    split = strchr(copy, ':' as ::core::ffi::c_int);
    if !split.is_null() {
        let c2rust_fresh1 = split;
        split = split.offset(1);
        *c2rust_fresh1 = '\0' as ::core::ffi::c_char;
        if sscanf(
            copy,
            b"%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut pane,
        ) == 1 as ::core::ffi::c_int
        {
            wp = window_pane_find_by_id(PaneId::new(pane));
            if !wp.is_null() {
                fg = (*wp).control_fg;
                bg = (*wp).control_bg;
                if tty_keys_colours(
                    tty,
                    split,
                    strlen(split),
                    &raw mut size,
                    &raw mut fg,
                    &raw mut bg,
                ) == 0 as ::core::ffi::c_int
                {
                    if bg != (*wp).control_bg {
                        (*wp).flags |= PANE_THEMECHANGED;
                    }
                    (*wp).control_fg = fg;
                    (*wp).control_bg = bg;
                }
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_client_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut adjust: u_int = 0;
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    if args_has(args, 'c' as u_char) != 0
        || args_has(args, 'L' as u_char) != 0
        || args_has(args, 'R' as u_char) != 0
        || args_has(args, 'U' as u_char) != 0
        || args_has(args, 'D' as u_char) != 0
    {
        if args_count(args) == 0 as u_int {
            adjust = 1 as u_int;
        } else {
            adjust = strtonum(
                args_string(args, 0 as u_int),
                1 as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as u_int;
            if !errstr.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"adjustment ");
                    message.c_str(errstr);
                });
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        if args_has(args, 'c' as u_char) != 0 {
            (*tc).pan_window = NULL;
        } else {
            w = (*(*(*tc).session).curw).window;
            if (*tc).pan_window != w as *mut ::core::ffi::c_void {
                (*tc).pan_window = w as *mut ::core::ffi::c_void;
                (*tc).pan_ox = (*tty).oox;
                (*tc).pan_oy = (*tty).ooy;
            }
            if args_has(args, 'L' as u_char) != 0 {
                if (*tc).pan_ox > adjust {
                    (*tc).pan_ox = (*tc).pan_ox.wrapping_sub(adjust);
                } else {
                    (*tc).pan_ox = 0 as u_int;
                }
            } else if args_has(args, 'R' as u_char) != 0 {
                (*tc).pan_ox = (*tc).pan_ox.wrapping_add(adjust);
                if (*tc).pan_ox > (*w).sx.wrapping_sub((*tty).osx) {
                    (*tc).pan_ox = (*w).sx.wrapping_sub((*tty).osx);
                }
            } else if args_has(args, 'U' as u_char) != 0 {
                if (*tc).pan_oy > adjust {
                    (*tc).pan_oy = (*tc).pan_oy.wrapping_sub(adjust);
                } else {
                    (*tc).pan_oy = 0 as u_int;
                }
            } else if args_has(args, 'D' as u_char) != 0 {
                (*tc).pan_oy = (*tc).pan_oy.wrapping_add(adjust);
                if (*tc).pan_oy > (*w).sy.wrapping_sub((*tty).osy) {
                    (*tc).pan_oy = (*w).sy.wrapping_sub((*tty).osy);
                }
            }
        }
        tty_update_client_offset(tc);
        server_redraw_client(tc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'l' as u_char) != 0 {
        tty_clipboard_query(&raw mut (*tc).tty);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'F' as u_char) != 0 {
        server_client_set_flags(tc, args_get(args, 'F' as u_char));
    }
    if args_has(args, 'f' as u_char) != 0 {
        server_client_set_flags(tc, args_get(args, 'f' as u_char));
    }
    if args_has(args, 'r' as u_char) != 0 {
        cmd_refresh_report(tty, args_get(args, 'r' as u_char));
    }
    if args_has(args, 'A' as u_char) != 0 {
        if !(*tc).flags & CLIENT_CONTROL as uint64_t == 0 {
            av = args_first_value(args, 'A' as u_char);
            while !av.is_null() {
                cmd_refresh_client_update_offset(tc, (*av).c2rust_unnamed.string);
                av = args_next_value(av);
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else if args_has(args, 'B' as u_char) != 0 {
        if !(*tc).flags & CLIENT_CONTROL as uint64_t == 0 {
            av = args_first_value(args, 'B' as u_char);
            while !av.is_null() {
                cmd_refresh_client_update_subscription(tc, (*av).c2rust_unnamed.string);
                av = args_next_value(av);
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else if args_has(args, 'C' as u_char) != 0 {
        if !(*tc).flags & CLIENT_CONTROL as uint64_t == 0 {
            return cmd_refresh_client_control_client_size(self_0, item, io);
        }
    } else {
        if args_has(args, 'S' as u_char) != 0 {
            (*tc).flags |= CLIENT_STATUSFORCE as uint64_t;
            server_status_client(tc);
        } else {
            (*tc).flags |= CLIENT_STATUSFORCE as uint64_t;
            server_redraw_client(tc);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmdq_error_fmt(item, |message| message.bytes(b"not a control client"));
    return cmd_retval::CMD_RETURN_ERROR;
}
