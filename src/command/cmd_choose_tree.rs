use crate::app::server_client::server_client_how_many;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::mux::window::window_pane_set_mode;
use std::ptr;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
pub use crate::mux::window::WindowModeDescriptor;
use crate::ui::window_buffer::window_buffer_mode;
use crate::ui::window_client::window_client_mode;
use crate::ui::window_customize::window_customize_mode;
use crate::ui::window_panes::window_panes_mode;
use crate::ui::window_switch::window_switch_mode;
use crate::ui::window_tree::window_tree_mode;

const _: [*const WindowModeDescriptor; 6] = [
    &raw const window_buffer_mode,
    &raw const window_tree_mode,
    &raw const window_switch_mode,
    &raw const window_panes_mode,
    &raw const window_client_mode,
    &raw const window_customize_mode,
];

use crate::app::paste::paste_is_empty;
use crate::command::cmd::CmdEntryFlags;
use crate::ui::sort::{SortOrder, sort_order_from_string};
pub static cmd_choose_tree_entry: CommandEntry = CommandEntry {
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
pub static cmd_choose_client_entry: CommandEntry = CommandEntry {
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
pub static cmd_choose_buffer_entry: CommandEntry = CommandEntry {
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
pub static cmd_customize_mode_entry: CommandEntry = CommandEntry {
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
pub static cmd_switch_mode_entry: CommandEntry = CommandEntry {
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
pub static cmd_display_panes_entry: CommandEntry = CommandEntry {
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
) -> Result<ArgumentParseKind, crate::command::arguments::ArgsError> {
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
    if order.0 == SortOrder::SORT_END.0 && arguments.flag_count(b'O') != 0 {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    let mode = if ptr::eq(command.entry(), &cmd_choose_buffer_entry) {
        if paste_is_empty(ctx.core()) {
            return Ok(CmdFlow::Normal);
        }
        &window_buffer_mode
    } else if ptr::eq(command.entry(), &cmd_choose_client_entry) {
        if server_client_how_many(ctx.core()) == 0 {
            return Ok(CmdFlow::Normal);
        }
        &window_client_mode
    } else if ptr::eq(command.entry(), &cmd_customize_mode_entry) {
        &window_customize_mode
    } else if ptr::eq(command.entry(), &cmd_switch_mode_entry) {
        &window_switch_mode
    } else if ptr::eq(command.entry(), &cmd_display_panes_entry) {
        &window_panes_mode
    } else {
        &window_tree_mode
    };
    window_pane_set_mode(
        ctx.core(),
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
