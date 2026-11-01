use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::{CommandError, Error};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_language::command::Command;
use soma_ui::sort::{sort_get_clients, sort_order_from_string};

pub(crate) const LIST_CLIENTS_TEMPLATE: &[u8] = b"#{client_name}: #{session_name} [#{client_width}x#{client_height} #{client_termname}] #{?#{!=:#{client_uid},#{uid}},[user #{?client_user,#{client_user},#{client_uid},}] ,}#{?client_flags,(,}#{client_flags}#{?client_flags,),}";
pub(crate) const CMD_LIST_CLIENTS_EXEC: CmdExec = cmd_list_clients_exec;
/// Executes `list-clients`, port of `cmd_list_clients_exec()` in `cmd-list-clients.c`.
/// Prints attached clients, optionally restricted to `-t`, with `-F`/`-f` formatting and filtering
/// and `-O`/`-r` ordering. Reports an invalid explicitly requested order.
fn cmd_list_clients_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let session_filter = if arguments.flag_count(b't') != 0 {
        target.session_key()
    } else {
        None
    };
    let criteria = SortCriteria::new(
        match arguments.get(b'O') {
            Some(value) => sort_order_from_string(value),
            None => sort_order_from_string(b""),
        },
        arguments.flag_count(b'r') as i32,
        &[],
    );
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => LIST_CLIENTS_TEMPLATE,
    };
    let filter = arguments.get(b'f');
    if criteria.order() == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let command_pack = ctx.command_borrow();
    let clients = sort_get_clients(
        command_pack
            .clients()
            .clients(),
        &criteria,
    );
    for (line_number, key) in clients
        .into_iter()
        .enumerate()
    {
        let session = command_pack
            .clients()
            .with_clients(|clients| {
                clients
                    .client(key)
                    .and_then(|client| client.session_key())
            });
        if session.is_some() && (session_filter.is_none() || session_filter == session) {
            let mut tree = FormatTree::new_for_keys(
                command_pack.formats(),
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
    Ok(QueueFlow::Normal)
}
