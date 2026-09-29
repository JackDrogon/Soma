use crate::command::arguments::Args;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::format::{FormatTree, format_true};
use crate::mux::model::SessionKey;
pub use crate::mux::session::Session;
pub use crate::mux::window::WinLink;
use crate::mux::window::winlink_pointer;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_panes_window, sort_order_from_string};
use std::ptr;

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
pub static cmd_list_panes_entry: CommandEntry = CommandEntry {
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
unsafe fn cmd_list_panes_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = ctx.target();
    let order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if order.0 == SortOrder::SORT_END.0 && arguments.flag_count(b'O') != 0 {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'a') != 0 {
        cmd_list_panes_server(ctx, arguments);
    } else if arguments.flag_count(b's') != 0 {
        if let Some(session) = target.session_key() {
            cmd_list_panes_session(ctx, arguments, session, ListPanesScope::Session);
        }
    } else {
        cmd_list_panes_window(ctx, arguments, target.session(), target.winlink(), ListPanesScope::Window);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_list_panes_server(ctx: &CmdCtx<'_, '_>, arguments: &Args) {
    let core = ctx.core();
    let mut current = core.with_registry(|registry| registry.first_session_key());
    while let Some(session) = current {
        cmd_list_panes_session(ctx, arguments, session, ListPanesScope::Server);
        current = core.with_registry(|registry| {
            let found = registry.session(session)?;
            registry.next_session_key(&found.name)
        });
    }
}
unsafe fn cmd_list_panes_session(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    session: SessionKey,
    scope: ListPanesScope,
) {
    let core = ctx.core();
    let Some(winlinks) = core.with_registry(|registry| registry.session_winlink_keys(session)) else {
        return;
    };
    for winlink in winlinks {
        let link = winlink_pointer(core.handle(), winlink);
        if !link.is_null() {
            cmd_list_panes_window(ctx, arguments, (*link).session(), link, scope);
        }
    }
}
unsafe fn cmd_list_panes_window(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    s: *mut Session,
    wl: *mut WinLink,
    scope: ListPanesScope,
) {
    let c = ctx.client();
    let mut sort_crit = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: ptr::null_mut(),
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
    sort_crit.order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    let panes = sort_get_panes_window((*wl).window(), &raw mut sort_crit);
    let n = panes.len();
    for wp in panes {
        let mut ft = FormatTree::new(ctx.core_handle(), c, ctx.item_id(), 0, 0);
        ft.add(b"line", |value| write!(value, "{n}"));
        ft.defaults(c, s, wl, wp);
        let tree = &mut *ft;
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
