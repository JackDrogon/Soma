use crate::app::server_client::server_client_how_many;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::mux::window::Pane;
use crate::mux::window::window_pane_set_mode;
use std::ptr;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
pub use crate::mux::window::WindowModeDescriptor;
use crate::platform::bytes::build_c_string_or_fatal;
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
use crate::command::cmd::cmd_get_args;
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
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> ArgumentParseKind {
    return ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_choose_tree_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments remain alive for this synchronous handler.
    let arguments = &*args;
    let target = ctx.target();
    let mut wp: *mut Pane = target.pane();
    let mut mode: *const WindowModeDescriptor = ptr::null();
    let mut order: SortOrder = SortOrder::SORT_ACTIVITY;
    order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if order.0 == SortOrder::SORT_END.0 && arguments.flag_count(b'O') != 0 {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_choose_buffer_entry) {
        if paste_is_empty(ctx.core()) {
            return Ok(CmdFlow::Normal);
        }
        mode = &raw const window_buffer_mode;
    } else if ptr::eq(command.entry(), &cmd_choose_client_entry) {
        if server_client_how_many() == 0 as u32 {
            return Ok(CmdFlow::Normal);
        }
        mode = &raw const window_client_mode;
    } else if ptr::eq(command.entry(), &cmd_customize_mode_entry) {
        mode = &raw const window_customize_mode;
    } else if ptr::eq(command.entry(), &cmd_switch_mode_entry) {
        mode = &raw const window_switch_mode;
    } else if ptr::eq(command.entry(), &cmd_display_panes_entry) {
        mode = &raw const window_panes_mode;
    } else {
        mode = &raw const window_tree_mode;
    }
    window_pane_set_mode(wp, ptr::null_mut(), mode, Some(ctx.item_id()), target, args);
    Ok(CmdFlow::Normal)
}
