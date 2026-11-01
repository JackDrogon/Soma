use std::ptr;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_interaction::mode::entry::ModeEntry;
use soma_kernel::error::{CommandError, Error};
use soma_kernel::queue_item::QueueFlow;
use soma_language::catalogue::mode::{
    CMD_CHOOSE_BUFFER_ENTRY, CMD_CHOOSE_CLIENT_ENTRY, CMD_CUSTOMIZE_MODE_ENTRY, CMD_DISPLAY_PANES_ENTRY,
    CMD_SWITCH_MODE_ENTRY,
};
use soma_language::command::Command;
use soma_server::server_actions::ServerActions;
use soma_ui::mode::buffer::buffer_mode_state::WINDOW_BUFFER_MODE;
use soma_ui::mode::client::client_mode_state::WINDOW_CLIENT_MODE;
use soma_ui::mode::customize::lifecycle::WINDOW_CUSTOMIZE_MODE;
use soma_ui::mode::descriptor::WindowModeDescriptor;
use soma_ui::mode::panes::display_panes_mode_state::WINDOW_PANES_MODE;
use soma_ui::mode::switch::WINDOW_SWITCH_MODE;
use soma_ui::mode::tree::window_tree_mode_state::WINDOW_TREE_MODE;

const _: [&WindowModeDescriptor; 6] = [
    &WINDOW_BUFFER_MODE,
    &WINDOW_TREE_MODE,
    &WINDOW_SWITCH_MODE,
    &WINDOW_PANES_MODE,
    &WINDOW_CLIENT_MODE,
    &WINDOW_CUSTOMIZE_MODE,
];

use soma_kernel::sort::SortOrder;
use soma_ui::sort::sort_order_from_string;
pub(crate) const CMD_CHOOSE_TREE_EXEC: CmdExec = cmd_choose_tree_exec;
/// Executes `choose-tree`, `choose-client`, `choose-buffer`, `customize-mode`, `switch-mode`, and
/// `display-panes`, port of `cmd_choose_tree_exec()` in `cmd-choose-tree.c`. Validates `-O`, chooses
/// the mode, and passes copied arguments (`-F`/`-f`/`-K`, display flags, `-Z`, and templates) with the
/// resolved `-t` pane/`-s` source context. Empty buffer/client choices do nothing; bad orders fail.
fn cmd_choose_tree_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let command_pack = ctx.command_borrow();
    // Mode entry accepts mutable arguments; do not alias the queue's immutable command.
    let mut mode_arguments = command
        .args()
        .copy_with_template(
            command_pack
                .clients()
                .queue()
                .list_groups(),
            command_pack
                .mux()
                .widths(),
            &[],
        );
    let arguments = &mode_arguments;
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
    let mode = if ptr::eq(command.entry(), &CMD_CHOOSE_BUFFER_ENTRY) {
        if command_pack
            .formats()
            .buffers()
            .is_empty()
        {
            return Ok(QueueFlow::Normal);
        }
        &WINDOW_BUFFER_MODE
    } else if ptr::eq(command.entry(), &CMD_CHOOSE_CLIENT_ENTRY) {
        if ServerActions::new(command_pack.server()).attached_client_count() == 0 {
            return Ok(QueueFlow::Normal);
        }
        &WINDOW_CLIENT_MODE
    } else if ptr::eq(command.entry(), &CMD_CUSTOMIZE_MODE_ENTRY) {
        &WINDOW_CUSTOMIZE_MODE
    } else if ptr::eq(command.entry(), &CMD_SWITCH_MODE_ENTRY) {
        &WINDOW_SWITCH_MODE
    } else if ptr::eq(command.entry(), &CMD_DISPLAY_PANES_ENTRY) {
        &WINDOW_PANES_MODE
    } else {
        &WINDOW_TREE_MODE
    };
    ModeEntry::new(command_pack).set_pane(
        target
            .pane_key()
            .expect("mode target has a pane"),
        None,
        mode,
        Some(ctx.item_id()),
        Some(&target.snapshot()),
        Some(&mut mode_arguments),
    );
    Ok(QueueFlow::Normal)
}
