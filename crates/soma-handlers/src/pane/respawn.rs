use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CmdResult, CommandFailure, CommandResult};
use soma_error::error::{Error, MuxError, Result};
use soma_interaction::spawn::respawn_request;
use soma_interaction::spawn::spawn_context::SpawnContext;
use soma_language::arg_value::ArgValue;
use soma_language::command::Command;
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::spawn::owned_respawn_request::RespawnTarget;
use soma_mux::window::panes::Panes;
use soma_turn::completion::Completion;

/// Builds respawn-pane's in-block lifecycle wait.
pub(crate) const RESPAWN_PANE: CmdAsync = |cx| Box::pin(respawn_pane(cx));

/// Upstream finishes inside exec, so awaiting lifecycle commit must not release the control block.
async fn respawn_pane(cx: CmdCx) -> CommandResult {
    let committed = cx
        .step(start_respawn_pane)
        .await
        .map_err(CommandFailure::Reported)?;
    let Some(committed) = committed else {
        return Ok(());
    };

    match committed.await {
        Some(result) => result
            .map(|_| ())
            .map_err(CommandFailure::Reported),
        None => Err(Error::from(MuxError::PaneRespawn {
            cause: Box::new(MuxError::SpawnTargetGone.into()),
        })
        .into()),
    }
}

/// Owns inputs and either commits immediately or hands the result source to the command.
fn start_respawn_pane(ctx: &mut CmdCtx<'_, '_>) -> Result<Option<Completion<CmdResult>>> {
    let command = ctx.command();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("respawn target has a pane");
    // Step 1: own spawn inputs before preparation can retire the old process.
    let spawn = pane_respawn_context(command, ctx);
    let mut request = match respawn_request::prepare_respawn_request(
        command_pack,
        ctx.item_id(),
        spawn,
        RespawnTarget::Pane,
    ) {
        Ok(request) => request,
        Err(cause) => {
            let error = Error::from(MuxError::PaneRespawn {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 2: only lifecycle closure suspends this otherwise synchronous command.
    if !Panes::new(command_pack.mux()).respawn_needs_close(pane_key) {
        return respawn_request::commit_respawn_request_now(command_pack, request).map(|_| None);
    }

    let committed = request.wait_for_commit();
    let _ = Panes::new(command_pack.mux()).request_respawn(pane_key, request);
    Ok(Some(committed))
}

/// Owns the pane-specific spawn inputs from `cmd_respawn_pane_exec()` without starting a process.
/// The later preparation phase consumes this context and coordinates endpoint closure.
/// # Panics
/// Panics if the resolved target pane or parsed environment flag values are absent.
fn pane_respawn_context(command: &Command, ctx: &CmdCtx<'_, '_>) -> SpawnContext {
    let command_pack = ctx.command_borrow();
    let arguments = command.args();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("respawn target has a pane");
    let mut spawn = command_pack
        .mux()
        .with_registry(|registry| {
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
    spawn.set_arguments(
        arguments.count(),
        arguments
            .values()
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                if matches!(value, ArgValue::None) {
                    return None;
                }
                arguments
                    .string(index)
                    .map(AsRef::as_ref)
            }),
    );
    spawn.add_environment(
        arguments
            .flag_values(b'e')
            .iter()
            .map(|value| {
                value
                    .string()
                    .expect("environment flag values are strings")
                    .as_ref()
            }),
    );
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
    spawn
}
