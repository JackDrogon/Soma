use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error};
pub use crate::format::FormatTree;
use crate::format::{FormatContext, FormatFlags, FormatTag, format_true};
use crate::ui::sort::{SortCriteria, SortOrder, sort_get_clients, sort_order_from_string};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub const LIST_CLIENTS_TEMPLATE: &[u8] = b"#{client_name}: #{session_name} [#{client_width}x#{client_height} #{client_termname}] #{?#{!=:#{client_uid},#{uid}},[user #{?client_user,#{client_user},#{client_uid},}] ,}#{?client_flags,(,}#{client_flags}#{?client_flags,),}";
pub static CMD_LIST_CLIENTS_ENTRY: CommandEntry = CommandEntry {
    name: c"list-clients",
    alias: Some(c"lsc"),
    args: ArgumentParseSpec {
        template: c"F:f:O:rt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-F format] [-f filter] [-O order][-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::AFTER_HOOK),
    exec: cmd_list_clients_exec,
};
fn cmd_list_clients_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let session_filter = if arguments.flag_count(b't') != 0 {
        target.session_key()
    } else {
        None
    };
    let criteria = SortCriteria {
        order: match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        reversed: arguments.flag_count(b'r') as i32,
        order_seq: &[],
    };
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_CLIENTS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    if criteria.order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let clients = sort_get_clients(ctx.core(), &criteria);
    for (line_number, key) in clients
        .into_iter()
        .enumerate()
    {
        let session = ctx
            .core()
            .with_registry(|registry| {
                registry
                    .client(key)
                    .and_then(|client| client.session_key())
            });
        if session.is_some() && (session_filter.is_none() || session_filter == session) {
            let mut tree = FormatTree::new_for_keys(
                ctx.core(),
                FormatContext::Jobs,
                ctx.client_key(),
                ctx.item_id(),
                FormatTag::None,
                FormatFlags::empty(),
            );
            tree.add(b"line", |value| write!(value, "{line_number}"));
            tree.defaults_by_key(Some(key), None, None, None);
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
    Ok(CmdFlow::Normal)
}
