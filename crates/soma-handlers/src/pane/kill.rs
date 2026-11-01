use bstr::BStr;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::{CommandError, Error, MuxError};
use soma_kernel::model_key::{PaneKey, SessionKey, WinLinkKey};
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;
use soma_server::{layout_fix, pane_selection};
pub(crate) const CMD_KILL_PANE_EXEC: CmdExec = cmd_kill_pane_exec;
/// Executes `kill-pane`, port of `cmd_kill_pane_exec()` in `cmd-kill-pane.c`.
/// Kills `-t` or, with `-a`, its window's other panes matching `-f`; reports `-f` without `-a` and no active pane.
fn cmd_kill_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let command_pack = ctx.command_borrow();
    let filter = arguments.get(b'f');
    if filter.is_some() && arguments.flag_count(b'a') == 0 {
        let error = Error::from(CommandError::ArgumentsFlagRequires {
            flag: b'f',
            required: b'a',
        });
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'a') != 0 {
        return cmd_kill_pane_all(ctx, filter);
    }
    let (missing_pane, pane) = command_pack
        .mux()
        .with_registry(|registry| {
            let pane = target.pane_in(registry);
            (pane.is_none(), target.pane_key())
        });
    if missing_pane {
        let error = Error::from(MuxError::PaneNoActive);
        ctx.report(&error);
        return Err(error);
    }
    ServerActions::new(command_pack.server()).kill_pane(pane.expect("kill-pane target has no key"));
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_kill_pane_all()` from `cmd-kill-pane.c`.
/// Unzooms the target window, removes matching non-target panes from server/layout/window state,
/// then redraws once; panes removed while expanding a filter are skipped.
fn cmd_kill_pane_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx.target();
    let session = target
        .session_key()
        .expect("kill-pane target has no session key");
    let link = target
        .winlink_key()
        .expect("kill-pane target has no link key");
    let window_key = target
        .window_key()
        .expect("kill-pane target has no window key");
    let command = ctx.command_borrow();
    let mux = command.mux();
    ServerActions::new(command.server()).unzoom_window(window_key);
    let panes = mux.with_registry(|registry| {
        registry
            .window_pane_keys(window_key)
            .expect("target window disappeared")
    });
    for pane in panes {
        if Some(pane) == target.pane_key() || !cmd_kill_pane_filter(ctx, session, link, pane, filter) {
            continue;
        }
        let Some(id) = mux.with_registry(|registry| {
            registry
                .pane(pane)
                .map(|pane| pane.id())
        }) else {
            continue;
        };
        ServerActions::new(command.server()).remove_pane(id);
        layout_fix::close_pane(command.server(), pane);
        pane_selection::remove_pane(command.server(), window_key, pane);
    }
    ServerActions::new(command.server()).redraw_window(window_key);
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_kill_pane_filter()` from `cmd-kill-pane.c`.
/// Expands an optional filter in the candidate session/link/pane context; absent filters accept all panes.
fn cmd_kill_pane_filter(
    ctx: &CmdCtx<'_, '_>,
    session: SessionKey,
    winlink: WinLinkKey,
    pane: PaneKey,
    filter: Option<&BStr>,
) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    let command = ctx.command_borrow();
    let mut tree = FormatTree::new_for_keys(
        command.formats(),
        FormatContext::Jobs,
        ctx.client_key(),
        ctx.item_id(),
        FormatTag::None,
        FormatFlags::empty(),
    );
    tree.defaults_by_key(None, Some(session), Some(winlink), Some(pane));
    let expanded = tree.expand(filter);
    format_true(&expanded)
}
