use crate::app::server_client::server_client_handle_key;
pub use crate::app::server_client::{Client, KeyEvent};
use crate::command::arguments::args_strtonum_and_expand;
use crate::config::key_bindings::{KeyTableRef, key_bindings_dispatch};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, strtol};
use crate::terminal::tty_keys::MouseEvent;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{CmdCtx, QueueItemId};
use crate::config::options::number as option_number;
pub use crate::mux::session::Session;
use crate::mux::window::ModeCommandArgs;
use crate::mux::window::window_pane_key;
pub use crate::mux::window::{Pane, WinLink};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_mouse_pane};

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
pub use crate::platform::libc_bindings::UINT_MAX;
use crate::terminal::input::input_reset;
use crate::terminal::utf8::{Utf8DecodeStatus, utf8_from_bytes, utf8_from_data};

pub static cmd_send_keys_entry: CommandEntry = CommandEntry {
    name: c"send-keys",
    alias: Some(c"send"),
    args: ArgumentParseSpec {
        template: c"c:FHKlMN:Rt:X",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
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
pub static cmd_send_prefix_entry: CommandEntry = CommandEntry {
    name: c"send-prefix",
    alias: None,
    args: ArgumentParseSpec {
        template: c"2t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-2] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_send_keys_exec,
};
unsafe fn cmd_send_keys_inject_key(
    ctx: &CmdCtx<'_, '_>,
    mut after: Option<QueueItemId>,
    arguments: &Args,
    mut key: Key,
) -> Option<QueueItemId> {
    let item = ctx.item_id();
    let target = ctx.target();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut wp: *mut Pane = target.pane();
    if arguments.flag_count(b'K') != 0 {
        if tc.is_null() {
            return Some(item);
        }
        let client_key = (*tc)
            .model_key
            .expect("target client is not registered");
        let event = KeyEvent {
            key: key | KeyModifiers::SENT,
            ..KeyEvent::default()
        };
        if after.is_none() {
            if server_client_handle_key(ctx.core(), client_key, event, None).is_some() {
                return Some(item);
            }
        } else if let Some(new_after) = server_client_handle_key(ctx.core(), client_key, event, after) {
            return Some(new_after);
        }
        return Some(item);
    }
    let mode_table = if let Some(mode_id) = (*wp).current_mode_id() {
        ctx.core()
            .with_mode(mode_id, |mode| mode.key_table())
            .flatten()
    } else {
        None
    };
    let Some(mode_table) = mode_table else {
        if window_pane_key(wp, tc, s, wl, key, ptr::null_mut()) != 0 as i32 {
            return None;
        }
        return Some(item);
    };
    let table = KeyTableRef::lookup(mode_table.to_bytes(), true).expect("created mode key table should exist");
    let binding = table
        .table()
        .binding_cloned(key.without_flags());
    if let Some(binding) = binding {
        let dispatched = key_bindings_dispatch(&binding, after, tc, None, target);
        after = Some(dispatched);
    }
    return after;
}
unsafe fn cmd_send_keys_inject_string(
    ctx: &CmdCtx<'_, '_>,
    mut after: Option<QueueItemId>,
    arguments: &Args,
    index: usize,
) -> Option<QueueItemId> {
    let string = arguments
        .string(index)
        .expect("the argument index was checked");
    let mut key = Key::default();
    let mut endptr: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut n: i64 = 0;
    let mut literal: i32 = 0;
    if arguments.flag_count(b'H') != 0 {
        let c_string = build_c_string_or_fatal(|output| output.bytes(string));
        n = strtol(c_string.as_ptr(), &raw mut endptr, 16 as i32);
        if string.is_empty() || n < 0 as i64 || n > 0xff as i64 || *endptr as i32 != '\0' as i32 {
            return Some(ctx.item_id());
        }
        return cmd_send_keys_inject_key(ctx, after, arguments, Key::from(n as u64) | KeyModifiers::LITERAL);
    }
    literal = i32::from(arguments.flag_count(b'l') != 0);
    if literal == 0 {
        key = Key::from_name(string).unwrap_or(Key::UNKNOWN);
        if key != Key::NONE && key != Key::UNKNOWN {
            after = cmd_send_keys_inject_key(ctx, after, arguments, key);
            if after.is_some() {
                return after;
            }
        }
        literal = 1 as i32;
    }
    if literal != 0 {
        let characters = utf8_from_bytes(string);
        let mut character = characters;
        while !(*character).is_empty() {
            's_81: {
                if (*character).len() == 1 && (*character).first_byte() <= 0x7f {
                    key = Key::from(u64::from((*character).first_byte()));
                } else if let (Utf8DecodeStatus::UTF8_DONE, packed) = utf8_from_data(&*character) {
                    key = Key::from(u64::from(packed));
                } else {
                    break 's_81;
                }
                after = cmd_send_keys_inject_key(ctx, after, arguments, key);
            }
            character = character.offset(1);
        }
        free(characters.cast());
    }
    return after;
}
unsafe fn cmd_send_keys_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(self_0);
    let arguments = &*args;
    let target = ctx.target();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut wp: *mut Pane = target.pane();
    let event = &mut *ctx.event();
    let mut m: *mut MouseEvent = &raw mut event.m;
    let mode_id = (*wp).current_mode_id();
    let mut after = Some(ctx.item_id());
    let mut key = Key::default();
    let mut np: u32 = 1 as u32;
    let count = arguments.count();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    if !tc.is_null()
        && (*tc)
            .flags
            .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
        && arguments.flag_count(b'X') == 0
    {
        ctx.error_fmt(|message| message.bytes(b"client is read-only"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'N') != 0 {
        np = args_strtonum_and_expand(
            ctx.core_handle(),
            args,
            'N' as u8,
            1 as i64,
            UINT_MAX as i64,
            ctx.item_id(),
            &raw mut cause,
        ) as u32;
        if !cause.is_null() {
            ctx.error_fmt(|message| {
                message.bytes(b"repeat count ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
        if let Some(mode_id) = mode_id
            && (arguments.flag_count(b'X') != 0 || count == 0)
        {
            let supports_command = ctx
                .core()
                .with_mode(mode_id, |mode| {
                    let supports_command = mode.supports_command();
                    if supports_command {
                        mode.set_prefix(np);
                    }
                    supports_command
                })
                .expect("active mode disappeared while setting its prefix");
            if !supports_command {
                ctx.error_fmt(|message| message.bytes(b"not in a mode"));
                return Err(CmdError);
            }
        }
    }
    if arguments.flag_count(b'X') != 0 {
        let Some(mode_id) = mode_id else {
            ctx.error_fmt(|message| message.bytes(b"not in a mode"));
            return Err(CmdError);
        };
        let supports_command = ctx
            .core()
            .with_mode(mode_id, |mode| mode.supports_command())
            .expect("active mode disappeared before command dispatch");
        if !supports_command {
            ctx.error_fmt(|message| message.bytes(b"not in a mode"));
            return Err(CmdError);
        }
        if !(*m).valid {
            m = ptr::null_mut();
        }
        let client = tc
            .as_ref()
            .and_then(|client| client.model_key);
        let session = s
            .as_ref()
            .and_then(|session| session.key);
        let winlink = wl
            .as_ref()
            .and_then(|winlink| winlink.key);
        ctx.core()
            .with_mode(mode_id, |mode| {
                mode.command(ModeCommandArgs {
                    client,
                    session,
                    winlink,
                    arguments,
                    mouse: m.as_mut(),
                })
            });
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'M') != 0 {
        wp = cmd_mouse_pane(m, &raw mut s, ptr::null_mut());
        if wp.is_null() {
            ctx.error_fmt(|message| message.bytes(b"no mouse target"));
            return Err(CmdError);
        }
        window_pane_key(wp, tc, s, wl, (*m).key, m);
        return Ok(CmdFlow::Normal);
    }
    if cmd_get_entry(self_0) == &raw const cmd_send_prefix_entry {
        if arguments.flag_count(b'2') != 0 {
            key = Key::from(option_number(ctx.core(), (*s).option_owner(), b"prefix2") as u64);
        } else {
            key = Key::from(option_number(ctx.core(), (*s).option_owner(), b"prefix") as u64);
        }
        cmd_send_keys_inject_key(ctx, Some(ctx.item_id()), arguments, key);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'R') != 0 {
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
    if count == 0 {
        if arguments.flag_count(b'N') != 0 || arguments.flag_count(b'R') != 0 {
            return Ok(CmdFlow::Normal);
        }
        after = if arguments.flag_count(b'K') != 0 {
            Some(ctx.item_id())
        } else {
            None
        };
        while np != 0 as u32 {
            after = cmd_send_keys_inject_key(ctx, after, arguments, event.key);
            np -= 1;
        }
        return Ok(CmdFlow::Normal);
    }
    while np != 0 as u32 {
        for index in 0..count {
            after = cmd_send_keys_inject_string(ctx, after, arguments, index);
        }
        np -= 1;
    }
    Ok(CmdFlow::Normal)
}
