use crate::mux::spawn::{RespawnTarget, SpawnContext, commit_respawn_request_now, prepare_respawn_request};
use crate::mux::window::{window_pane_request_respawn, window_pane_respawn_needs_close};

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const SPAWN_KILL: i32 = 0x1;
pub const SPAWN_RESPAWN: i32 = 0x4;
pub const SPAWN_EMPTY: i32 = 0x40;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_respawn_pane_entry: CommandEntry = CommandEntry {
    name: c"respawn-pane",
    alias: Some(c"respawnp"),
    args: ArgumentParseSpec {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-Ek] [-c start-directory] [-e environment] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_respawn_pane_exec,
};
fn cmd_respawn_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("respawn target has a pane");
    let mut spawn = SpawnContext::default();
    core.with_registry(|registry| {
        spawn.set_session(
            target
                .session_key()
                .and_then(|key| registry.session(key)),
        );
        spawn.set_winlink(
            target
                .winlink_key()
                .and_then(|key| registry.winlink(key)),
        );
        spawn.set_pane(registry.pane(pane_key));
    });
    spawn.set_arguments(arguments);
    let environment = &mut spawn.environment;
    for value in arguments.flag_values(b'e') {
        environment.put(
            value
                .string()
                .expect("environment flag values are strings"),
            false,
        );
    }
    spawn.index = -1;
    spawn.flags = SPAWN_RESPAWN;
    if arguments.flag_count(b'E') != 0 {
        spawn.flags |= SPAWN_EMPTY;
    }
    if arguments.flag_count(b'k') != 0 {
        spawn.flags |= SPAWN_KILL;
    }
    spawn.cwd = arguments
        .get(b'c')
        .map(Into::into);
    let request = match prepare_respawn_request(core, ctx.item_id(), spawn, RespawnTarget::Pane) {
        Ok(request) => request,
        Err(error) => {
            ctx.error_fmt(|message| {
                message.bytes(b"respawn pane failed: ");
                message.bytes(&error);
            });
            return Err(CmdError);
        }
    };
    if !window_pane_respawn_needs_close(core, pane_key) {
        return commit_respawn_request_now(core, request);
    }
    if !ctx.defer_completion() {
        ctx.error_fmt(|message| message.bytes(b"respawn pane failed: command completion unavailable"));
        drop(request);
        return Err(CmdError);
    }
    let _ = window_pane_request_respawn(core, pane_key, request);
    Ok(CmdFlow::Wait)
}
