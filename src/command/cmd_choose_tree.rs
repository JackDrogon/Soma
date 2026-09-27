use crate::app::server_client::server_client_how_many;
use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_mode;
use std::ptr;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};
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
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::ui::sort::{sort_order, sort_order_from_string};
pub static cmd_choose_tree_entry: cmd_entry = cmd_entry {
    name: c"choose-tree",
    alias: None,
    args: args_parse {
        template: c"F:f:GhK:kNO:rst:wyZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-GhkNrswZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static cmd_choose_client_entry: cmd_entry = cmd_entry {
    name: c"choose-client",
    alias: None,
    args: args_parse {
        template: c"F:f:hiK:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-hikNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static cmd_choose_buffer_entry: cmd_entry = cmd_entry {
    name: c"choose-buffer",
    alias: None,
    args: args_parse {
        template: c"F:f:K:kNO:rt:yZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-kNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static cmd_customize_mode_entry: cmd_entry = cmd_entry {
    name: c"customize-mode",
    alias: None,
    args: args_parse {
        template: c"F:f:kNt:yZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-kNZ] [-F format] [-f filter] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static cmd_switch_mode_entry: cmd_entry = cmd_entry {
    name: c"switch-mode",
    alias: None,
    args: args_parse {
        template: c"F:kst:wZ",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-kswZ] [-F format] [-t target-pane] [command]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_choose_tree_exec,
};
pub static cmd_display_panes_entry: cmd_entry = cmd_entry {
    name: c"display-panes",
    alias: Some(c"displayp"),
    args: args_parse {
        template: c"d:kNs:t:Z",
        lower: 0,
        upper: 1,
        cb: Some(cmd_choose_tree_args_parse),
    },
    usage: c"[-kNZ] [-d duration] [-s source-window] [-t target-pane] [template]",
    source: cmd_entry_flag {
        flag: Some(b's'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    target: cmd_entry_flag {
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
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_choose_tree_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments remain alive for this synchronous handler.
    let arguments = &*args;
    let target = cmdq_get_target(item);
    let mut wp: *mut window_pane = target.pane();
    let mut mode: *const WindowModeDescriptor = ptr::null();
    let mut order: sort_order = sort_order::SORT_ACTIVITY;
    order = match arguments.get(b'O') {
        Some(value) => sort_order_from_string(build_c_string_or_fatal(|output| output.bytes(value)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if order.0 == sort_order::SORT_END.0 && arguments.flag_count(b'O') != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    if ptr::eq(command.entry(), &cmd_choose_buffer_entry) {
        if paste_is_empty() != 0 {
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
    window_pane_set_mode(wp, ptr::null_mut(), mode, item, target, args);
    Ok(CmdFlow::Normal)
}
