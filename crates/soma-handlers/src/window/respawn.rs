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
use soma_mux::window::windows::Windows;

pub(crate) const CMD_RESPAWN_WINDOW_EXEC: CmdExec = cmd_respawn_window_exec;
/// Executes `respawn-window`, port of `cmd_respawn_window_exec()` in `cmd-respawn-window.c`.
/// Prepares the `-t` window with argv, `-c` cwd, `-e` environment, `-E` empty, and `-k` kill flags.
/// Commits immediately or waits for old endpoints to close; preparation/completion failures are reported.
/// Unlike C's synchronous close, native endpoints may require deferred queue completion.
/// # Panics
/// Panics if the resolved window or parsed environment values are absent.
/// # Errors
/// Reports preparation or unavailable-completion failures; propagates immediate commit failures.
fn cmd_respawn_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("respawn target has a window");
    // Step 1: own spawn inputs before preparation can retire the old process.
    let spawn = window_respawn_context(command, ctx);
    let request = match prepare_respawn_request(command_pack, ctx.item_id(), spawn, RespawnTarget::Window) {
        Ok(request) => request,
        Err(cause) => {
            let error = Error::from(MuxError::WindowRespawn {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    // Step 2: commit only after endpoint closure, deferring queue completion when necessary.
    if !Windows::new(command_pack.mux()).respawn_needs_close(window_key) {
        return commit_respawn_request_now(command_pack, request);
    }
    if !ctx.defer_completion() {
        let error = Error::from(MuxError::WindowRespawn {
            cause: Box::new(MuxError::SpawnCompletionUnavailable.into()),
        });
        ctx.report(&error);
        release_respawn_pins(command_pack, request);
        return Err(error);
    }
    Windows::new(command_pack.mux()).request_respawn(window_key, request);
    Ok(QueueFlow::Wait)
}

/// Owns the argv, environment and target inputs from `cmd_respawn_window_exec()`.
/// Does not close endpoints or start a process; the request preparation consumes this context.
/// # Panics
/// Panics if a parsed environment flag is not a string.
fn window_respawn_context(command: &Command, ctx: &CmdCtx<'_, '_>) -> SpawnContext {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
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
