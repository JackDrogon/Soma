pub use crate::app::server_client::Client;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
pub use crate::mux::session::Session;
pub use crate::mux::window::Pane;
use crate::mux::window::window_pane_set_mode;
use crate::terminal::tty::tty_window_offset;
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
pub use crate::mux::window::WindowModeDescriptor;
use crate::ui::window_clock::window_clock_mode;
use crate::ui::window_copy::{
    window_copy_mode, window_copy_pagedown, window_copy_pageup, window_copy_scroll,
    window_copy_set_line_numbers, window_copy_start_drag,
};

const _: [*const WindowModeDescriptor; 2] = [&raw const window_clock_mode, &raw const window_copy_mode];

use crate::command::cmd::{CMD_TARGET_PANE_USAGE, CmdEntryFlags};
use crate::command::cmd::{cmd_get_args, cmd_mouse_pane};
use crate::mux::window::window_pane_reset_mode_all;
pub static cmd_copy_mode_entry: CommandEntry = CommandEntry {
    name: c"copy-mode",
    alias: None,
    args: ArgumentParseSpec {
        template: c"dekHMqSs:t:u",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dekHMqSu] [-s src-pane] [-t target-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::READ_ONLY),
    exec: cmd_copy_mode_exec,
};
pub static cmd_clock_mode_entry: CommandEntry = CommandEntry {
    name: c"clock-mode",
    alias: None,
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_PANE_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_copy_mode_exec,
};
unsafe fn cmd_copy_mode_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let args = cmd_get_args((command as *const Command).cast_mut());
    // SAFETY: command arguments remain alive for this synchronous handler.
    let arguments = &*args;
    let event = &mut *ctx.event();
    let source = ctx.source();
    let target = ctx.target();
    let mut c: *mut Client = ctx.client();
    let mut s: *mut Session = ptr::null_mut();
    let mut wp: *mut Pane = target.pane();
    let mut swp: *mut Pane = ptr::null_mut();
    let mut tty_ox: u32 = 0;
    let mut tty_oy: u32 = 0;
    let mut tty_sx: u32 = 0;
    let mut tty_sy: u32 = 0;
    let mut line_numbers: i32 = 0;
    if arguments.flag_count(b'q') != 0 {
        window_pane_reset_mode_all(wp);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'M') != 0 {
        wp = cmd_mouse_pane(&raw mut event.m, &raw mut s, ptr::null_mut());
        if wp.is_null() {
            return Ok(CmdFlow::Normal);
        }
        if c.is_null() || (*c).session() != s {
            return Ok(CmdFlow::Normal);
        }
    }
    if ptr::eq(command.entry(), &cmd_clock_mode_entry) {
        window_pane_set_mode(
            wp,
            ptr::null_mut(),
            &raw const window_clock_mode,
            Some(ctx.item_id()),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b's') != 0 {
        swp = source.pane();
    } else {
        swp = wp;
    }
    line_numbers = 1 as i32;
    if event
        .key
        .is_mouse()
    {
        line_numbers = 0 as i32;
    }
    if window_pane_set_mode(wp, swp, &raw const window_copy_mode, Some(ctx.item_id()), ptr::null_mut(), args)
        == 0
    {
        window_copy_set_line_numbers(wp, line_numbers);
        if arguments.flag_count(b'M') != 0 {
            window_copy_start_drag(c, &raw mut event.m);
        }
    } else {
        window_copy_set_line_numbers(wp, line_numbers);
    }
    if arguments.flag_count(b'u') != 0 {
        window_copy_pageup(wp, 0 as i32);
    }
    if arguments.flag_count(b'd') != 0 {
        window_copy_pagedown(wp, 0 as i32, arguments.flag_count(b'e') as i32);
    }
    if arguments.flag_count(b'S') != 0 {
        tty_window_offset(&raw mut (*c).tty, &raw mut tty_ox, &raw mut tty_oy, &raw mut tty_sx, &raw mut tty_sy);
        window_copy_scroll(
            wp,
            (*c).tty
                .mouse_slider_mpos,
            event
                .m
                .y,
            tty_oy,
            arguments.flag_count(b'e') as i32,
        );
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Normal)
}
