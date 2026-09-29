pub use crate::app::server_client::Client;
pub use crate::command::cmd_find::FindState;
use crate::platform::libc_bindings::free;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::format_single;
pub use crate::mux::session::Session;

pub use crate::mux::window::WinLink;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::server_fn::{server_redraw_session, server_redraw_session_group, server_status_session_group};
use crate::app::tmux::{check_name, clean_name};
use crate::command::cmd_find::cmd_find_from_winlink;
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::session_set_current;
use crate::mux::spawn::SpawnContext;
use crate::mux::spawn::spawn_window;
use crate::mux::window::{winlink_find_by_index, winlink_shuffle_up, winlinks_first, winlinks_next};
use bstr::BString;
pub const SPAWN_KILL: i32 = 0x1 as i32;
pub const SPAWN_DETACHED: i32 = 0x2 as i32;
pub const SPAWN_EMPTY: i32 = 0x40 as i32;
pub const NEW_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static cmd_new_window_entry: CommandEntry = CommandEntry {
    name: c"new-window",
    alias: Some(c"neww"),
    args: ArgumentParseSpec {
        template: c"abc:de:EF:kn:PSt:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_window_exec,
};
unsafe fn cmd_new_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut c: *mut Client = ctx.client();
    let mut current: *mut FindState = ctx.current();
    let target = ctx.target();
    let mut sc = SpawnContext::default();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut new_wl: *mut WinLink = ptr::null_mut();
    let mut idx: i32 = target.index;
    let mut before: i32 = 0;
    let count = arguments.count();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut window_name: Option<BString> = None;
    let mut new_target = FindState::default();
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    if arguments.flag_count(b'E') != 0 && count != 0 && (count != 1 || !has_empty_command) {
        ctx.error_fmt(|message| message.bytes(b"command cannot be given for empty pane"));
        return Err(CmdError);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded =
            format_single(ctx.core_handle(), ctx.item_id(), name_format, c, s, ptr::null_mut(), ptr::null_mut());
        if !check_name(&expanded) {
            ctx.error_fmt(|message| {
                message.bytes(b"invalid window name: ");
                message.bytes(&expanded);
            });
            return Err(CmdError);
        }
        window_name = clean_name(&expanded, false);
    }
    if arguments.flag_count(b'S') != 0 {
        if idx != -1 as i32 {
            new_wl = winlink_find_by_index(&raw mut (*s).windows, idx);
        } else if let Some(window_name) = &window_name {
            let expanded = format_single(
                ctx.core_handle(),
                ctx.item_id(),
                window_name,
                c,
                s,
                ptr::null_mut(),
                ptr::null_mut(),
            );
            wl = winlinks_first(&raw mut (*s).windows);
            while !wl.is_null() {
                let winlink = &*wl;
                let window = &*winlink.window();
                if window.name == expanded {
                    if new_wl.is_null() {
                        new_wl = wl;
                    } else {
                        ctx.error_fmt(|message| {
                            message.bytes(b"multiple windows named ");
                            message.bytes(window_name);
                        });
                        return Err(CmdError);
                    }
                }
                wl = winlinks_next(wl);
            }
        }
    }
    if !new_wl.is_null() {
        if arguments.flag_count(b'd') != 0 {
            return Ok(CmdFlow::Normal);
        }
        if session_set_current(s, new_wl) == 0 as i32 {
            server_redraw_session(s);
        }
        if !c.is_null()
            && !(*c)
                .session()
                .is_null()
        {
            let session = &*s;
            let current_winlink = &*session.current();
            let window = &mut *current_winlink.window();
            window.latest = (*c).model_key;
        }
        recalculate_sizes();
        return Ok(CmdFlow::Normal);
    }
    before = arguments.flag_count(b'b') as i32;
    if arguments.flag_count(b'a') != 0 || before != 0 {
        idx = winlink_shuffle_up(s, wl, before);
        if idx == -1 as i32 {
            idx = target.index;
        }
    }
    sc.set_session(s.as_ref());
    sc.name = window_name;
    sc.set_arguments(arguments);
    let environment = &mut sc.environment;
    for value in arguments.flag_values(b'e') {
        let variable = value
            .string()
            .expect("environment flag must be a string");
        environment.put(variable, false);
    }
    sc.index = idx;
    sc.cwd = arguments
        .get(b'c')
        .map(BString::from);
    sc.flags = 0 as i32;
    if arguments.flag_count(b'E') != 0 || count == 1 && has_empty_command {
        sc.flags |= SPAWN_EMPTY;
    }
    if arguments.flag_count(b'd') != 0 {
        sc.flags |= SPAWN_DETACHED;
    }
    if arguments.flag_count(b'k') != 0 {
        sc.flags |= SPAWN_KILL;
    }
    new_wl = spawn_window(&raw mut sc, &raw mut cause, Some(ctx.item_id()), tc);
    if new_wl.is_null() {
        ctx.error_fmt(|message| {
            message.bytes(b"create window failed: ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        return Err(CmdError);
    } else {
        let session = &*s;
        if arguments.flag_count(b'd') == 0 || new_wl == session.current() {
            cmd_find_from_winlink(&mut *current, new_wl, FindFlags::empty());
            server_redraw_session_group(s);
        } else {
            server_status_session_group(s);
        }
        if arguments.flag_count(b'P') != 0 {
            let template = arguments
                .get(b'F')
                .map_or(NEW_WINDOW_TEMPLATE.to_bytes(), AsRef::as_ref);
            let new_winlink = &*new_wl;
            let window = &*new_winlink.window();
            let expanded =
                format_single(ctx.core_handle(), ctx.item_id(), template, tc, s, new_wl, window.active());
            ctx.print_data(&expanded);
        }
        cmd_find_from_winlink(&mut new_target, new_wl, FindFlags::empty());
        ctx.insert_hook(Some(&new_target), |name| name.bytes(b"after-new-window"));
        return Ok(CmdFlow::Normal);
    };
}
