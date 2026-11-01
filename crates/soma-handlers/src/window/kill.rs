use std::ptr;

use bstr::BStr;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::FindState;
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::{CommandError, Error, MuxError};
use soma_kernel::model_key::{SessionKey, WinLinkKey};
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::window::CMD_UNLINK_WINDOW_ENTRY;
use soma_language::command::Command;
use soma_mux::window::win_link::WinLink;
use soma_server::server_actions::ServerActions;
use soma_server::server_sessions::ServerSessions;
use soma_server::window_resizes::WindowResizes;
pub(crate) const CMD_KILL_WINDOW_EXEC: CmdExec = cmd_kill_window_exec;
/// Executes `kill-window` and `unlink-window`, port of `cmd_kill_window_exec()` in `cmd-kill-window.c`.
/// Kills `-t` or filtered others (`-a`/`-f`), or unlinks it and recalculates sizes (`-k` permits a last
/// session link). Reports `-f` without `-a` and unforced unlinking of a singly linked window.
fn cmd_kill_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("kill-window target has no window key");
    let session = target
        .session_key()
        .expect("kill-window target has no session key");
    let filter = arguments.get(b'f');
    if filter.is_some() && arguments.flag_count(b'a') == 0 {
        let error = Error::from(CommandError::ArgumentsFlagRequires {
            flag: b'f',
            required: b'a',
        });
        ctx.report(&error);
        return Err(error);
    }
    if ptr::eq(command.entry(), &CMD_UNLINK_WINDOW_ENTRY) {
        let linked = command_pack
            .mux()
            .with_registry(|registry| {
                registry
                    .session_records()
                    .window_is_linked(session, window)
            });
        if arguments.flag_count(b'k') == 0 && !linked {
            let error = Error::from(MuxError::WinLinkSingleSession);
            ctx.report(&error);
            return Err(error);
        }
        ServerActions::new(command_pack.server()).unlink_window(
            target
                .session_key()
                .expect("unlink session key"),
            target
                .winlink_key()
                .expect("unlink link key"),
        );
        WindowResizes::new(command_pack.server()).recalculate_all(false);
        return Ok(QueueFlow::Normal);
    }
    if arguments.flag_count(b'a') != 0 {
        return cmd_kill_window_all(ctx, filter);
    }
    cmd_kill_window_link(
        ctx,
        target
            .winlink_key()
            .expect("target link has no key"),
        true,
    );
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_kill_window_all()` from `cmd-kill-window.c`.
/// Kills matching non-target windows in index order, restarting after each kill because links change.
/// May kill the target when multiple links to it remain and its filter matches; renumbers sessions last.
fn cmd_kill_window_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx.target();
    let command = ctx.command_borrow();
    let mux = command.mux();
    let session = target
        .session_key()
        .expect("kill-window target has no session key");
    let target_window = target
        .window_key()
        .expect("kill-window target has no window key");
    let links = mux.with_registry(|registry| {
        registry
            .session_winlink_keys(session)
            .expect("target session disappeared")
    });
    if links.len() == 1 {
        return Ok(QueueFlow::Normal);
    }
    // Step 1: each kill may remove several links, so restart in index order as the C loop does.
    loop {
        let links = mux.with_registry(|registry| {
            registry
                .session_winlink_keys(session)
                .expect("target session disappeared")
        });
        let mut killed = false;
        for link in links {
            let window = mux.with_registry(|registry| {
                registry
                    .winlink(link)
                    .and_then(WinLink::window_key)
            });
            if window.is_none()
                || window == Some(target_window)
                || !cmd_kill_window_filter(ctx, session, link, filter)
            {
                continue;
            }
            cmd_kill_window_link(ctx, link, false);
            killed = true;
            break;
        }
        if !killed {
            break;
        }
    }
    // Step 2: the target may be killed only when multiple links to it survived.
    kill_multiply_linked_target(ctx, target, filter);
    // Step 3: renumber every session after all window kills have completed.
    let sessions = mux.with_registry(|registry| ServerSessions::new(registry).keys());
    for session in sessions {
        ServerActions::new(command.server()).renumber_session(session);
    }
    Ok(QueueFlow::Normal)
}
/// Applies the target-window phase after other windows have been removed, retaining the original target snapshot.
/// A matching filter permits a kill only when more than one link to that window remains in the session.
fn kill_multiply_linked_target(ctx: &CmdCtx<'_, '_>, target: &FindState, filter: Option<&BStr>) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let session = target
        .session_key()
        .expect("kill-window target has no session key");
    let target_window = target
        .window_key()
        .expect("kill-window target has no window key");
    let mut found = 0;
    let mut kill_current = false;
    let links = mux.with_registry(|registry| {
        registry
            .session_winlink_keys(session)
            .expect("target session disappeared")
    });
    for link in links {
        let window = mux.with_registry(|registry| {
            registry
                .winlink(link)
                .and_then(WinLink::window_key)
        });
        if window == Some(target_window) {
            found += 1;
            if cmd_kill_window_filter(ctx, session, link, filter) {
                kill_current = true;
            }
        }
    }
    if kill_current && found > 1 {
        cmd_kill_window_link(
            ctx,
            target
                .winlink_key()
                .expect("target link has no key"),
            false,
        );
    }
}
/// Kills the window referenced by a still-live link, optionally renumbering affected sessions.
/// A link already removed by earlier teardown is ignored.
fn cmd_kill_window_link(ctx: &CmdCtx<'_, '_>, link: WinLinkKey, renumber: bool) {
    let command = ctx.command_borrow();
    let window = command
        .mux()
        .with_registry(|registry| {
            let link = registry.winlink(link)?;
            Some(
                link.window_key()
                    .expect("killed window key"),
            )
        });
    if let Some(window) = window {
        ServerActions::new(command.server()).kill_window(window, renumber);
    }
}
/// Ports `cmd_kill_window_filter()` from `cmd-kill-window.c`.
/// Evaluates an optional filter in the candidate session/link context; absent filters accept all windows.
fn cmd_kill_window_filter(
    ctx: &CmdCtx<'_, '_>,
    session: SessionKey,
    winlink: WinLinkKey,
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
    tree.defaults_by_key(None, Some(session), Some(winlink), None);
    let expanded = tree.expand(filter);
    format_true(&expanded)
}
