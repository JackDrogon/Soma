use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::ui::sort::{
    SortCriteria, SortOrder, sort_get_winlinks, sort_get_winlinks_session, sort_order_from_string,
};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub const LIST_WINDOWS_WITH_SESSION_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] ";
pub const LIST_WINDOWS_TEMPLATE: &[u8] = b"#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] [layout #{window_layout}] #{window_id}#{?window_active, (active),}";
pub static CMD_LIST_WINDOWS_ENTRY: CommandEntry = CommandEntry {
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
fn cmd_list_windows_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let criteria = SortCriteria {
        order: match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: &[],
    };
    let requested_template = arguments.get(b'F');
    let filter = arguments.get(b'f');
    if criteria.order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let all_sessions = arguments.flag_count(b'a') != 0;
    let winlinks = if all_sessions {
        sort_get_winlinks(ctx.core(), &criteria)
    } else {
        sort_get_winlinks_session(
            ctx.core(),
            target
                .session_key()
                .expect("target session"),
            &criteria,
        )
    };
    let template: &[u8] = match requested_template {
        Some(template) => template,
        None if all_sessions => LIST_WINDOWS_WITH_SESSION_TEMPLATE,
        None => LIST_WINDOWS_TEMPLATE,
    };
    let link_count = winlinks.len();
    let core = ctx.core();
    for key in winlinks {
        let live = core.with_registry(|registry| {
            registry
                .winlink(key)
                .is_some()
        });
        if !live {
            continue;
        }
        let session = core.with_registry(|registry| {
            registry
                .winlink(key)
                .and_then(|link| link.session_key())
        });
        let mut tree = FormatTree::new_for_keys(
            core,
            FormatContext::Jobs,
            ctx.client_key(),
            ctx.item_id(),
            FormatTag::None,
            FormatFlags::empty(),
        );
        tree.add(b"line", |value| write!(value, "{link_count}"));
        tree.defaults_by_key(ctx.client_key(), session, Some(key), None);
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
