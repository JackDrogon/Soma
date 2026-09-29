use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::{FormatTree, format_true};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::ui::sort::{
    SortCriteria, SortOrder, sort_get_winlinks, sort_get_winlinks_session, sort_order_from_string,
};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub const LIST_WINDOWS_WITH_SESSION_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] ";
pub const LIST_WINDOWS_TEMPLATE: &[u8] = b"#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] [layout #{window_layout}] #{window_id}#{?window_active, (active),}";
pub static cmd_list_windows_entry: CommandEntry = CommandEntry {
    name: c"list-windows",
    alias: Some(c"lsw"),
    args: ArgumentParseSpec {
        template: c"aF:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-ar] [-F format] [-f filter] [-O order][-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_list_windows_exec,
};
unsafe fn cmd_list_windows_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = ctx.target();
    let mut sort_crit = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let requested_template = arguments.get(b'F');
    let filter = arguments.get(b'f');
    sort_crit.order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if sort_crit
        .order
        .0
        == SortOrder::SORT_END.0
        && arguments.flag_count(b'O') != 0
    {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = arguments.flag_count(b'r') as i32;
    let all_sessions = arguments.flag_count(b'a') != 0;
    let winlinks = if all_sessions {
        sort_get_winlinks(&raw mut sort_crit)
    } else {
        sort_get_winlinks_session(target.session(), &raw mut sort_crit)
    };
    let template: &[u8] = match requested_template {
        Some(template) => template,
        None if all_sessions => LIST_WINDOWS_WITH_SESSION_TEMPLATE,
        None => LIST_WINDOWS_TEMPLATE,
    };
    let n = winlinks.len();
    let core = ctx.core();
    for wl in winlinks {
        let Some(key) = (*wl).key else { continue };
        let live = core.with_registry(|registry| matches!(registry.winlink(key), Some(_)));
        if !live {
            continue;
        }
        let winlink = &*wl;
        let session = winlink.session();
        let mut ft = FormatTree::new(ctx.core_handle(), ctx.client(), ctx.item_id(), 0, 0);
        ft.add(b"line", |value| write!(value, "{n}"));
        ft.defaults(ctx.client(), session, wl, ptr::null_mut());
        // SAFETY: format_defaults has returned, so this is the only live tree reference.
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
    Ok(CmdFlow::Normal)
}
