use crate::command::arguments::parse_number;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::mux::resize::{WindowResizes, default_window_size};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub use crate::platform::libc_bindings::INT_MAX;
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const WINDOW_MINIMUM: i32 = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: i32 = 10000 as i32;
pub const WINDOW_SIZE_LARGEST: i32 = 0 as i32;
pub const WINDOW_SIZE_SMALLEST: i32 = 1 as i32;
pub const WINDOW_SIZE_MANUAL: i32 = 2 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_resize_window_entry: CommandEntry = CommandEntry {
    name: c"resize-window",
    alias: Some(c"resizew"),
    args: ArgumentParseSpec {
        template: c"aADLRt:Ux:y:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aADLRU] [-x width] [-y height] [-t target-window] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_resize_window_exec,
};
fn cmd_resize_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let core = ctx.core();
    let window_key = target
        .window_key()
        .expect("resize window key");
    let adjust = if arguments.count() == 0 {
        1
    } else {
        let adjustment = arguments
            .string(0)
            .expect("the argument count was checked");
        match parse_number(adjustment, 1, i64::from(INT_MAX)) {
            Ok(adjustment) => adjustment as u32,
            Err(cause) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"adjustment ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        }
    };
    let (mut sx, mut sy) = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("resize window is registered");
        (window.sx, window.sy)
    });
    if arguments.flag_count(b'x') != 0 {
        sx = match arguments.number(b'x', WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(width) => width as u32,
            Err(cause) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"width ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        };
    }
    if arguments.flag_count(b'y') != 0 {
        sy = match arguments.number(b'y', WINDOW_MINIMUM as i64, WINDOW_MAXIMUM as i64) {
            Ok(height) => height as u32,
            Err(cause) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"height ");
                    message.bytes(cause);
                });
                return Err(CmdError);
            }
        };
    }
    if arguments.flag_count(b'L') != 0 {
        if sx >= adjust {
            sx -= adjust;
        }
    } else if arguments.flag_count(b'R') != 0 {
        sx += adjust;
    } else if arguments.flag_count(b'U') != 0 {
        if sy >= adjust {
            sy -= adjust;
        }
    } else if arguments.flag_count(b'D') != 0 {
        sy += adjust;
    }
    if arguments.flag_count(b'A') != 0 {
        let size = default_window_size(
            ctx.core(),
            None,
            target
                .session_key()
                .expect("resize session key"),
            target.window_key(),
            WINDOW_SIZE_LARGEST,
        );
        sx = size.width;
        sy = size.height;
    } else if arguments.flag_count(b'a') != 0 {
        let size = default_window_size(
            ctx.core(),
            None,
            target
                .session_key()
                .expect("resize session key"),
            target.window_key(),
            WINDOW_SIZE_SMALLEST,
        );
        sx = size.width;
        sy = size.height;
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("resize window is registered");
        window
            .options
            .set_number(b"window-size", i64::from(WINDOW_SIZE_MANUAL));
        window.manual_sx = sx;
        window.manual_sy = sy;
    });
    WindowResizes::new(core).recalculate(window_key, true);
    Ok(CmdFlow::Normal)
}
