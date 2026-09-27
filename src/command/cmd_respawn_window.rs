pub use crate::app::server_client::client;
use crate::command::cmd_queue::cmdq_defer_completion;
use crate::environment::{environ_create, environ_free};
use crate::mux::spawn::{RespawnTarget, commit_respawn_request_now, prepare_respawn_request, spawn_context};
use crate::mux::window::{window_request_respawn, window_respawn_needs_close};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
use std::ptr;

use crate::command::arguments::args_to_vector;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_free_argv};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_get_target_client};
pub use crate::mux::session::session;
pub use crate::mux::window::winlink;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub const SPAWN_KILL: i32 = 0x1 as i32;
pub const SPAWN_RESPAWN: i32 = 0x4 as i32;
pub const SPAWN_EMPTY: i32 = 0x40 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_respawn_window_entry: cmd_entry = cmd_entry {
    name: c"respawn-window",
    alias: Some(c"respawnw"),
    args: args_parse {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-Ek] [-c start-directory] [-e environment] [-t target-window] [shell-command [argument ...]]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_respawn_window_exec,
};
unsafe fn cmd_respawn_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let arguments_pointer = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut sc = spawn_context::default();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut wl: *mut winlink = target.winlink();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    sc.item = item;
    sc.set_session(s.as_ref());
    sc.set_winlink(wl.as_ref());
    sc.client = tc;
    args_to_vector(arguments_pointer, &raw mut sc.argc, &raw mut sc.argv);
    // SAFETY: command arguments remain live for the command execution, and the raw borrow above has ended.
    let arguments = &*arguments_pointer;
    sc.environ = environ_create();
    // SAFETY: the newly created environment is uniquely owned by this request.
    let environment = &mut *sc.environ;
    for value in arguments.flag_values(b'e') {
        environment.put_bytes(
            value
                .string()
                .expect("environment flag values are strings"),
            false,
        );
    }
    sc.index = -1 as i32;
    sc.flags = SPAWN_RESPAWN;
    if arguments.flag_count(b'E') != 0 {
        sc.flags |= SPAWN_EMPTY;
    }
    if arguments.flag_count(b'k') != 0 {
        sc.flags |= SPAWN_KILL;
    }
    let request = match prepare_respawn_request(
        item,
        sc.session(),
        sc.winlink(),
        sc.pane(),
        sc.argc,
        sc.argv,
        sc.environ,
        match arguments.get(b'c') {
            Some(cwd) => build_c_string_or_fatal(|output| output.bytes(cwd)).as_ptr(),
            None => ptr::null(),
        },
        sc.flags,
        RespawnTarget::Window,
    ) {
        Ok(request) => request,
        Err(error) => {
            cause = error;
            cmdq_error_fmt(item, |message| {
                message.bytes(b"respawn window failed: ");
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
            return Err(CmdError);
        }
    };
    sc.argc = 0;
    sc.argv = ptr::null_mut();
    sc.environ = ptr::null_mut();
    let winlink = &*wl;
    let window = winlink.window();
    if !window_respawn_needs_close(window) {
        return commit_respawn_request_now(request);
    }
    if !cmdq_defer_completion(item) {
        cmdq_error_fmt(item, |message| message.bytes(b"respawn window failed: command completion unavailable"));
        drop(request);
        if !sc
            .argv
            .is_null()
        {
            cmd_free_argv(sc.argc, sc.argv);
        }
        environ_free(sc.environ);
        return Err(CmdError);
    }
    window_request_respawn(window, request);
    Ok(CmdFlow::Wait)
}
