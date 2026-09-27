pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{server_client_handle_key, server_client_handle_key_after};
use crate::command::arguments::args_strtonum_and_expand;
use crate::config::key_bindings::{
    KeyBinding, KeyTable, key_bindings_dispatch, key_bindings_get, key_bindings_get_table,
    key_bindings_unref_table,
};
use crate::platform::libc_bindings::{free, strtol};
use crate::terminal::tty_keys::MouseEvent;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_event, cmdq_get_target_client};
pub use crate::mux::session::session;
pub use crate::mux::window::window_mode_entry;
use crate::mux::window::window_pane_key;
pub use crate::mux::window::{window_pane, winlink};
use crate::terminal::grid::utf8_char;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::arguments::{args_count, args_has, args_string};
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_mouse_pane};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::config::key_string::parse_key;
use crate::config::options::options_get_number;
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::platform::xmalloc::xcalloc;
use crate::terminal::input::input_reset;
use crate::terminal::utf8::{Utf8Char, utf8_from_data, utf8_fromcstr, utf8_state};
pub const CLIENT_READONLY: i32 = 0x800 as i32;
pub static cmd_send_keys_entry: cmd_entry = cmd_entry {
    name: c"send-keys",
    alias: Some(c"send"),
    args: args_parse {
        template: c"c:FHKlMN:Rt:X",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_C_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL)
        .union(CmdEntryFlags::READ_ONLY),
    exec: cmd_send_keys_exec,
};
pub static cmd_send_prefix_entry: cmd_entry = cmd_entry {
    name: c"send-prefix",
    alias: None,
    args: args_parse {
        template: c"2t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-2] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_send_keys_exec,
};
unsafe extern "C" fn cmd_send_keys_inject_key(
    mut item: *mut cmdq_item,
    mut after: *mut cmdq_item,
    mut args: *mut Args,
    mut key: Key,
) -> *mut cmdq_item {
    let target = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut wp: *mut window_pane = target.pane();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut table: *mut KeyTable = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    let mut event: *mut key_event = ptr::null_mut();
    let mut new_after: *mut cmdq_item = after;
    if args_has(args, 'K' as u8) != 0 {
        if tc.is_null() {
            return item;
        }
        event = xcalloc(1 as usize, size_of::<key_event>()) as *mut key_event;
        (*event).key = key | KeyModifiers::SENT;
        (*event).m = MouseEvent::default();
        if after.is_null() {
            if server_client_handle_key(tc, event) != 0 as i32 {
                return item;
            }
        } else if server_client_handle_key_after(tc, event, after, &raw mut new_after) != 0 as i32 {
            return new_after;
        }
        free((*event).buf as *mut ::core::ffi::c_void);
        free(event as *mut ::core::ffi::c_void);
        return item;
    }
    wme = (*wp).current_mode();
    let mode_table = if wme.is_null() {
        None
    } else {
        crate::mux::window::window_mode_call(wme, |mode| mode.key_table(wme))
    };
    let Some(mode_table) = mode_table else {
        if window_pane_key(wp, tc, s, wl, key, ptr::null_mut()) != 0 as i32 {
            return ptr::null_mut();
        }
        return item;
    };
    table = key_bindings_get_table(mode_table.as_ptr(), true);
    bd = key_bindings_get(table, key.without_flags());
    if !bd.is_null() {
        (*table).add_reference();
        after = key_bindings_dispatch(bd, after, tc, ptr::null_mut(), target);
        key_bindings_unref_table(table);
    }
    return after;
}
unsafe extern "C" fn cmd_send_keys_inject_string(
    mut item: *mut cmdq_item,
    mut after: *mut cmdq_item,
    mut args: *mut Args,
    mut i: i32,
) -> *mut cmdq_item {
    let mut s: *const ::core::ffi::c_char = args_string(args, i as u32);
    let mut ud: *mut Utf8Char = ptr::null_mut();
    let mut r#loop: *mut Utf8Char = ptr::null_mut();
    let mut uc: utf8_char = 0;
    let mut key = Key::default();
    let mut endptr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut n: i64 = 0;
    let mut literal: i32 = 0;
    if args_has(args, 'H' as u8) != 0 {
        n = strtol(s, &raw mut endptr, 16 as i32);
        if *s as i32 == '\0' as i32 || n < 0 as i64 || n > 0xff as i64 || *endptr as i32 != '\0' as i32 {
            return item;
        }
        return cmd_send_keys_inject_key(item, after, args, Key::from(n as u64) | KeyModifiers::LITERAL);
    }
    literal = args_has(args, 'l' as u8);
    if literal == 0 {
        key = parse_key(::core::ffi::CStr::from_ptr(s).to_bytes()).unwrap_or(Key::UNKNOWN);
        if key != Key::NONE && key != Key::UNKNOWN {
            after = cmd_send_keys_inject_key(item, after, args, key);
            if !after.is_null() {
                return after;
            }
        }
        literal = 1 as i32;
    }
    if literal != 0 {
        ud = utf8_fromcstr(s);
        r#loop = ud;
        while (*r#loop).len() as i32 != 0 as i32 {
            's_81: {
                if (*r#loop).len() as i32 == 1 as i32 && (*r#loop).first_byte() as i32 <= 0x7f as i32 {
                    key = Key::from((*r#loop).first_byte() as u64);
                } else if utf8_from_data(r#loop, &raw mut uc).0 != utf8_state::UTF8_DONE.0 {
                    break 's_81;
                } else {
                    key = Key::from(uc as u64);
                }
                after = cmd_send_keys_inject_key(item, after, args, key);
            }
            r#loop = r#loop.offset(1);
        }
        free(ud as *mut ::core::ffi::c_void);
    }
    return after;
}
unsafe fn cmd_send_keys_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(self_0);
    let target = cmdq_get_target(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut wp: *mut window_pane = target.pane();
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut after: *mut cmdq_item = item;
    let mut key = Key::default();
    let mut np: u32 = 1 as u32;
    let count = args_count(args);
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    if !tc.is_null() && (*tc).flags & CLIENT_READONLY as u64 != 0 && args_has(args, 'X' as u8) == 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
        return Err(CmdError);
    }
    if args_has(args, 'N' as u8) != 0 {
        np = args_strtonum_and_expand(
            io.core_handle(),
            args,
            'N' as u8,
            1 as i64,
            UINT_MAX as i64,
            item,
            &raw mut cause,
        ) as u32;
        if !cause.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"repeat count ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
        if !wme.is_null() && (args_has(args, 'X' as u8) != 0 || count == 0 as u32) {
            if !(*wme)
                .state
                .as_ref()
                .expect("mode state")
                .supports_command()
            {
                cmdq_error_fmt(item, |message| message.bytes(b"not in a mode"));
                return Err(CmdError);
            }
            (*wme).prefix = np;
        }
    }
    if args_has(args, 'X' as u8) != 0 {
        if wme.is_null()
            || !(*wme)
                .state
                .as_ref()
                .expect("mode state")
                .supports_command()
        {
            cmdq_error_fmt(item, |message| message.bytes(b"not in a mode"));
            return Err(CmdError);
        }
        if !(*m).valid {
            m = ptr::null_mut();
        }
        crate::mux::window::window_mode_call(wme, |mode| mode.command(wme, tc, s, wl, args, m));
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, 'M' as u8) != 0 {
        wp = cmd_mouse_pane(m, &raw mut s, ptr::null_mut());
        if wp.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no mouse target"));
            return Err(CmdError);
        }
        window_pane_key(wp, tc, s, wl, (*m).key, m);
        return Ok(CmdFlow::Normal);
    }
    if cmd_get_entry(self_0) == &raw const cmd_send_prefix_entry {
        if args_has(args, '2' as u8) != 0 {
            key = Key::from(
                options_get_number((*s).options, b"prefix2\0".as_ptr() as *const ::core::ffi::c_char) as u64,
            );
        } else {
            key = Key::from(
                options_get_number((*s).options, b"prefix\0".as_ptr() as *const ::core::ffi::c_char) as u64,
            );
        }
        cmd_send_keys_inject_key(item, item, args, key);
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, 'R' as u8) != 0 {
        (*wp)
            .palette
            .reset();
        input_reset(crate::mux::window::window_pane_parser(wp), 1 as i32);
        (*wp)
            .flags
            .insert(
                crate::mux::window::PaneFlags::STYLECHANGED
                    | crate::mux::window::PaneFlags::THEMECHANGED
                    | crate::mux::window::PaneFlags::REDRAW,
            );
    }
    if count == 0 as u32 {
        if args_has(args, 'N' as u8) != 0 || args_has(args, 'R' as u8) != 0 {
            return Ok(CmdFlow::Normal);
        }
        after = if args_has(args, 'K' as u8) != 0 {
            item
        } else {
            ptr::null_mut()
        };
        while np != 0 as u32 {
            after = cmd_send_keys_inject_key(item, after, args, (*event).key);
            np -= 1;
        }
        return Ok(CmdFlow::Normal);
    }
    while np != 0 as u32 {
        for index in 0..count {
            after = cmd_send_keys_inject_string(item, after, args, index as i32);
        }
        np -= 1;
    }
    Ok(CmdFlow::Normal)
}
