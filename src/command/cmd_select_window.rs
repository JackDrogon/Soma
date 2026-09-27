pub use crate::app::server_client::client;
use crate::app::server_fn::server_redraw_session;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_current, cmdq_get_target, cmdq_insert_hook,
};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::{session_last, session_next, session_previous, session_select};
pub use crate::mux::window::winlink;

use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
pub static cmd_select_window_entry: cmd_entry = cmd_entry {
    name: c"select-window",
    alias: Some(c"selectw"),
    args: args_parse {
        template: c"lnpTt:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-lnpT] [-t target-window]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
pub static cmd_next_window_entry: cmd_entry = cmd_entry {
    name: c"next-window",
    alias: Some(c"next"),
    args: args_parse {
        template: c"at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-t target-session]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
pub static cmd_previous_window_entry: cmd_entry = cmd_entry {
    name: c"previous-window",
    alias: Some(c"prev"),
    args: args_parse {
        template: c"at:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-a] [-t target-session]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
pub static cmd_last_window_entry: cmd_entry = cmd_entry {
    name: c"last-window",
    alias: Some(c"last"),
    args: args_parse {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_select_window_exec,
};
unsafe fn cmd_select_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let mut c: *mut client = cmdq_get_client(item);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let target = cmdq_get_target(item);
    let mut wl: *mut winlink = target.winlink();
    let mut s: *mut session = target.session();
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
                cmdq_error_fmt(item, |message| message.bytes(b"no next window"));
                return Err(CmdError);
            }
        } else if previous != 0 {
            if session_previous(s, activity) != 0 as i32 {
                cmdq_error_fmt(item, |message| message.bytes(b"no previous window"));
                return Err(CmdError);
            }
        } else if session_last(s) != 0 as i32 {
            cmdq_error_fmt(item, |message| message.bytes(b"no last window"));
            return Err(CmdError);
        }
        cmd_find_from_session(&mut *current, s, FindFlags::empty());
        server_redraw_session(s);
        cmdq_insert_hook(s, item, current.as_ref(), |name| name.bytes(b"after-select-window"));
    } else {
        let session = &*s;
        if arguments.flag_count(b'T') != 0 && wl == session.current() {
            if session_last(s) != 0 as i32 {
                cmdq_error_fmt(item, |message| message.bytes(b"no last window"));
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
        cmdq_insert_hook(s, item, current.as_ref(), |name| name.bytes(b"after-select-window"));
    }
    if !c.is_null()
        && !(*c)
            .session
            .is_null()
    {
        let session = &*s;
        let current_winlink = &*session.current();
        let window = &mut *current_winlink.window();
        window.latest = c.cast();
    }
    recalculate_sizes();
    Ok(CmdFlow::Normal)
}
