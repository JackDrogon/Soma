use std::ptr;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::{FindState, find_target_bytes};
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::error::{Error, MuxError, Result};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::{FindFlags, TargetKind};
use soma_language::catalogue::window::CMD_MOVE_WINDOW_ENTRY;
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;
use soma_server::session_links;
use soma_server::window_resizes::WindowResizes;

pub(crate) const CMD_MOVE_WINDOW_EXEC: CmdExec = cmd_move_window_exec;
/// Executes `move-window` and `link-window`, port of `cmd_move_window_exec()` in `cmd-move-window.c`.
/// `-r` renumbers the `-t` session; otherwise links `-s` at `-t` with `-a`/`-b` placement, `-k`
/// replacement, and `-d` detached selection, then unlinks the source for move-window and recalculates
/// sizes. Target/link errors propagate; missing/full shuffle destinations fail without an extra report.
/// # Panics
/// Panics if queue-resolved source/destination identities or their sessions are absent.
/// # Errors
/// Propagates target/shuffle failures; reports link failures before any source unlink.
fn cmd_move_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let source = ctx.source();
    let current = ctx.current_target();
    let target_flag = arguments.get(b't');
    let find_target = |kind, flags| {
        find_target_bytes(
            ctx.command_borrow(),
            ctx.item_id(),
            current,
            target_flag.map(AsRef::as_ref),
            kind,
            flags,
        )
    };
    let command_pack = ctx.command_borrow();
    // Step 1: resolve renumber-only separately; it must not link or unlink any window.
    if arguments.flag_count(b'r') != 0 {
        let target = find_target(TargetKind::Session, FindFlags::QUIET)?;
        session_links::renumber_windows(
            command_pack.server(),
            target
                .session_key()
                .expect("resolved target has a session"),
        );
        WindowResizes::new(command_pack.server()).recalculate_all(false);
        ServerActions::new(command_pack.server()).status_session(
            target
                .session_key()
                .expect("target session key"),
        );
        return Ok(QueueFlow::Normal);
    }
    let target = find_target(TargetKind::Window, FindFlags::WINDOW_INDEX)?;
    let source_session = source
        .session_key()
        .expect("source session key");
    // Step 2: make room in the destination before linking; a failed shuffle stays silent.
    let index = destination_index(command, ctx, &target)?;
    if let Err(cause) = ServerActions::new(command_pack.server()).link_window(
        source_session,
        source
            .winlink_key()
            .expect("source link key"),
        target
            .session_key()
            .expect("destination session key"),
        index,
        arguments.flag_count(b'k') != 0,
        arguments.flag_count(b'd') == 0,
    ) {
        ctx.report(&cause);
        return Err(cause);
    }
    if ptr::eq(command.entry(), &CMD_MOVE_WINDOW_ENTRY) {
        ServerActions::new(command_pack.server()).unlink_window(
            source_session,
            source
                .winlink_key()
                .expect("source link key"),
        );
    }
    // Step 3: renumber only the source, after move-window has unlinked its old link.
    if arguments.flag_count(b's') == 0
        && command_pack
            .formats()
            .options(OptionOwner::Session(source_session))
            .number(b"renumber-windows")
            != 0
    {
        session_links::renumber_windows(command_pack.server(), source_session);
    }
    WindowResizes::new(command_pack.server()).recalculate_all(false);
    Ok(QueueFlow::Normal)
}

/// Resolves insertion placement from `cmd_move_window_exec()`, shuffling only for `-a`/`-b`.
/// # Panics
/// Panics if the resolved destination session is absent.
/// # Errors
/// Returns missing-link or full-shuffle failures without a command report, matching C.
fn destination_index(command: &Command, ctx: &CmdCtx<'_, '_>, target: &FindState) -> Result<Option<i32>> {
    let arguments = command.args();
    let before = arguments.flag_count(b'b') != 0;
    if arguments.flag_count(b'a') == 0 && !before {
        return Ok(target.index());
    }
    let command_pack = ctx.command_borrow();
    let session = target
        .session_key()
        .expect("destination session key");
    let link = match target.winlink_key() {
        Some(key) => Some(key),
        None => command_pack
            .mux()
            .with_registry(|registry| {
                registry
                    .session(session)
                    .expect("destination session is live")
                    .current_key()
            }),
    };
    let link = link.ok_or_else(|| Error::from(MuxError::WinLinkMissing))?;
    let index = command_pack
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .shuffle_winlinks_up(session, link, before)
        })
        .ok_or_else(|| Error::from(MuxError::WinLinkShuffleFull))?;
    Ok(Some(index))
}
