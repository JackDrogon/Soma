use crate::app::server_actions::ServerActions;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{Error, MuxError};
use crate::mux::resize::WindowResizes;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SWAP_WINDOW_ENTRY: CommandEntry = CommandEntry {
    name: c"swap-window",
    alias: Some(c"swapw"),
    args: ArgumentParseSpec {
        template: c"ds:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-d] [-s src-window] [-t dst-window]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_swap_window_exec,
};
fn cmd_swap_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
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
    let (source_group, target_group) = ctx
        .core()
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
        return Ok(CmdFlow::Normal);
    }
    ctx.core()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .swap_link_windows(
                    target
                        .winlink_key()
                        .expect("destination link key"),
                    source
                        .winlink_key()
                        .expect("source link key"),
                );
        });
    let marked = ctx
        .core()
        .server_state()
        .marked_pane();
    if marked.winlink_key() == Some(source_link) {
        ctx.core()
            .with_registry(|registry| {
                ctx.core()
                    .server_state()
                    .update_marked_pane(|marked| marked.set_winlink(registry.winlink(target_link)));
            });
    }
    if arguments.flag_count(b'd') != 0 {
        if let Some(index) = target.index() {
            ctx.core()
                .sessions()
                .select(target_key, index);
        }
        if source_key != target_key
            && let Some(index) = source.index()
        {
            ctx.core()
                .sessions()
                .select(source_key, index);
        }
    }
    ctx.core()
        .session_groups()
        .synchronize_from(source_key);
    ServerActions::new(ctx.core()).redraw_session_group(source_key);
    if source_key != target_key {
        ctx.core()
            .session_groups()
            .synchronize_from(target_key);
        ServerActions::new(ctx.core()).redraw_session_group(target_key);
    }
    WindowResizes::new(ctx.core()).recalculate_all(false);
    Ok(CmdFlow::Normal)
}
