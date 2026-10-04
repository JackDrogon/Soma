use crate::app::server_actions::ServerActions;
use crate::app::server_client::ClientFlags;
use crate::app::server_sessions::ServerSessions;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::error::{CommandError, Error};
pub use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag, format_true};
use crate::mux::model::SessionKey;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use bstr::BStr;
pub static CMD_KILL_SESSION_ENTRY: CommandEntry = CommandEntry {
    name: c"kill-session",
    alias: None,
    args: ArgumentParseSpec {
        template: c"aCgf:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-aCg] [-f filter] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_session_exec,
};
fn cmd_kill_session_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let session = ctx
        .target()
        .session_key()
        .expect("kill-session target has no key");
    let core = ctx.core();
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
        core.with_registry_mut(|registry| {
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
        ServerActions::new(core).refresh_session(session, ClientFlags::ALL_REDRAW);
    } else if arguments.flag_count(b'a') != 0 {
        return cmd_kill_session_all(ctx, filter);
    } else if arguments.flag_count(b'g') != 0 {
        // Group membership changes during teardown, so preserve its original order before effects.
        let members = core.with_registry(|registry| ServerSessions::new(registry).group_keys(session));
        for member in members {
            ServerActions::new(core).move_session_clients(member);
            core.sessions()
                .destroy(member, true, "cmd_kill_session_exec");
        }
    } else {
        ServerActions::new(core).move_session_clients(session);
        core.sessions()
            .destroy(session, true, "cmd_kill_session_exec");
    }
    Ok(CmdFlow::Normal)
}
fn cmd_kill_session_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx
        .target()
        .session_key();
    let core = ctx.core();
    let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
    for session in sessions {
        if Some(session) == target || !cmd_kill_session_filter(ctx, session, filter) {
            continue;
        }
        ServerActions::new(core).move_session_clients(session);
        core.sessions()
            .destroy(session, true, "cmd_kill_session_all");
    }
    Ok(CmdFlow::Normal)
}
fn cmd_kill_session_filter(ctx: &CmdCtx<'_, '_>, session: SessionKey, filter: Option<&BStr>) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    let mut tree = FormatTree::new_for_keys(
        ctx.core(),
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
