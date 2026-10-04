use crate::mux::spawn::{
    RespawnTarget, SpawnContext, SpawnFlags, commit_respawn_request_now, prepare_respawn_request,
};

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{Error, MuxError};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_RESPAWN_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"respawn-window",
    alias: Some(c"respawnw"),
    args: ArgumentParseSpec {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: u32::MAX,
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
fn cmd_respawn_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("respawn target has a window");
    let mut spawn = core.with_registry(|registry| {
        let mut spawn = SpawnContext::new(
            target
                .session_key()
                .and_then(|key| registry.session(key)),
        );
        spawn.set_winlink(
            target
                .winlink_key()
                .and_then(|key| registry.winlink(key)),
        );
        spawn
    });
    spawn.set_arguments(arguments);
    spawn.add_environment(arguments);
    spawn.set_index(None);
    spawn.set_flags(SpawnFlags::RESPAWN);
    if arguments.flag_count(b'E') != 0 {
        spawn.insert_flags(SpawnFlags::EMPTY);
    }
    if arguments.flag_count(b'k') != 0 {
        spawn.insert_flags(SpawnFlags::KILL);
    }
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(Into::into),
    );
    let request = match prepare_respawn_request(core, ctx.item_id(), spawn, RespawnTarget::Window) {
        Ok(request) => request,
        Err(cause) => {
            let error = Error::from(MuxError::WindowRespawn {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    if !core
        .windows()
        .respawn_needs_close(window_key)
    {
        return commit_respawn_request_now(core, request);
    }
    if !ctx.defer_completion() {
        let error = Error::from(MuxError::WindowRespawn {
            cause: Box::new(MuxError::SpawnCompletionUnavailable.into()),
        });
        ctx.report(&error);
        drop(request);
        return Err(error);
    }
    core.windows()
        .request_respawn(window_key, request);
    Ok(CmdFlow::Wait)
}
