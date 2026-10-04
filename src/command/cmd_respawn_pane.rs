use crate::mux::spawn::{
    RespawnTarget, SpawnContext, SpawnFlags, commit_respawn_request_now, prepare_respawn_request,
};

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{Error, MuxError};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_RESPAWN_PANE_ENTRY: CommandEntry = CommandEntry {
    name: c"respawn-pane",
    alias: Some(c"respawnp"),
    args: ArgumentParseSpec {
        template: c"c:e:Ekt:",
        lower: 0,
        upper: u32::MAX,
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
        spawn.set_pane(registry.pane(pane_key));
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
    let request = match prepare_respawn_request(core, ctx.item_id(), spawn, RespawnTarget::Pane) {
        Ok(request) => request,
        Err(cause) => {
            let error = Error::from(MuxError::PaneRespawn {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    if !core
        .panes()
        .respawn_needs_close(pane_key)
    {
        return commit_respawn_request_now(core, request);
    }
    if !ctx.defer_completion() {
        let error = Error::from(MuxError::PaneRespawn {
            cause: Box::new(MuxError::SpawnCompletionUnavailable.into()),
        });
        ctx.report(&error);
        drop(request);
        return Err(error);
    }
    let _ = core
        .panes()
        .request_respawn(pane_key, request);
    Ok(CmdFlow::Wait)
}
