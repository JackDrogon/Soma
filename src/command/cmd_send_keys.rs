pub use crate::app::server_client::{client, key_event, mouse_event};
use crate::app::server_client::{server_client_handle_key, server_client_handle_key_after};
use crate::command::arguments::args_strtonum_and_expand;
pub use crate::command::cmd_find::cmd_find_state;
use crate::config::key_bindings::{
    key_binding, key_bindings_dispatch, key_bindings_get, key_bindings_get_table,
    key_bindings_unref_table, key_table,
};
use crate::platform::libc_bindings::{free, memset, strtol};

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_event, cmdq_get_target_client};
pub use crate::mux::session::session;
pub use crate::mux::window::window_mode_entry;
use crate::mux::window::window_pane_key;
pub use crate::mux::window::{window_pane, winlink};
use crate::terminal::grid::{utf8_char, utf8_data};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{args_count, args_has, args_string};
use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_mouse_pane};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
pub use crate::config::key_string::key_code;
use crate::config::key_string::key_code_special;
use crate::config::key_string::key_string_lookup_string;
use crate::config::options::options_get_number;
pub use crate::platform::libc_bindings::{UINT_MAX, size_t, u_char, u_int, uint64_t};
use crate::platform::xmalloc::xcalloc;
use crate::terminal::colour::colour_palette_clear;
use crate::terminal::input::input_reset;
use crate::terminal::utf8::{utf8_from_data, utf8_fromcstr, utf8_state};
pub const KEYC_LITERAL: ::core::ffi::c_ulonglong = 0x1000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_SENT: ::core::ffi::c_ulonglong = 0x40000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_FLAGS: ::core::ffi::c_ulonglong = 0xff000000000000 as ::core::ffi::c_ulonglong;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_READONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_CFLAG: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_send_keys_entry: cmd_entry = cmd_entry {
    name: b"send-keys\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"send\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"c:FHKlMN:Rt:X\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]\0".as_ptr()
        as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK | CMD_CLIENT_CFLAG | CMD_CLIENT_CANFAIL | CMD_READONLY,
    exec: Some(
        cmd_send_keys_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_send_prefix_entry: cmd_entry = cmd_entry {
    name: b"send-prefix\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"2t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-2] [-t target-pane]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_send_keys_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_send_keys_inject_key(
    mut item: *mut cmdq_item,
    mut after: *mut cmdq_item,
    mut args: *mut args,
    mut key: key_code,
) -> *mut cmdq_item {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut table: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut event: *mut key_event = ::core::ptr::null_mut::<key_event>();
    let mut new_after: *mut cmdq_item = after;
    if args_has(args, 'K' as u_char) != 0 {
        if tc.is_null() {
            return item;
        }
        event = xcalloc(1 as size_t, ::core::mem::size_of::<key_event>()) as *mut key_event;
        (*event).key = (key | KEYC_SENT) as key_code;
        memset(
            &raw mut (*event).m as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<mouse_event>(),
        );
        if after.is_null() {
            if server_client_handle_key(tc, event) != 0 as ::core::ffi::c_int {
                return item;
            }
        } else if server_client_handle_key_after(tc, event, after, &raw mut new_after)
            != 0 as ::core::ffi::c_int
        {
            return new_after;
        }
        free((*event).buf as *mut ::core::ffi::c_void);
        free(event as *mut ::core::ffi::c_void);
        return item;
    }
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*(*wme).mode).key_table.is_none() {
        if window_pane_key(wp, tc, s, wl, key, ::core::ptr::null_mut::<mouse_event>())
            != 0 as ::core::ffi::c_int
        {
            return ::core::ptr::null_mut::<cmdq_item>();
        }
        return item;
    }
    table = key_bindings_get_table(
        (*(*wme).mode).key_table.expect("non-null function pointer")(wme),
        1 as ::core::ffi::c_int,
    );
    bd = key_bindings_get(table, key & !KEYC_MASK_FLAGS);
    if !bd.is_null() {
        (*table).references = (*table).references.wrapping_add(1);
        after = key_bindings_dispatch(bd, after, tc, ::core::ptr::null_mut::<key_event>(), target);
        key_bindings_unref_table(table);
    }
    return after;
}
unsafe extern "C" fn cmd_send_keys_inject_string(
    mut item: *mut cmdq_item,
    mut after: *mut cmdq_item,
    mut args: *mut args,
    mut i: ::core::ffi::c_int,
) -> *mut cmdq_item {
    let mut s: *const ::core::ffi::c_char = args_string(args, i as u_int);
    let mut ud: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut r#loop: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut uc: utf8_char = 0;
    let mut key: key_code = 0;
    let mut endptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut n: ::core::ffi::c_long = 0;
    let mut literal: ::core::ffi::c_int = 0;
    if args_has(args, 'H' as u_char) != 0 {
        n = strtol(s, &raw mut endptr, 16 as ::core::ffi::c_int);
        if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
            || n < 0 as ::core::ffi::c_long
            || n > 0xff as ::core::ffi::c_long
            || *endptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        {
            return item;
        }
        return cmd_send_keys_inject_key(item, after, args, KEYC_LITERAL | n as key_code);
    }
    literal = args_has(args, 'l' as u_char);
    if literal == 0 {
        key = key_string_lookup_string(s);
        if key != key_code_special::KEYC_NONE.0 as key_code
            && key != key_code_special::KEYC_UNKNOWN.0 as key_code
        {
            after = cmd_send_keys_inject_key(item, after, args, key);
            if !after.is_null() {
                return after;
            }
        }
        literal = 1 as ::core::ffi::c_int;
    }
    if literal != 0 {
        ud = utf8_fromcstr(s);
        r#loop = ud;
        while (*r#loop).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
            's_81: {
                if (*r#loop).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
                    && (*r#loop).data[0usize] as ::core::ffi::c_int <= 0x7f as ::core::ffi::c_int
                {
                    key = (*r#loop).data[0usize] as key_code;
                } else if utf8_from_data(r#loop, &raw mut uc).0 != utf8_state::UTF8_DONE.0 {
                    break 's_81;
                } else {
                    key = uc as key_code;
                }
                after = cmd_send_keys_inject_key(item, after, args, key);
            }
            r#loop = r#loop.offset(1);
        }
        free(ud as *mut ::core::ffi::c_void);
    }
    return after;
}
unsafe extern "C" fn cmd_send_keys_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut wp: *mut window_pane = (*target).wp;
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut m: *mut mouse_event = &raw mut (*event).m;
    let mut wme: *mut window_mode_entry = (*wp).modes.tqh_first;
    let mut after: *mut cmdq_item = item;
    let mut key: key_code = 0;
    let mut i: u_int = 0;
    let mut np: u_int = 1 as u_int;
    let mut count: u_int = args_count(args);
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if !tc.is_null()
        && (*tc).flags & CLIENT_READONLY as uint64_t != 0
        && args_has(args, 'X' as u_char) == 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'N' as u_char) != 0 {
        np = args_strtonum_and_expand(
            io.core_handle(),
            args,
            'N' as u_char,
            1 as ::core::ffi::c_longlong,
            UINT_MAX as ::core::ffi::c_longlong,
            item,
            &raw mut cause,
        ) as u_int;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"repeat count ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if !wme.is_null() && (args_has(args, 'X' as u_char) != 0 || count == 0 as u_int) {
            if (*(*wme).mode).command.is_none() {
                cmdq_error_fmt(item, |message| message.bytes(b"not in a mode"));
                return cmd_retval::CMD_RETURN_ERROR;
            }
            (*wme).prefix = np;
        }
    }
    if args_has(args, 'X' as u_char) != 0 {
        if wme.is_null() || (*(*wme).mode).command.is_none() {
            cmdq_error_fmt(item, |message| message.bytes(b"not in a mode"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if (*m).valid == 0 {
            m = ::core::ptr::null_mut::<mouse_event>();
        }
        (*(*wme).mode).command.expect("non-null function pointer")(
            wme,
            tc as *mut crate::app::server_client::client,
            s,
            wl,
            args,
            m as *mut crate::app::server_client::mouse_event,
        );
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'M' as u_char) != 0 {
        wp = cmd_mouse_pane(m, &raw mut s, ::core::ptr::null_mut::<*mut winlink>());
        if wp.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no mouse target"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        window_pane_key(wp, tc, s, wl, (*m).key, m);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if cmd_get_entry(self_0) == &raw const cmd_send_prefix_entry {
        if args_has(args, '2' as u_char) != 0 {
            key = options_get_number(
                (*s).options,
                b"prefix2\0".as_ptr() as *const ::core::ffi::c_char,
            ) as key_code;
        } else {
            key = options_get_number(
                (*s).options,
                b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
            ) as key_code;
        }
        cmd_send_keys_inject_key(item, item, args, key);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'R' as u_char) != 0 {
        colour_palette_clear(&raw mut (*wp).palette);
        input_reset((*wp).ictx, 1 as ::core::ffi::c_int);
        (*wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED | PANE_REDRAW;
    }
    if count == 0 as u_int {
        if args_has(args, 'N' as u_char) != 0 || args_has(args, 'R' as u_char) != 0 {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        after = if args_has(args, 'K' as u_char) != 0 {
            item
        } else {
            ::core::ptr::null_mut::<cmdq_item>()
        };
        while np != 0 as u_int {
            after = cmd_send_keys_inject_key(item, after, args, (*event).key);
            np = np.wrapping_sub(1);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    while np != 0 as u_int {
        i = 0 as u_int;
        while i < count {
            after = cmd_send_keys_inject_string(item, after, args, i as ::core::ffi::c_int);
            i = i.wrapping_add(1);
        }
        np = np.wrapping_sub(1);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
