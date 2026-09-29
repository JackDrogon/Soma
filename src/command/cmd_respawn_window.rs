use crate::mux::spawn::{RespawnTarget, SpawnContext, commit_respawn_request_now, prepare_respawn_request};
use crate::mux::window::{window_request_respawn, window_respawn_needs_close};
use crate::platform::libc_bindings::free;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::mux::session::Session;
pub use crate::mux::window::WinLink;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const SPAWN_KILL: i32 = 0x1 as i32;
pub const SPAWN_RESPAWN: i32 = 0x4 as i32;
pub const SPAWN_EMPTY: i32 = 0x40 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_respawn_window_entry: CommandEntry = CommandEntry {
    name: c"respawn-window",
    alias: Some(c"respawnw"),
    args: ArgumentParseSpec {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-Ek] [-c start-directory] [-e environment] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_respawn_window_exec,
};
unsafe fn cmd_respawn_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments_pointer = crate::command::cmd::cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut sc = SpawnContext::default();
    let mut s: *mut Session = target.session();
    let mut wl: *mut WinLink = target.winlink();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    sc.set_session(s.as_ref());
    sc.set_winlink(wl.as_ref());
    let arguments = &*arguments_pointer;
    sc.set_arguments(arguments);
    let environment = &mut sc.environment;
    for value in arguments.flag_values(b'e') {
        environment.put(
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
    sc.cwd = arguments
        .get(b'c')
        .map(Into::into);
    let request = match prepare_respawn_request(ctx.item_id(), sc, RespawnTarget::Window) {
        Ok(request) => request,
        Err(error) => {
            cause = error;
            ctx.error_fmt(|message| {
                message.bytes(b"respawn window failed: ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
    };
    let winlink = &*wl;
    let window = winlink.window();
    if !window_respawn_needs_close(window) {
        return commit_respawn_request_now(request);
    }
    if !ctx.defer_completion() {
        ctx.error_fmt(|message| message.bytes(b"respawn window failed: command completion unavailable"));
        drop(request);
        return Err(CmdError);
    }
    window_request_respawn(window, request);
    Ok(CmdFlow::Wait)
}
