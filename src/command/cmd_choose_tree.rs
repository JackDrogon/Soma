use crate::app::server_actions::ServerActions;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error};
use std::ptr;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
pub use crate::mux::window::WindowModeDescriptor;
use crate::ui::window_buffer::WINDOW_BUFFER_MODE;
use crate::ui::window_client::WINDOW_CLIENT_MODE;
use crate::ui::window_customize::WINDOW_CUSTOMIZE_MODE;
use crate::ui::window_panes::WINDOW_PANES_MODE;
use crate::ui::window_switch::WINDOW_SWITCH_MODE;
use crate::ui::window_tree::WINDOW_TREE_MODE;

const _: [&WindowModeDescriptor; 6] = [
    &WINDOW_BUFFER_MODE,
    &WINDOW_TREE_MODE,
    &WINDOW_SWITCH_MODE,
    &WINDOW_PANES_MODE,
    &WINDOW_CLIENT_MODE,
    &WINDOW_CUSTOMIZE_MODE,
];

use crate::app::paste::paste_is_empty;
use crate::command::cmd::CmdEntryFlags;
use crate::ui::sort::{SortOrder, sort_order_from_string};
pub static CMD_CHOOSE_TREE_ENTRY: CommandEntry = CommandEntry {
    name: c"choose-tree",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:GhK:kNO:rst:wyZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-GhkNrswZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static CMD_CHOOSE_CLIENT_ENTRY: CommandEntry = CommandEntry {
    name: c"choose-client",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:hiK:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-hikNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static CMD_CHOOSE_BUFFER_ENTRY: CommandEntry = CommandEntry {
    name: c"choose-buffer",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:K:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-kNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static CMD_CUSTOMIZE_MODE_ENTRY: CommandEntry = CommandEntry {
    name: c"customize-mode",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:f:kNt:yZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-kNZ] [-F format] [-f filter] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static CMD_SWITCH_MODE_ENTRY: CommandEntry = CommandEntry {
    name: c"switch-mode",
    alias: None,
    args: ArgumentParseSpec {
        template: c"F:kst:wZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-kswZ] [-F format] [-t target-pane] [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static CMD_DISPLAY_PANES_ENTRY: CommandEntry = CommandEntry {
    name: c"display-panes",
    alias: Some(c"displayp"),
    args: ArgumentParseSpec {
        template: c"d:kNs:t:Z",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-kNZ] [-d duration] [-s source-window] [-t target-pane] [template]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_choose_tree_exec,
};
fn cmd_choose_tree_args_parse(
    _args: &Args,
    _index: usize,
    _cursor: &mut usize,
) -> crate::error::Result<ArgumentParseKind> {
    Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
}
fn cmd_choose_tree_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    // Mode entry accepts mutable arguments; do not alias the queue's immutable command.
    let mut mode_arguments = command
        .args()
        .copy_with_template(ctx.core(), &[]);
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
        if paste_is_empty(ctx.core()) {
            return Ok(CmdFlow::Normal);
        }
        &WINDOW_BUFFER_MODE
    } else if ptr::eq(command.entry(), &CMD_CHOOSE_CLIENT_ENTRY) {
        if ServerActions::new(ctx.core()).attached_client_count() == 0 {
            return Ok(CmdFlow::Normal);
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
    ctx.core()
        .modes()
        .set_pane(
            target
                .pane_key()
                .expect("mode target has a pane"),
            None,
            mode,
            Some(ctx.item_id()),
            Some(target),
            Some(&mut mode_arguments),
        );
    Ok(CmdFlow::Normal)
}
