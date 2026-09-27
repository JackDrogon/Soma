use crate::app::log::LogBytes;
pub use crate::app::server_client::client;
use crate::app::server_client::server_client_set_flags;
use crate::app::server_fn::{server_redraw_client, server_status_client};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, sscanf};
use crate::terminal::colour::Colour;
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{tty_clipboard_query, tty_set_size, tty_update_client_offset};
use crate::terminal::tty_keys::tty_keys_colours;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::{Args, parse_number};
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
pub use crate::mux::window::window;
use crate::mux::window::window_pane_find_by_id;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

pub use crate::platform::libc_bindings::{INT_MAX, NULL};
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000 as i32;
use crate::command::cmd::CmdEntryFlags;

macro_rules! sscanf_bytes {
    ($value:expr, $format:expr, $($output:expr),+ $(,)?) => {
        sscanf(
            build_c_string_or_fatal(|bytes| bytes.bytes($value)).as_ptr(),
            $format.as_ptr(),
            $($output),+
        )
    };
}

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
unsafe fn cmd_refresh_client_update_subscription(target_client: *mut client, value: &[u8]) {
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut format: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: i32 = 0;
    if monitor_parse(
        build_c_string_or_fatal(|output| output.bytes(value)).as_ptr(),
        &raw mut name,
        &raw mut r#type,
        &raw mut id,
        &raw mut format,
    ) != 0
    {
        control_remove_sub(target_client, build_c_string_or_fatal(|output| output.bytes(value)).as_ptr());
        return;
    }
    control_add_sub(target_client, name, r#type, id, format);
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
}
unsafe fn cmd_refresh_client_control_client_size(arguments: &Args, item: *mut cmdq_item) -> CmdResult {
    let mut tc: *mut client = cmdq_get_target_client(item);
    let size = arguments
        .get(b'C')
        .expect("the -C flag requires a value");
    let mut w: u32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let client_name = if (*tc)
        .name
        .is_null()
    {
        b"(null)".as_slice()
    } else {
        CStr::from_ptr((*tc).name).to_bytes()
    };
    if sscanf_bytes!(size, c"@%u:%ux%u", &raw mut w, &raw mut x, &raw mut y) == 3 {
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
            LogBytes::new(client_name)
        );
        control_set_window_size(tc, w, x, y);
        (*tc).flags |= CLIENT_WINDOWSIZECHANGED;
        recalculate_sizes_now(1 as i32);
        return Ok(CmdFlow::Normal);
    }
    if sscanf_bytes!(size, c"@%u:", &raw mut w) == 1 {
        crate::log_debug!(
            "cmd_refresh_client_control_client_size: client {} window @{w}: no size",
            LogBytes::new(client_name)
        );
        control_clear_window_size(tc, w);
        recalculate_sizes_now(1 as i32);
        return Ok(CmdFlow::Normal);
    }
    if sscanf_bytes!(size, c"%u,%u", &raw mut x, &raw mut y) != 2
        && sscanf_bytes!(size, c"%ux%u", &raw mut x, &raw mut y) != 2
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
enum ControlPaneUpdate {
    Offset(*mut client),
    Report(*mut tty),
}

unsafe fn cmd_refresh_client_update_control_pane(update: ControlPaneUpdate, value: &[u8]) {
    if !value.starts_with(b"%") {
        return;
    }
    let Some(split_index) = value
        .iter()
        .position(|byte| *byte == b':')
    else {
        return;
    };
    let (pane_name, report) = value.split_at(split_index);
    let mut pane_id = 0;
    if sscanf_bytes!(pane_name, c"%%%u", &raw mut pane_id) != 1 {
        return;
    }
    let pane_pointer = window_pane_find_by_id(PaneId::new(pane_id));
    if pane_pointer.is_null() {
        return;
    }
    let report = &report[1..];
    match update {
        ControlPaneUpdate::Offset(target_client) => match report {
            b"on" => control_set_pane_on(target_client, pane_pointer),
            b"off" => control_set_pane_off(target_client, pane_pointer),
            b"continue" => control_continue_pane(target_client, pane_pointer),
            b"pause" => control_pause_pane(target_client, pane_pointer),
            _ => {}
        },
        ControlPaneUpdate::Report(tty) => {
            let pane = &mut *pane_pointer;
            let mut foreground: Option<Colour> = pane.control_fg;
            let mut background: Option<Colour> = pane.control_bg;
            if tty_keys_colours(tty, report, &mut foreground, &mut background).is_err() {
                return;
            }
            if background != pane.control_bg {
                pane.flags
                    .insert(crate::mux::window::PaneFlags::THEMECHANGED);
            }
            pane.control_fg = foreground;
            pane.control_bg = background;
        }
    }
}
unsafe fn cmd_refresh_client_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let has = |flag| arguments.flag_count(flag) != 0;
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut w: *mut window = ptr::null_mut();
    let mut adjust: u32 = 0;
    if has(b'c') || has(b'L') || has(b'R') || has(b'U') || has(b'D') {
        if arguments.count() == 0 {
            adjust = 1 as u32;
        } else {
            let adjustment = arguments
                .string(0)
                .expect("the argument count was checked");
            adjust = match parse_number(adjustment, 1, INT_MAX as i64) {
                Ok(adjustment) => adjustment as u32,
                Err(cause) => {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"adjustment ");
                        message.bytes(cause);
                    });
                    return Err(CmdError);
                }
            };
        }
        if has(b'c') {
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
            if has(b'L') {
                if (*tc).pan_ox > adjust {
                    (*tc).pan_ox -= adjust;
                } else {
                    (*tc).pan_ox = 0 as u32;
                }
            } else if has(b'R') {
                let pan_x = &mut (*tc).pan_ox;
                *pan_x += adjust;
                let window_width = (*w).sx;
                let room = window_width.wrapping_sub((*tty).offset_width);
                *pan_x = (*pan_x).min(room);
            } else if has(b'U') {
                if (*tc).pan_oy > adjust {
                    (*tc).pan_oy -= adjust;
                } else {
                    (*tc).pan_oy = 0 as u32;
                }
            } else if has(b'D') {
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
    if has(b'l') {
        tty_clipboard_query(&raw mut (*tc).tty);
        return Ok(CmdFlow::Normal);
    }
    if let Some(flags) = arguments.get(b'F') {
        server_client_set_flags(tc, build_c_string_or_fatal(|output| output.bytes(flags)).as_ptr());
    }
    if let Some(flags) = arguments.get(b'f') {
        server_client_set_flags(tc, build_c_string_or_fatal(|output| output.bytes(flags)).as_ptr());
    }
    if let Some(report) = arguments.get(b'r') {
        cmd_refresh_client_update_control_pane(ControlPaneUpdate::Report(tty), report);
    }
    if has(b'A') {
        if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
            for value in arguments.flag_values(b'A') {
                let value = value
                    .string()
                    .expect("the -A flag requires a value");
                cmd_refresh_client_update_control_pane(ControlPaneUpdate::Offset(tc), value);
            }
            return Ok(CmdFlow::Normal);
        }
    } else if has(b'B') {
        if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
            for value in arguments.flag_values(b'B') {
                let value = value
                    .string()
                    .expect("the -B flag requires a value");
                cmd_refresh_client_update_subscription(tc, value);
            }
            return Ok(CmdFlow::Normal);
        }
    } else if has(b'C') {
        if (*tc).flags & CLIENT_CONTROL as u64 != 0 {
            return cmd_refresh_client_control_client_size(arguments, item);
        }
    } else {
        if has(b'S') {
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
