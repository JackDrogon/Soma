use crate::app::server_actions::ServerActions;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{CommandError, Error};
use crate::mux::resize::WindowResizes;
use crate::mux::session::WindowSelection;

use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_SESSION_USAGE, CmdEntryFlags};
pub static CMD_SELECT_WINDOW_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_NEXT_WINDOW_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_PREVIOUS_WINDOW_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_LAST_WINDOW_ENTRY: CommandEntry = CommandEntry {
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
fn cmd_select_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let session = target
        .session_key()
        .expect("resolved target has a session");
    let sessions = core.sessions();
    let next = ptr::eq(command.entry(), &CMD_NEXT_WINDOW_ENTRY) || arguments.flag_count(b'n') != 0;
    let previous = ptr::eq(command.entry(), &CMD_PREVIOUS_WINDOW_ENTRY) || arguments.flag_count(b'p') != 0;
    let last = ptr::eq(command.entry(), &CMD_LAST_WINDOW_ENTRY) || arguments.flag_count(b'l') != 0;
    let activity = arguments.flag_count(b'a') != 0;
    let mut update_current = true;
    let redraw = if next || previous || last {
        let (result, error) = if next {
            (sessions.next(session, activity), CommandError::TargetNextWindowMissing)
        } else if previous {
            (sessions.previous(session, activity), CommandError::TargetPreviousWindowMissing)
        } else {
            (sessions.last(session), CommandError::TargetLastWindowMissing)
        };
        if result != WindowSelection::Changed {
            let error = Error::from(error);
            ctx.report(&error);
            return Err(error);
        }
        true
    } else {
        let winlink = target
            .winlink_key()
            .expect("resolved target has a winlink");
        let (is_current, index) = core.with_registry(|registry| {
            let selected_session = registry
                .session(session)
                .expect("selected session is registered");
            let selected_link = registry
                .winlink(winlink)
                .expect("selected winlink is registered");
            (selected_session.current_key() == Some(winlink), selected_link.index())
        });
        if arguments.flag_count(b'T') != 0 && is_current {
            if sessions.last(session) != WindowSelection::Changed {
                let error = Error::from(CommandError::TargetLastWindowMissing);
                ctx.report(&error);
                return Err(error);
            }
            update_current = ctx
                .current_target()
                .session_key()
                == Some(session);
            true
        } else {
            sessions.select(session, index) == WindowSelection::Changed
        }
    };
    if redraw {
        if update_current {
            let mut current = ctx.current_target();
            current.fill_from_session(core, session, FindFlags::empty());
            ctx.set_current_target(current);
        }
        ServerActions::new(core).redraw_session(session);
    }
    ctx.insert_hook(Some(&ctx.current_target()), |name| name.bytes(b"after-select-window"));
    if let Some(client) = ctx.client_key() {
        core.with_registry_mut(|registry| {
            if registry
                .client_session(client)
                .is_none()
            {
                return;
            }
            let session = registry
                .session(session)
                .expect("selected session is registered");
            let winlink = registry
                .winlink(
                    session
                        .current_key()
                        .expect("selected session has a current window"),
                )
                .expect("current winlink is registered");
            let window = winlink
                .window_key()
                .expect("current winlink has a window");
            registry
                .window_mut(window)
                .expect("current window is registered")
                .set_latest_client(Some(client));
        });
    }
    WindowResizes::new(core).recalculate_all(false);
    Ok(CmdFlow::Normal)
}
