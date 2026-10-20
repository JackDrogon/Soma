use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::kernel::error::{CommandError, Error};
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::sort::{SortCriteria, SortOrder};
use crate::language::Command;
use crate::ui::sort::{sort_get_winlinks, sort_get_winlinks_session, sort_order_from_string};

pub const LIST_WINDOWS_WITH_SESSION_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] ";
pub const LIST_WINDOWS_TEMPLATE: &[u8] = b"#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] [layout #{window_layout}] #{window_id}#{?window_active, (active),}";
pub(in crate::command) const CMD_LIST_WINDOWS_EXEC: CmdExec = cmd_list_windows_exec;
/// Executes `list-windows`, port of `cmd_list_windows_exec()` in `cmd-list-windows.c`.
/// Prints window links from `-t` session or all (`-a`) using `-F`/`-f` and `-O`/`-r` order, skipping
/// links lost during expansion/output. Invalid explicit orders are reported before listing.
fn cmd_list_windows_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let criteria = SortCriteria::new(
        match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        arguments.flag_count(b'r') as i32,
        &[],
    );
    let requested_template = arguments.get(b'F');
    let filter = arguments.get(b'f');
    if criteria.order() == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let all_sessions = arguments.flag_count(b'a') != 0;
    let winlinks = if all_sessions {
        sort_get_winlinks(mux.mux(), &criteria)
    } else {
        sort_get_winlinks_session(
            mux.mux(),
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
    for key in winlinks {
        let live = mux.with_registry(|registry| {
            registry
                .winlink(key)
                .is_some()
        });
        if !live {
            continue;
        }
        let session = mux.with_registry(|registry| {
            registry
                .winlink(key)
                .and_then(|link| link.session_key())
        });
        let mut tree = FormatTree::new_for_keys(
            command_pack.formats(),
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
    Ok(QueueFlow::Normal)
}
