use crate::app::paste::{paste_free_bytes, paste_get, paste_get_top};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::mux::window::Pane;
use crate::mux::window::{window_pane_exited, window_pane_write, window_pane_write_raw};
use crate::terminal::screen::ScreenMode;
use crate::terminal::utf8::strvis_bytes;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::{VIS_NOSLASH, VIS_SAFE};
pub static cmd_paste_buffer_entry: CommandEntry = CommandEntry {
    name: c"paste-buffer",
    alias: Some(c"pasteb"),
    args: ArgumentParseSpec {
        template: c"db:prSs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dprS] [-s separator] [-b buffer-name] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_paste_buffer_exec,
};
unsafe fn cmd_paste_buffer_paste(wp: *mut Pane, bytes: &[u8]) {
    let escaped = strvis_bytes(bytes, VIS_SAFE | VIS_NOSLASH);
    window_pane_write_raw(
        wp,
        escaped
            .as_ptr()
            .cast(),
        escaped.len(),
    );
}
unsafe fn cmd_paste_buffer_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let core = ctx.core();
    let mut wp: *mut Pane = target.pane();
    let mut separator: &[u8];
    let bracket = arguments.flag_count(b'p') != 0;
    if window_pane_exited(wp) != 0 {
        ctx.error_fmt(|message| message.bytes(b"target pane has exited"));
        return Err(CmdError);
    }
    let buffer_name = arguments.get(b'b');
    let buffer = if buffer_name.is_none() {
        paste_get_top(core)
    } else {
        let buffer_name = buffer_name.expect("present buffer flag must have a value");
        let buffer = paste_get(core, buffer_name);
        if buffer.is_none() {
            ctx.error_fmt(|message| {
                message.bytes(b"no buffer ");
                message.bytes(buffer_name);
            });
            return Err(CmdError);
        }
        buffer
    };
    if let Some(buffer) = &buffer
        && !(*wp)
            .flags
            .contains(crate::mux::window::PaneFlags::INPUTOFF)
    {
        separator = match arguments.get(b's') {
            Some(value) => value,
            None => {
                if arguments.flag_count(b'r') != 0 {
                    b"\n"
                } else {
                    b"\r"
                }
            }
        };
        let pane = &*wp;
        let screen = &*pane.screen();
        if bracket
            && screen
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            window_pane_write(wp, b"\x1B[200~");
        }
        let mut remaining = buffer.data();
        while let Some(line_end) = remaining
            .iter()
            .position(|byte| *byte == b'\n')
        {
            let line = &remaining[..line_end];
            if arguments.flag_count(b'S') != 0 {
                window_pane_write_raw(
                    wp,
                    line.as_ptr()
                        .cast(),
                    line.len(),
                );
            } else {
                cmd_paste_buffer_paste(wp, line);
            }
            window_pane_write_raw(
                wp,
                separator
                    .as_ptr()
                    .cast(),
                separator.len(),
            );
            remaining = &remaining[line_end + 1..];
        }
        if !remaining.is_empty() {
            if arguments.flag_count(b'S') != 0 {
                window_pane_write_raw(
                    wp,
                    remaining
                        .as_ptr()
                        .cast(),
                    remaining.len(),
                );
            } else {
                cmd_paste_buffer_paste(wp, remaining);
            }
        }
        let pane = &*wp;
        let screen = &*pane.screen();
        if bracket
            && screen
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            window_pane_write(wp, b"\x1B[201~");
        }
    }
    if let Some(buffer) = buffer
        && arguments.flag_count(b'd') != 0
    {
        paste_free_bytes(core, buffer.name(), buffer.order());
    }
    Ok(CmdFlow::Normal)
}
