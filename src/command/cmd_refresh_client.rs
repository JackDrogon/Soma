use crate::app::log::LogBytes;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_set_flags;
use crate::app::server_fn::{server_redraw_client, server_status_client};
use crate::platform::libc_bindings::{free, sscanf, strchr, strcmp, strtonum};
use crate::terminal::colour::Colour;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{tty_clipboard_query, tty_set_size, tty_update_client_offset};
use crate::terminal::tty_keys::tty_keys_colours;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_flag_values, args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::control::{
    control_add_sub, control_clear_window_size, control_continue_pane, control_pause_pane, control_remove_sub,
    control_set_pane_off, control_set_pane_on, control_set_window_size,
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
pub use crate::command::cmd::cmd_entry_flag;

pub use crate::platform::libc_bindings::{INT_MAX, NULL};
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000 as i32;
use crate::command::cmd::CmdEntryFlags;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_STATUSFORCE: i32 = 0x80000 as i32;
pub const CLIENT_SIZECHANGED: i32 = 0x400000 as i32;
pub const CLIENT_WINDOWSIZECHANGED: u64 = 0x400000000 as u64;
pub static cmd_refresh_client_entry: cmd_entry = cmd_entry {
    name: c"refresh-client",
    alias: Some(c"refresh"),
    args: args_parse {
        template: c"A:B:cC:Df:r:F:lLRSt:U",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: cmd_refresh_client_exec,
};
unsafe extern "C" fn cmd_refresh_client_update_subscription(
    mut tc: *mut client,
    mut value: *const ::core::ffi::c_char,
) {
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut format: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: i32 = 0;
    if monitor_parse(value, &raw mut name, &raw mut r#type, &raw mut id, &raw mut format) != 0 as i32 {
        control_remove_sub(tc, value);
        return;
    }
    control_add_sub(tc, name, r#type, id, format);
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
}
unsafe fn cmd_refresh_client_control_client_size(args: *mut Args, item: *mut cmdq_item) -> CmdResult {
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut size: *const ::core::ffi::c_char = args_get(args, 'C' as u8);
    let mut w: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if sscanf(size, b"@%u:%ux%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut w, &raw mut x, &raw mut y)
        == 3 as i32
    {
        if x < WINDOW_MINIMUM as u32
            || x > WINDOW_MAXIMUM as u32
            || y < WINDOW_MINIMUM as u32
            || y > WINDOW_MAXIMUM as u32
        {
            cmdq_error_fmt(item, |message| message.bytes(b"size too small or too big"));
            return Err(CmdError);
        }
        crate::log_debug!(
            "cmd_refresh_client_control_client_size: client {} window @{w}: size {x}x{y}",
            LogBytes::c_str((*tc).name)
        );
        control_set_window_size(tc, w, x, y);
        (*tc).flags |= CLIENT_WINDOWSIZECHANGED;
        recalculate_sizes_now(1 as i32);
        return Ok(CmdFlow::Normal);
    }
    if sscanf(size, b"@%u:\0".as_ptr() as *const ::core::ffi::c_char, &raw mut w) == 1 as i32 {
        crate::log_debug!(
            "cmd_refresh_client_control_client_size: client {} window @{w}: no size",
            LogBytes::c_str((*tc).name)
        );
        control_clear_window_size(tc, w);
        recalculate_sizes_now(1 as i32);
        return Ok(CmdFlow::Normal);
    }
    if sscanf(size, b"%u,%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut x, &raw mut y) != 2 as i32
        && sscanf(size, b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut x, &raw mut y) != 2 as i32
    {
        cmdq_error_fmt(item, |message| message.bytes(b"bad size argument"));
        return Err(CmdError);
    }
    if x < WINDOW_MINIMUM as u32
        || x > WINDOW_MAXIMUM as u32
        || y < WINDOW_MINIMUM as u32
        || y > WINDOW_MAXIMUM as u32
    {
        cmdq_error_fmt(item, |message| message.bytes(b"size too small or too big"));
        return Err(CmdError);
    }
    tty_set_size(&raw mut (*tc).tty, x, y, 0 as u32, 0 as u32);
    (*tc).flags |= CLIENT_SIZECHANGED as u64;
    recalculate_sizes_now(1 as i32);
    Ok(CmdFlow::Normal)
}
unsafe extern "C" fn cmd_refresh_client_update_offset(
    mut tc: *mut client,
    mut value: *const ::core::ffi::c_char,
) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut split: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut pane: u32 = 0;
    if *value as i32 != '%' as i32 {
        return;
    }
    copy = xstrdup(value);
    split = strchr(copy, ':' as i32);
    if !split.is_null() {
        let c2rust_fresh0 = split;
        split = split.offset(1);
        *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
        if sscanf(copy, b"%%%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut pane) == 1 as i32 {
            wp = window_pane_find_by_id(PaneId::new(pane));
            if !wp.is_null() {
                if strcmp(split, b"on\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    control_set_pane_on(tc, wp);
                } else if strcmp(split, b"off\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    control_set_pane_off(tc, wp);
                } else if strcmp(split, b"continue\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    control_continue_pane(tc, wp);
                } else if strcmp(split, b"pause\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    control_pause_pane(tc, wp);
                }
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_report(mut tty: *mut tty, mut value: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut pane: u32 = 0;
    let mut fg: Option<Colour> = None;
    let mut bg: Option<Colour> = None;
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut split: *mut ::core::ffi::c_char = ptr::null_mut();
    if *value as i32 != '%' as i32 {
        return;
    }
    copy = xstrdup(value);
    split = strchr(copy, ':' as i32);
    if !split.is_null() {
        let c2rust_fresh1 = split;
        split = split.offset(1);
        *c2rust_fresh1 = '\0' as ::core::ffi::c_char;
        if sscanf(copy, b"%%%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut pane) == 1 as i32 {
            wp = window_pane_find_by_id(PaneId::new(pane));
            if !wp.is_null() {
                fg = (*wp).control_fg;
                bg = (*wp).control_bg;
                let reply = ::core::ffi::CStr::from_ptr(split).to_bytes();
                if tty_keys_colours(tty, reply, &mut fg, &mut bg).is_ok() {
                    if bg != (*wp).control_bg {
                        (*wp)
                            .flags
                            .insert(crate::mux::window::PaneFlags::THEMECHANGED);
                    }
                    (*wp).control_fg = fg;
                    (*wp).control_bg = bg;
                }
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe fn cmd_refresh_client_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut w: *mut window = ptr::null_mut();
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let mut adjust: u32 = 0;
    if args_has(args, 'c' as u8) != 0
        || args_has(args, 'L' as u8) != 0
        || args_has(args, 'R' as u8) != 0
        || args_has(args, 'U' as u8) != 0
        || args_has(args, 'D' as u8) != 0
    {
        if args_count(args) == 0 as u32 {
            adjust = 1 as u32;
        } else {
            adjust = strtonum(args_string(args, 0 as u32), 1 as i64, INT_MAX as i64, &raw mut errstr) as u32;
            if !errstr.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"adjustment ");
                    message.c_str(errstr);
                });
                return Err(CmdError);
            }
        }
        if args_has(args, 'c' as u8) != 0 {
            (*tc).pan_window = NULL;
        } else {
            let client = &*tc;
            let session = &*client.session;
            let current_winlink = &*session.current();
            w = current_winlink.window();
            if (*tc).pan_window != w as *mut ::core::ffi::c_void {
                (*tc).pan_window = w as *mut ::core::ffi::c_void;
                (*tc).pan_ox = (*tty).offset_x;
                (*tc).pan_oy = (*tty).offset_y;
            }
            // C's unsigned room wraps if the client fits one axis but exceeds the other.
            if args_has(args, 'L' as u8) != 0 {
                if (*tc).pan_ox > adjust {
                    (*tc).pan_ox -= adjust;
                } else {
                    (*tc).pan_ox = 0 as u32;
                }
            } else if args_has(args, 'R' as u8) != 0 {
                let pan_x = &mut (*tc).pan_ox;
                *pan_x += adjust;
                let window_width = (*w).sx;
                let room = window_width.wrapping_sub((*tty).offset_width);
                *pan_x = (*pan_x).min(room);
            } else if args_has(args, 'U' as u8) != 0 {
                if (*tc).pan_oy > adjust {
                    (*tc).pan_oy -= adjust;
                } else {
                    (*tc).pan_oy = 0 as u32;
                }
            } else if args_has(args, 'D' as u8) != 0 {
                let pan_y = &mut (*tc).pan_oy;
                *pan_y += adjust;
                let window_height = (*w).sy;
                let room = window_height.wrapping_sub((*tty).offset_height);
                *pan_y = (*pan_y).min(room);
            }
        }
        tty_update_client_offset(tc);
        server_redraw_client(tc);
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, 'l' as u8) != 0 {
        tty_clipboard_query(&raw mut (*tc).tty);
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, b'F') != 0 {
        server_client_set_flags(tc, args_get(args, b'F'));
    }
    if args_has(args, 'f' as u8) != 0 {
        server_client_set_flags(tc, args_get(args, 'f' as u8));
    }
    if args_has(args, 'r' as u8) != 0 {
        cmd_refresh_report(tty, args_get(args, 'r' as u8));
    }
    if args_has(args, 'A' as u8) != 0 {
        if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
            for value in args_flag_values(args, 'A' as u8) {
                cmd_refresh_client_update_offset(tc, value.string_ptr());
            }
            return Ok(CmdFlow::Normal);
        }
    } else if args_has(args, 'B' as u8) != 0 {
        if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
            for value in args_flag_values(args, 'B' as u8) {
                cmd_refresh_client_update_subscription(tc, value.string_ptr());
            }
            return Ok(CmdFlow::Normal);
        }
    } else if args_has(args, 'C' as u8) != 0 {
        if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
            return cmd_refresh_client_control_client_size(args, item);
        }
    } else {
        if args_has(args, 'S' as u8) != 0 {
            (*tc).flags |= CLIENT_STATUSFORCE as u64;
            server_status_client(tc);
        } else {
            (*tc).flags |= CLIENT_STATUSFORCE as u64;
            server_redraw_client(tc);
        }
        return Ok(CmdFlow::Normal);
    }
    cmdq_error_fmt(item, |message| message.bytes(b"not a control client"));
    Err(CmdError)
}
