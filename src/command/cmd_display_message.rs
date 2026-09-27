use std::ffi::CStr;
use std::{mem, ptr};

pub use crate::app::server_client::client;
use crate::app::server_client::server_client_print;
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string, args_strtonum};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::cmd_find_best_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_target, cmdq_get_target_client, cmdq_print_c_str, cmdq_print_fmt,
};
pub use crate::format::format_tree;
pub use crate::format::json::json_node;
use crate::format::json::{json_destroy_node, json_parse, json_to_string};
use crate::format::{format_create, format_defaults, format_each, format_expand_time, format_free};
pub use crate::mux::session::session;
use crate::mux::window::window_pane_start_input;
pub use crate::mux::window::{window_pane, winlink};
use crate::ui::status::status_message_set;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::xstrdup;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const FORMAT_VERBOSE: i32 = 0x8 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const DISPLAY_MESSAGE_TEMPLATE: [::core::ffi::c_char; 96] = unsafe {
    mem::transmute::<[u8; 96], [::core::ffi::c_char; 96]>(
        *b"[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)\0",
    )
};
pub static cmd_display_message_entry: cmd_entry = cmd_entry {
    name: c"display-message",
    alias: Some(c"display"),
    args: args_parse {
        template: c"aCc:d:jlINpt:F:v",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aCIjlNpv] [-c target-client] [-d delay] [-F format] [-t target-pane] [message]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_C_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_display_message_exec,
};
/// What C's `cmdq_print` printed for a format key with no value: the tree
/// passed NULL to `%s`, which this platform's `printf` renders as `(null)`. An
/// empty value is a value and stays empty.
const NO_VALUE_TEXT: &[u8] = b"(null)";

unsafe fn cmd_display_message_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut c: *mut client = ptr::null_mut();
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut wp: *mut window_pane = target.pane();
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut msg: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut delay: i32 = -1 as i32;
    let mut flags: i32 = 0;
    let mut Nflag: i32 = args_has(args, 'N' as u8);
    let mut Cflag: i32 = args_has(args, 'C' as u8);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut count: u32 = args_count(args);
    let mut jn: *mut json_node = ptr::null_mut();
    if args_has(args, 'I' as u8) != 0 && args_has(args, 'j' as u8) == 0 {
        if wp.is_null() {
            return Ok(CmdFlow::Normal);
        }
        match window_pane_start_input(wp, item, &raw mut cause) {
            -1 => {
                cmdq_error_fmt(item, |message| message.c_str(cause));
                free(cause as *mut ::core::ffi::c_void);
                return Err(CmdError);
            }
            1 => return Ok(CmdFlow::Normal),
            0 => return Ok(CmdFlow::Wait),
            _ => {}
        }
    }
    if args_has(args, b'F') != 0 && count != 0 as u32 {
        cmdq_error_fmt(item, |message| message.bytes(b"only one of -F or argument must be given"));
        return Err(CmdError);
    }
    if args_has(args, b'd') != 0 {
        delay = args_strtonum(args, b'd', 0 as i64, UINT_MAX as i64, &raw mut cause) as i32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"delay ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
    }
    if count != 0 as u32 {
        template = args_string(args, 0 as u32);
    } else {
        template = args_get(args, b'F');
    }
    if args_has(args, 'j' as u8) != 0 && template.is_null() {
        template = b"\0".as_ptr() as *const ::core::ffi::c_char;
    } else if template.is_null() {
        template = DISPLAY_MESSAGE_TEMPLATE.as_ptr();
    }
    if !tc.is_null() && (*tc).session == s {
        c = tc;
    } else if !s.is_null() {
        c = cmd_find_best_client(s);
    } else {
        c = ptr::null_mut();
    }
    if args_has(args, 'v' as u8) != 0 {
        flags = FORMAT_VERBOSE;
    } else {
        flags = 0 as i32;
    }
    ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, flags);
    format_defaults(ft, c, s, wl, wp);
    if args_has(args, b'a') != 0 && args_has(args, 'j' as u8) == 0 {
        format_each(ft, |key, value| {
            cmdq_print_fmt(item, |message| {
                message.bytes(key.to_bytes());
                message.bytes(b"=");
                message.bytes(value.map_or(NO_VALUE_TEXT, CStr::to_bytes));
            });
        });
        format_free(ft);
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, 'l' as u8) != 0 {
        msg = xstrdup(template);
    } else {
        msg = format_expand_time(ft, template);
    }
    if args_has(args, 'j' as u8) != 0 {
        jn = json_parse(msg, &raw mut cause);
        if jn.is_null() {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            free(msg as *mut ::core::ffi::c_void);
            format_free(ft);
            return Err(CmdError);
        }
        free(msg as *mut ::core::ffi::c_void);
        msg = json_to_string(jn);
        json_destroy_node(jn);
    }
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.c_str(msg));
    } else if args_has(args, 'p' as u8) != 0 {
        cmdq_print_c_str(item, msg);
    } else if !tc.is_null() && (*tc).flags & CLIENT_CONTROL as u64 != 0 {
        let mut output = b"%message ".to_vec();
        output.extend_from_slice(std::ffi::CStr::from_ptr(msg).to_bytes());
        server_client_print(tc, 0 as i32, &output);
    } else if !tc.is_null() {
        status_message_set(tc, delay, 0 as i32, Nflag, Cflag, |message| message.c_str(msg));
    }
    free(msg as *mut ::core::ffi::c_void);
    format_free(ft);
    Ok(CmdFlow::Normal)
}
