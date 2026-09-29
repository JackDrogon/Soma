pub use crate::app::server_client::Client;
use crate::app::server_fn::server_redraw_session;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::cmd_find_from_session;
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::Session;
use crate::mux::session::{session_last, session_next, session_previous, session_select};
pub use crate::mux::window::WinLink;

use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
pub static cmd_select_window_entry: CommandEntry = CommandEntry {
    name: c"select-window",
    alias: Some(c"selectw"),
    args: ArgumentParseSpec {
        template: c"lnpTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-lnpT] [-t target-window]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
pub static cmd_next_window_entry: CommandEntry = CommandEntry {
    name: c"next-window",
    alias: Some(c"next"),
    args: ArgumentParseSpec {
        template: c"at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
pub static cmd_previous_window_entry: CommandEntry = CommandEntry {
    name: c"previous-window",
    alias: Some(c"prev"),
    args: ArgumentParseSpec {
        template: c"at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
pub static cmd_last_window_entry: CommandEntry = CommandEntry {
    name: c"last-window",
    alias: Some(c"last"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
unsafe fn cmd_select_window_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let mut c: *mut Client = ctx.client();
    let mut current: *mut FindState = ctx.current();
    let target = ctx.target();
    let mut wl: *mut WinLink = target.winlink();
    let mut s: *mut Session = target.session();
    let mut next: i32 = 0;
    let mut previous: i32 = 0;
    let mut last: i32 = 0;
    let mut activity: i32 = 0;
    next = ptr::eq(command.entry(), &cmd_next_window_entry) as i32;
    if arguments.flag_count(b'n') != 0 {
        next = 1 as i32;
    }
    previous = ptr::eq(command.entry(), &cmd_previous_window_entry) as i32;
    if arguments.flag_count(b'p') != 0 {
        previous = 1 as i32;
    }
    last = ptr::eq(command.entry(), &cmd_last_window_entry) as i32;
    if arguments.flag_count(b'l') != 0 {
        last = 1 as i32;
    }
    if next != 0 || previous != 0 || last != 0 {
        activity = i32::from(arguments.flag_count(b'a') != 0);
        if next != 0 {
            if session_next(s, activity) != 0 as i32 {
                ctx.error_fmt(|message| message.bytes(b"no next window"));
                return Err(CmdError);
            }
        } else if previous != 0 {
            if session_previous(s, activity) != 0 as i32 {
                ctx.error_fmt(|message| message.bytes(b"no previous window"));
                return Err(CmdError);
            }
        } else if session_last(s) != 0 as i32 {
            ctx.error_fmt(|message| message.bytes(b"no last window"));
            return Err(CmdError);
        }
        cmd_find_from_session(&mut *current, s, FindFlags::empty());
        server_redraw_session(s);
        ctx.insert_hook(current.as_ref(), |name| name.bytes(b"after-select-window"));
    } else {
        let session = &*s;
        if arguments.flag_count(b'T') != 0 && wl == session.current() {
            if session_last(s) != 0 as i32 {
                ctx.error_fmt(|message| message.bytes(b"no last window"));
                return Err(CmdError);
            }
            let current_state = &*current;
            if current_state.session() == s {
                cmd_find_from_session(&mut *current, s, FindFlags::empty());
            }
            server_redraw_session(s);
        } else if session_select(s, (*wl).idx) == 0 as i32 {
            cmd_find_from_session(&mut *current, s, FindFlags::empty());
            server_redraw_session(s);
        }
        ctx.insert_hook(current.as_ref(), |name| name.bytes(b"after-select-window"));
    }
    if !c.is_null()
        && !(*c)
            .session()
            .is_null()
    {
        let session = &*s;
        let current_winlink = &*session.current();
        let window = &mut *current_winlink.window();
        window.latest = (*c).model_key;
    }
    recalculate_sizes();
    Ok(CmdFlow::Normal)
}
