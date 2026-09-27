pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::environment::{environ_create, environ_free};
use crate::platform::libc_bindings::free;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_get_client, cmdq_get_target_client};
use crate::format::format_single_bytes;
pub use crate::mux::session::session;

pub use crate::mux::window::winlink;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::app::server_fn::{server_redraw_session, server_redraw_session_group, server_status_session_group};
use crate::app::tmux::{check_name_bytes, clean_name, clean_name_bytes};
use crate::command::arguments::{args_get, args_to_vector};
use crate::command::cmd::cmd_free_argv;
use crate::command::cmd_find::cmd_find_from_winlink;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_current, cmdq_get_target, cmdq_insert_hook, cmdq_print_data,
};
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::session_set_current;
use crate::mux::spawn::spawn_context;
use crate::mux::spawn::spawn_window;
use crate::mux::window::{winlink_find_by_index, winlink_shuffle_up, winlinks_first, winlinks_next};
use crate::platform::bytes::build_c_string_or_fatal;
use bstr::BString;
pub const SPAWN_KILL: i32 = 0x1 as i32;
pub const SPAWN_DETACHED: i32 = 0x2 as i32;
pub const SPAWN_EMPTY: i32 = 0x40 as i32;
pub const NEW_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static cmd_new_window_entry: cmd_entry = cmd_entry {
    name: c"new-window",
    alias: Some(c"neww"),
    args: args_parse {
        template: c"abc:de:EF:kn:PSt:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_window_exec,
};
unsafe fn cmd_new_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments outlive this handler and are only read here.
    let arguments = &*args;
    let mut c: *mut client = cmdq_get_client(item);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut sc = spawn_context::default();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut new_wl: *mut winlink = ptr::null_mut();
    let mut idx: i32 = target.index;
    let mut before: i32 = 0;
    let count = arguments.count();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut wname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut window_name: Option<BString> = None;
    let mut new_target = cmd_find_state::default();
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    if arguments.flag_count(b'E') != 0 && count != 0 && (count != 1 || !has_empty_command) {
        cmdq_error_fmt(item, |message| message.bytes(b"command cannot be given for empty pane"));
        return Err(CmdError);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded =
            format_single_bytes(io.core_handle(), item, name_format, c, s, ptr::null_mut(), ptr::null_mut());
        if !check_name_bytes(&expanded) {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid window name: ");
                message.bytes(&expanded);
            });
            return Err(CmdError);
        }
        window_name = clean_name_bytes(&expanded, false);
        wname = clean_name(build_c_string_or_fatal(|value| value.bytes(&expanded)).as_ptr(), 0 as i32);
    }
    if arguments.flag_count(b'S') != 0 {
        if idx != -1 as i32 {
            new_wl = winlink_find_by_index(&raw mut (*s).windows, idx);
        } else if let Some(window_name) = &window_name {
            let expanded =
                format_single_bytes(io.core_handle(), item, window_name, c, s, ptr::null_mut(), ptr::null_mut());
            wl = winlinks_first(&raw mut (*s).windows);
            while !wl.is_null() {
                let winlink = &*wl;
                let window = &*winlink.window();
                if CStr::from_ptr(window.name).to_bytes() == expanded {
                    if new_wl.is_null() {
                        new_wl = wl;
                    } else {
                        cmdq_error_fmt(item, |message| {
                            message.bytes(b"multiple windows named ");
                            message.bytes(window_name);
                        });
                        free(wname as *mut ::core::ffi::c_void);
                        return Err(CmdError);
                    }
                }
                wl = winlinks_next(wl);
            }
        }
    }
    if !new_wl.is_null() {
        free(wname as *mut ::core::ffi::c_void);
        if arguments.flag_count(b'd') != 0 {
            return Ok(CmdFlow::Normal);
        }
        if session_set_current(s, new_wl) == 0 as i32 {
            server_redraw_session(s);
        }
        if !c.is_null()
            && !(*c)
                .session
                .is_null()
        {
            let session = &*s;
            let current_winlink = &*session.current();
            let window = &mut *current_winlink.window();
            window.latest = c.cast();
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
    sc.item = item;
    sc.set_session(s.as_ref());
    sc.client = tc;
    sc.name = wname;
    args_to_vector(args, &raw mut sc.argc, &raw mut sc.argv);
    sc.environ = environ_create();
    // SAFETY: this newly created environment is uniquely owned by the spawn context.
    let environment = &mut *sc.environ;
    for value in arguments.flag_values(b'e') {
        let variable = value
            .string()
            .expect("environment flag must be a string");
        environment.put_bytes(variable, false);
    }
    sc.index = idx;
    sc.cwd = args_get(args, 'c' as u8);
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
    new_wl = spawn_window(&raw mut sc, &raw mut cause);
    if new_wl.is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"create window failed: ");
            message.c_str(cause);
        });
        free(cause as *mut ::core::ffi::c_void);
        if !sc
            .argv
            .is_null()
        {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        free(wname as *mut ::core::ffi::c_void);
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
            let expanded = format_single_bytes(io.core_handle(), item, template, tc, s, new_wl, window.active());
            cmdq_print_data(item, &expanded);
        }
        cmd_find_from_winlink(&mut new_target, new_wl, FindFlags::empty());
        cmdq_insert_hook(s, item, Some(&new_target), |name| name.bytes(b"after-new-window"));
        if !sc
            .argv
            .is_null()
        {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        free(wname as *mut ::core::ffi::c_void);
        return Ok(CmdFlow::Normal);
    };
}
