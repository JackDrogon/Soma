pub use crate::app::server_client::client;
use crate::app::server_client::server_client_print;
pub use crate::command::arguments::args;
use crate::command::arguments::{args_count, args_get, args_has, args_string, args_strtonum};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd_find::cmd_find_best_client;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_target, cmdq_get_target_client, cmdq_print_c_str,
    cmdq_print_fmt,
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
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{UINT_MAX, u_char, u_int, uint64_t};
use crate::platform::xmalloc::xstrdup;
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_CFLAG: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const FORMAT_VERBOSE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const DISPLAY_MESSAGE_TEMPLATE: [::core::ffi::c_char; 96] = unsafe {
    ::core::mem::transmute::<
        [u8; 96],
        [::core::ffi::c_char; 96],
    >(
        *b"[#{session_name}] #{window_index}:#{window_name}, current pane #{pane_index} - (%H:%M %d-%b-%y)\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_display_message_entry: cmd_entry = cmd_entry {
    name: b"display-message\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"display\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aCc:d:jlINpt:F:v\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-aCIjlNpv] [-c target-client] [-d delay] [-F format] [-t target-pane] [message]\0"
        .as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK | CMD_CLIENT_CFLAG | CMD_CLIENT_CANFAIL,
    exec: Some(
        cmd_display_message_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_display_message_each(
    mut key: *const ::core::ffi::c_char,
    mut value: *const ::core::ffi::c_char,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut item: *mut cmdq_item = arg as *mut cmdq_item;
    cmdq_print_fmt(item, |message| {
        message.c_str(key);
        message.bytes(b"=");
        message.c_str(value);
    });
}
unsafe extern "C" fn cmd_display_message_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut msg: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut delay: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut flags: ::core::ffi::c_int = 0;
    let mut Nflag: ::core::ffi::c_int = args_has(args, 'N' as u_char);
    let mut Cflag: ::core::ffi::c_int = args_has(args, 'C' as u_char);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut count: u_int = args_count(args);
    let mut jn: *mut json_node = ::core::ptr::null_mut::<json_node>();
    if args_has(args, 'I' as u_char) != 0 && args_has(args, 'j' as u_char) == 0 {
        if wp.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        match window_pane_start_input(wp, item, &raw mut cause) {
            -1 => {
                cmdq_error_fmt(item, |message| message.c_str(cause));
                free(cause as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            1 => return cmd_retval::CMD_RETURN_NORMAL,
            0 => return cmd_retval::CMD_RETURN_WAIT,
            _ => {}
        }
    }
    if args_has(args, 'F' as u_char) != 0 && count != 0 as u_int {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"only one of -F or argument must be given")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'd' as u_char) != 0 {
        delay = args_strtonum(
            args,
            'd' as u_char,
            0 as ::core::ffi::c_longlong,
            UINT_MAX as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"delay ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if count != 0 as u_int {
        template = args_string(args, 0 as u_int);
    } else {
        template = args_get(args, 'F' as u_char);
    }
    if args_has(args, 'j' as u_char) != 0 && template.is_null() {
        template = b"\0".as_ptr() as *const ::core::ffi::c_char;
    } else if template.is_null() {
        template = DISPLAY_MESSAGE_TEMPLATE.as_ptr();
    }
    if !tc.is_null() && (*tc).session == s {
        c = tc;
    } else if !s.is_null() {
        c = cmd_find_best_client(s);
    } else {
        c = ::core::ptr::null_mut::<client>();
    }
    if args_has(args, 'v' as u_char) != 0 {
        flags = FORMAT_VERBOSE;
    } else {
        flags = 0 as ::core::ffi::c_int;
    }
    ft = format_create(
        io.core_handle(),
        cmdq_get_client(item),
        item,
        FORMAT_NONE,
        flags,
    );
    format_defaults(ft, c, s, wl, wp);
    if args_has(args, 'a' as u_char) != 0 && args_has(args, 'j' as u_char) == 0 {
        format_each(
            ft,
            Some(
                cmd_display_message_each
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *const ::core::ffi::c_char,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
            item as *mut ::core::ffi::c_void,
        );
        format_free(ft);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'l' as u_char) != 0 {
        msg = xstrdup(template);
    } else {
        msg = format_expand_time(ft, template);
    }
    if args_has(args, 'j' as u_char) != 0 {
        jn = json_parse(msg, &raw mut cause);
        if jn.is_null() {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            free(msg as *mut ::core::ffi::c_void);
            format_free(ft);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        free(msg as *mut ::core::ffi::c_void);
        msg = json_to_string(jn);
        json_destroy_node(jn);
    }
    if cmdq_get_client(item).is_null() {
        cmdq_error_fmt(item, |message| message.c_str(msg));
    } else if args_has(args, 'p' as u_char) != 0 {
        cmdq_print_c_str(item, msg);
    } else if !tc.is_null() && (*tc).flags & CLIENT_CONTROL as uint64_t != 0 {
        let mut output = b"%message ".to_vec();
        output.extend_from_slice(std::ffi::CStr::from_ptr(msg).to_bytes());
        server_client_print(tc, 0 as ::core::ffi::c_int, &output);
    } else if !tc.is_null() {
        status_message_set(
            tc,
            delay,
            0 as ::core::ffi::c_int,
            Nflag,
            Cflag,
            |message| message.c_str(msg),
        );
    }
    free(msg as *mut ::core::ffi::c_void);
    format_free(ft);
    return cmd_retval::CMD_RETURN_NORMAL;
}
