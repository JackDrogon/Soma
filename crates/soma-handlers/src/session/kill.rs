use bstr::BStr;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{CommandError, Error};
use soma_kernel::model_key::SessionKey;
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;
use soma_server::server_sessions::ServerSessions;
use soma_server::session_links;
pub(crate) const CMD_KILL_SESSION_EXEC: CmdExec = cmd_kill_session_exec;
/// Executes `kill-session`, port of `cmd_kill_session_exec()` in `cmd-kill-session.c`.
/// Clears `-t` alerts (`-C`), kills its group (`-g`), or kills the target/other sessions (`-a`, optional
/// `-f` filter). Invalid filter combinations fail; clients move before each session is destroyed.
fn cmd_kill_session_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let session = ctx
        .target()
        .session_key()
        .expect("kill-session target has no key");
    let command_pack = ctx.command_borrow();
    let filter = arguments.get(b'f');
    if filter.is_some() && (arguments.flag_count(b'a') == 0 || arguments.flag_count(b'C') != 0) {
        let error = Error::from(CommandError::ArgumentsFlagRequires {
            flag: b'f',
            required: b'a',
        });
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'C') != 0 {
        command_pack
            .mux()
            .with_registry_mut(|registry| {
                let links = registry
                    .session_winlink_keys(session)
                    .expect("target session disappeared");
                for key in links {
                    let link = registry
                        .winlink_mut(key)
                        .expect("session link disappeared");
                    link.clear_alerts();
                    let window = link
                        .window_key()
                        .expect("session link has no window");
                    registry
                        .window_mut(window)
                        .expect("linked window disappeared")
                        .clear_alerts();
                }
            });
        ServerActions::new(command_pack.server()).refresh_session(session, ClientFlags::ALL_REDRAW);
    } else if arguments.flag_count(b'a') != 0 {
        return cmd_kill_session_all(ctx, filter);
    } else if arguments.flag_count(b'g') != 0 {
        // Group membership changes during teardown, so preserve its original order before effects.
        let members = command_pack
            .mux()
            .with_registry(|registry| ServerSessions::new(registry).group_keys(session));
        for member in members {
            ServerActions::new(command_pack.server()).move_session_clients(member);
            session_links::destroy(command_pack.server(), member, true, "cmd_kill_session_exec");
        }
    } else {
        ServerActions::new(command_pack.server()).move_session_clients(session);
        session_links::destroy(command_pack.server(), session, true, "cmd_kill_session_exec");
    }
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_kill_session_all()` from `cmd-kill-session.c`.
/// Kills a snapshot of filter-matching sessions except the target, moving clients before destruction.
fn cmd_kill_session_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx
        .target()
        .session_key();
    let command = ctx.command_borrow();
    let sessions = command
        .mux()
        .with_registry(|registry| ServerSessions::new(registry).keys());
    for session in sessions {
        if Some(session) == target || !cmd_kill_session_filter(ctx, session, filter) {
            continue;
        }
        ServerActions::new(command.server()).move_session_clients(session);
        session_links::destroy(command.server(), session, true, "cmd_kill_session_all");
    }
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_kill_session_filter()` from `cmd-kill-session.c`.
/// Accepts all sessions without a filter, otherwise evaluates its truth in the candidate session context.
fn cmd_kill_session_filter(ctx: &CmdCtx<'_, '_>, session: SessionKey, filter: Option<&BStr>) -> bool {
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
    tree.defaults_by_key(None, Some(session), None, None);
    let expanded = tree.expand(filter);
    format_true(&expanded)
}
