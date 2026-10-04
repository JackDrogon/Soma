use crate::app::server_actions::ServerActions;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::error::{CommandError, Error, MuxError};
pub use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag, format_true};
use crate::mux::layout::layout_close_pane;
use crate::mux::model::{PaneKey, SessionKey, WinLinkKey};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use bstr::BStr;
pub static CMD_KILL_PANE_ENTRY: CommandEntry = CommandEntry {
    name: c"kill-pane",
    alias: Some(c"killp"),
    args: ArgumentParseSpec {
        template: c"af:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_kill_pane_exec,
};
fn cmd_kill_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let core = ctx.core();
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
    let (missing_pane, pane) = core.with_registry(|registry| {
        let pane = target.pane_in(registry);
        (pane.is_none(), target.pane_key())
    });
    if missing_pane {
        let error = Error::from(MuxError::PaneNoActive);
        ctx.report(&error);
        return Err(error);
    }
    ServerActions::new(core).kill_pane(pane.expect("kill-pane target has no key"));
    Ok(CmdFlow::Normal)
}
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
    let core = ctx.core();
    ServerActions::new(core).unzoom_window(window_key);
    let panes = core.with_registry(|registry| {
        registry
            .window_pane_keys(window_key)
            .expect("target window disappeared")
    });
    for pane in panes {
        if Some(pane) == target.pane_key() || !cmd_kill_pane_filter(ctx, session, link, pane, filter) {
            continue;
        }
        let Some(id) = core.with_registry(|registry| {
            registry
                .pane(pane)
                .map(|pane| pane.id())
        }) else {
            continue;
        };
        ServerActions::new(core).remove_pane(id);
        layout_close_pane(core, pane);
        core.windows()
            .remove_pane(window_key, pane);
    }
    ServerActions::new(core).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}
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
    let mut tree = FormatTree::new_for_keys(
        ctx.core(),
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
