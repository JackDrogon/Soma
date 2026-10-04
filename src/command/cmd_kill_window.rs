use crate::app::server_actions::ServerActions;
use crate::app::server_sessions::ServerSessions;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::error::{CommandError, Error, MuxError};
pub use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag, format_true};
use crate::mux::model::{SessionKey, WinLinkKey};
use crate::mux::resize::WindowResizes;
pub use crate::mux::window::WinLink;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use bstr::BStr;
pub static CMD_KILL_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"kill-window",
    alias: Some(c"killw"),
    args: ArgumentParseSpec {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_window_exec,
};
pub static CMD_UNLINK_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"unlink-window",
    alias: Some(c"unlinkw"),
    args: ArgumentParseSpec {
        template: c"kt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-k] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_kill_window_exec,
};
fn cmd_kill_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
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
        let linked = ctx
            .core()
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
        crate::app::server_actions::ServerActions::new(ctx.core()).unlink_window(
            target
                .session_key()
                .expect("unlink session key"),
            target
                .winlink_key()
                .expect("unlink link key"),
        );
        WindowResizes::new(ctx.core()).recalculate_all(false);
        return Ok(CmdFlow::Normal);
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
    Ok(CmdFlow::Normal)
}
fn cmd_kill_window_all(ctx: &CmdCtx<'_, '_>, filter: Option<&BStr>) -> CmdResult {
    let target = ctx.target();
    let core = ctx.core();
    let session = target
        .session_key()
        .expect("kill-window target has no session key");
    let target_window = target
        .window_key()
        .expect("kill-window target has no window key");
    let links = core.with_registry(|registry| {
        registry
            .session_winlink_keys(session)
            .expect("target session disappeared")
    });
    if links.len() == 1 {
        return Ok(CmdFlow::Normal);
    }
    // Each kill may remove several links; restart in index order, as the C loop does.
    loop {
        let links = core.with_registry(|registry| {
            registry
                .session_winlink_keys(session)
                .expect("target session disappeared")
        });
        let mut killed = false;
        for link in links {
            let window = core.with_registry(|registry| {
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
    let mut found = 0;
    let mut kill_current = false;
    let links = core.with_registry(|registry| {
        registry
            .session_winlink_keys(session)
            .expect("target session disappeared")
    });
    for link in links {
        let window = core.with_registry(|registry| {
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
    let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
    for session in sessions {
        ServerActions::new(core).renumber_session(session);
    }
    Ok(CmdFlow::Normal)
}
fn cmd_kill_window_link(ctx: &CmdCtx<'_, '_>, link: WinLinkKey, renumber: bool) {
    let core = ctx.core();
    let window = core.with_registry(|registry| {
        let link = registry.winlink(link)?;
        Some(
            link.window_key()
                .expect("killed window key"),
        )
    });
    if let Some(window) = window {
        ServerActions::new(core).kill_window(window, renumber);
    }
}
fn cmd_kill_window_filter(
    ctx: &CmdCtx<'_, '_>,
    session: SessionKey,
    winlink: WinLinkKey,
    filter: Option<&BStr>,
) -> bool {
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
    tree.defaults_by_key(None, Some(session), Some(winlink), None);
    let expanded = tree.expand(filter);
    format_true(&expanded)
}
