use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::FindState;
use soma_kernel::error::{Error, MuxError};
use soma_kernel::model_key;
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_mux::marked_target::MarkedTarget;
use soma_server::server_actions::ServerActions;
use soma_server::window_resizes::WindowResizes;
use soma_server::{session_groups, session_links};

pub(crate) const CMD_SWAP_WINDOW_EXEC: CmdExec = cmd_swap_window_exec;
/// Executes `swap-window`, port of `cmd_swap_window_exec()` in `cmd-swap-window.c`.
/// Exchanges the windows held by `-s`/`-t` links and updates a source-linked mark; `-d` applies index
/// selection before group synchronization, redraw, and size recalculation. Same-window targets do
/// nothing; different sessions in the same group are rejected.
/// # Panics
/// Panics if the queue did not resolve both source and destination sessions/links.
/// # Errors
/// Reports grouped-session refusal before swapping either link.
fn cmd_swap_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let source = ctx.source();
    let target = ctx.target();
    let source_key = source
        .session_key()
        .expect("resolved source has a session");
    let target_key = target
        .session_key()
        .expect("resolved target has a session");
    let source_link = source
        .winlink_key()
        .expect("source link key");
    let target_link = target
        .winlink_key()
        .expect("destination link key");
    // Step 1: reject grouped sessions before the same-window no-op or any link mutation.
    let (source_group, target_group) = command_pack
        .mux()
        .with_registry(|registry| {
            let records = registry.session_records();
            (records.group_for(source_key), records.group_for(target_key))
        });
    if source_key != target_key && source_group.is_some() && source_group == target_group {
        let error = Error::from(MuxError::SessionGroupedWindowMove);
        ctx.report(&error);
        return Err(error);
    }
    if target.window_key() == source.window_key() {
        return Ok(QueueFlow::Normal);
    }
    // Step 2: exchange links and repair the mark before any selection or group synchronization.
    command_pack
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .swap_link_windows(target_link, source_link);
        });
    retarget_swapped_mark(ctx, source_link, target_link);
    // Step 3: preserve destination/source selection and group redraw order before resizing.
    if arguments.flag_count(b'd') != 0 {
        if let Some(index) = target.index() {
            session_links::select(command_pack.server(), target_key, index);
        }
        if source_key != target_key
            && let Some(index) = source.index()
        {
            session_links::select(command_pack.server(), source_key, index);
        }
    }
    session_groups::synchronize_from(command_pack.server(), source_key);
    ServerActions::new(command_pack.server()).redraw_session_group(source_key);
    if source_key != target_key {
        session_groups::synchronize_from(command_pack.server(), target_key);
        ServerActions::new(command_pack.server()).redraw_session_group(target_key);
    }
    WindowResizes::new(command_pack.server()).recalculate_all(false);
    Ok(QueueFlow::Normal)
}

/// Repairs the source-linked mark after the exchange in `cmd_swap_window_exec()`.
/// Must run after both winlinks have their new windows and before group synchronization.
fn retarget_swapped_mark(
    ctx: &CmdCtx<'_, '_>,
    source_link: model_key::WinLinkKey,
    target_link: model_key::WinLinkKey,
) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let models = mux.mux();
    let marked = models.marked();
    if marked.winlink_key() == Some(source_link) {
        mux.with_registry(|registry| {
            models.update_marked(|marked| {
                let mut target = FindState::default();
                target.import_target(marked.snapshot());
                target.set_winlink(registry.winlink(target_link));
                *marked = MarkedTarget::new(target.snapshot());
            });
        });
    }
}
