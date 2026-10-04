use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::error::{CommandError, Error};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::mux::model::{SessionKey, WinLinkKey};
use crate::mux::window::WinLink;
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_panes_window, sort_order_from_string};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
const WINDOW_PANES_TEMPLATE: &[u8] = b"#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
const SESSION_PANES_TEMPLATE: &[u8] = b"#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
const SERVER_PANES_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
#[derive(Copy, Clone)]
enum ListPanesScope {
    Window,
    Session,
    Server,
}
pub static CMD_LIST_PANES_ENTRY: CommandEntry = CommandEntry {
    name: c"list-panes",
    alias: Some(c"lsp"),
    args: ArgumentParseSpec {
        template: c"aF:f:O:rst:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-asr] [-F format] [-f filter] [-O order][-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_panes_exec,
};
fn cmd_list_panes_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(value),
        None => sort_order_from_string(b""),
    };
    if order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'a') != 0 {
        cmd_list_panes_server(ctx, arguments);
    } else if arguments.flag_count(b's') != 0 {
        if let Some(session) = target.session_key() {
            cmd_list_panes_session(ctx, arguments, session, ListPanesScope::Session);
        }
    } else {
        cmd_list_panes_window(
            ctx,
            arguments,
            target
                .session_key()
                .expect("target session key"),
            target
                .winlink_key()
                .expect("target link key"),
            ListPanesScope::Window,
        );
    }
    Ok(CmdFlow::Normal)
}
fn cmd_list_panes_server(ctx: &CmdCtx<'_, '_>, arguments: &Args) {
    let core = ctx.core();
    let mut current = core.with_registry(|registry| registry.first_session_key());
    while let Some(session) = current {
        cmd_list_panes_session(ctx, arguments, session, ListPanesScope::Server);
        current = core.with_registry(|registry| {
            let found = registry.session(session)?;
            registry.next_session_key(found.name())
        });
    }
}
fn cmd_list_panes_session(ctx: &CmdCtx<'_, '_>, arguments: &Args, session: SessionKey, scope: ListPanesScope) {
    let core = ctx.core();
    let Some(winlinks) = core.with_registry(|registry| registry.session_winlink_keys(session)) else {
        return;
    };
    for winlink in winlinks {
        cmd_list_panes_window(ctx, arguments, session, winlink, scope);
    }
}
fn cmd_list_panes_window(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    session: SessionKey,
    winlink: WinLinkKey,
    scope: ListPanesScope,
) {
    let mut criteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: &[],
    };
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => match scope {
            ListPanesScope::Window => WINDOW_PANES_TEMPLATE,
            ListPanesScope::Session => SESSION_PANES_TEMPLATE,
            ListPanesScope::Server => SERVER_PANES_TEMPLATE,
        },
    };
    let filter = arguments.get(b'f');
    let core = ctx.core();
    criteria.order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(value),
        None => sort_order_from_string(b""),
    };
    let window = core.with_registry(|registry| {
        registry
            .winlink(winlink)
            .and_then(WinLink::window_key)
            .expect("listed winlink has a window")
    });
    let panes = sort_get_panes_window(core, window, &criteria);
    let count = panes.len();
    for pane in panes {
        let mut tree = FormatTree::new_for_keys(
            core,
            FormatContext::Jobs,
            ctx.client_key(),
            ctx.item_id(),
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.add(b"line", |value| write!(value, "{count}"));
        tree.defaults_by_key(ctx.client_key(), Some(session), Some(winlink), Some(pane));
        let visible = if let Some(filter) = filter {
            format_true(&tree.expand(filter))
        } else {
            true
        };
        if visible {
            let line = tree.expand(template);
            ctx.print_data(&line);
        }
    }
}
