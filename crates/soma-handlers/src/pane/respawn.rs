use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_interaction::spawn::respawn_request::{
    commit_respawn_request_now, prepare_respawn_request, release_respawn_pins,
};
use soma_interaction::spawn::spawn_context::SpawnContext;
use soma_kernel::error::{Error, MuxError};
use soma_kernel::queue_item::QueueFlow;
use soma_language::arg_value::ArgValue;
use soma_language::command::Command;
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::spawn::owned_respawn_request::RespawnTarget;
use soma_mux::window::panes::Panes;

pub(crate) const CMD_RESPAWN_PANE_EXEC: CmdExec = cmd_respawn_pane_exec;
/// Executes `respawn-pane`, port of `cmd_respawn_pane_exec()` in `cmd-respawn-pane.c`.
/// Prepares `-t` with argv, `-c` cwd, `-e` environment, `-E` empty, and `-k` kill flags. Commits now
/// or returns `Wait` for prior endpoint closure; preparation/completion failures are reported.
/// Unlike C's synchronous close, native endpoints may require deferred queue completion.
/// # Panics
/// Panics if the resolved pane or parsed environment values are absent.
/// # Errors
/// Reports preparation/unavailable-completion failures and propagates immediate commit failures.
fn cmd_respawn_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("respawn target has a pane");
    // Step 1: own spawn inputs before preparation can retire the old process.
    let spawn = pane_respawn_context(command, ctx);
    let request = match prepare_respawn_request(command_pack, ctx.item_id(), spawn, RespawnTarget::Pane) {
        Ok(request) => request,
        Err(cause) => {
            let error = Error::from(MuxError::PaneRespawn {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 2: commit only after endpoint closure, deferring queue completion when necessary.
    if !Panes::new(command_pack.mux()).respawn_needs_close(pane_key) {
        return commit_respawn_request_now(command_pack, request);
    }
    if !ctx.defer_completion() {
        let error = Error::from(MuxError::PaneRespawn {
            cause: Box::new(MuxError::SpawnCompletionUnavailable.into()),
        });
        ctx.report(&error);
        release_respawn_pins(command_pack, request);
        return Err(error);
    }
    let _ = Panes::new(command_pack.mux()).request_respawn(pane_key, request);
    Ok(QueueFlow::Wait)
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
