use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::{CommandError, Error};
use soma_kernel::model_key::{SessionKey, WinLinkKey};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_language::args::Args;
use soma_language::command::Command;
use soma_mux::window::win_link::WinLink;
use soma_ui::sort::{sort_get_panes_window, sort_order_from_string};

const WINDOW_PANES_TEMPLATE: &[u8] = b"#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
const SESSION_PANES_TEMPLATE: &[u8] = b"#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
const SERVER_PANES_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}";
/// Listing scope controlling the default pane label: pane index, window index, or session-qualified index.
#[derive(Copy, Clone)]
enum ListPanesScope {
    Window,
    Session,
    Server,
}
pub(crate) const CMD_LIST_PANES_EXEC: CmdExec = cmd_list_panes_exec;
/// Executes `list-panes`, port of `cmd_list_panes_exec()` in `cmd-list-panes.c`.
/// Lists `-t` window, its session (`-s`), or all sessions (`-a`) with `-F`/`-f` and `-O`/`-r` ordering;
/// invalid explicit sort orders are reported before traversal.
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
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_list_panes_server()` from `cmd-list-panes.c`, traversing sessions in registry name order.
fn cmd_list_panes_server(ctx: &CmdCtx<'_, '_>, arguments: &Args) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let mut current = mux.with_registry(|registry| registry.first_session_key());
    while let Some(session) = current {
        cmd_list_panes_session(ctx, arguments, session, ListPanesScope::Server);
        current = mux.with_registry(|registry| {
            let found = registry.session(session)?;
            registry.next_session_key(found.name())
        });
    }
}
/// Ports `cmd_list_panes_session()` from `cmd-list-panes.c`, listing each link with the chosen scope label.
/// Does nothing if the session no longer has a registry entry.
fn cmd_list_panes_session(ctx: &CmdCtx<'_, '_>, arguments: &Args, session: SessionKey, scope: ListPanesScope) {
    let command = ctx.command_borrow();
    let Some(winlinks) = command
        .mux()
        .with_registry(|registry| registry.session_winlink_keys(session))
    else {
        return;
    };
    for winlink in winlinks {
        cmd_list_panes_window(ctx, arguments, session, winlink, scope);
    }
}
/// Ports `cmd_list_panes_window()` from `cmd-list-panes.c`.
/// Prints sorted/filter-matching panes of a live link using the scope default or `-F` template.
fn cmd_list_panes_window(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    session: SessionKey,
    winlink: WinLinkKey,
    scope: ListPanesScope,
) {
    let mut criteria = SortCriteria::new(SortOrder::SORT_ACTIVITY, arguments.flag_count(b'r') as i32, &[]);
    let template: &[u8] = match arguments.get(b'F') {
        Some(template) => template,
        None => match scope {
            ListPanesScope::Window => WINDOW_PANES_TEMPLATE,
            ListPanesScope::Session => SESSION_PANES_TEMPLATE,
            ListPanesScope::Server => SERVER_PANES_TEMPLATE,
        },
    };
    let filter = arguments.get(b'f');
    let command = ctx.command_borrow();
    let mux = command.mux();
    criteria.set_order(match arguments.get(b'O') {
        Some(value) => sort_order_from_string(value),
        None => sort_order_from_string(b""),
    });
    let window = mux.with_registry(|registry| {
        registry
            .winlink(winlink)
            .and_then(WinLink::window_key)
            .expect("listed winlink has a window")
    });
    let panes = command
        .ui()
        .with_pane_uis(|uis| sort_get_panes_window(mux, uis, window, &criteria));
    let count = panes.len();
    for pane in panes {
        let mut tree = FormatTree::new_for_keys(
            command.formats(),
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
