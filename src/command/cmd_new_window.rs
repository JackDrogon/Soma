pub use crate::command::cmd_find::FindState;
use std::ffi::CStr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::format::FormatTree;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::app::server_actions::ServerActions;
use crate::app::tmux::{check_name, clean_name};
use crate::mux::resize::recalculate_sizes;
use crate::mux::spawn::SpawnContext;
use crate::mux::spawn::spawn_window;
use bstr::BString;
pub const SPAWN_KILL: i32 = 0x1;
pub const SPAWN_DETACHED: i32 = 0x2;
pub const SPAWN_EMPTY: i32 = 0x40;
pub const NEW_WINDOW_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
use crate::command::cmd::CmdEntryFlags;
pub static cmd_new_window_entry: CommandEntry = CommandEntry {
    name: c"new-window",
    alias: Some(c"neww"),
    args: ArgumentParseSpec {
        template: c"abc:de:EF:kn:PSt:",
        lower: 0,
        upper: -1,
        cb: None,
    },
    usage: c"[-abdEkPS] [-c start-directory] [-e environment] [-F format] [-n window-name] [-t target-window] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_new_window_exec,
};
fn cmd_new_window_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let client_key = ctx.client_key();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let mut winlink_key = target.winlink_key();
    let index = match target.index {
        -1 => None,
        index => Some(index),
    };
    let count = arguments.count();
    let mut window_name = None;
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    if arguments.flag_count(b'E') != 0 && count != 0 && (count != 1 || !has_empty_command) {
        ctx.error_fmt(|message| message.bytes(b"command cannot be given for empty pane"));
        return Err(CmdError);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            name_format,
            client_key,
            Some(session_key),
            None,
            None,
        );
        if !check_name(&expanded) {
            ctx.error_fmt(|message| {
                message.bytes(b"invalid window name: ");
                message.bytes(&expanded);
            });
            return Err(CmdError);
        }
        window_name = clean_name(&expanded, false);
    }

    let mut existing_winlink = None;
    if arguments.flag_count(b'S') != 0 {
        if let Some(index) = index {
            existing_winlink = core.with_registry(|registry| {
                registry
                    .session(session_key)
                    .expect("target session is registered")
                    .winlink_at_index(index)
            });
        } else if let Some(window_name) = &window_name {
            let expanded = FormatTree::expand_single(
                core,
                ctx.item_id(),
                window_name,
                client_key,
                Some(session_key),
                None,
                None,
            );
            let matching_link = core.with_registry(|registry| {
                let session = registry
                    .session(session_key)
                    .expect("target session is registered");
                let mut matching_link = None;
                for key in session.winlink_keys() {
                    let winlink = registry
                        .winlink(key)
                        .expect("target winlink is registered");
                    let window_key = winlink
                        .window_key()
                        .expect("winlink has a window");
                    let window = registry
                        .window(window_key)
                        .expect("linked window is registered");
                    if window.name != expanded {
                        continue;
                    }
                    if matching_link.is_some() {
                        return Err(CmdError);
                    }
                    matching_link = Some(key);
                }
                Ok(matching_link)
            });
            existing_winlink = match matching_link {
                Ok(key) => key,
                Err(error) => {
                    ctx.error_fmt(|message| {
                        message.bytes(b"multiple windows named ");
                        message.bytes(window_name);
                    });
                    return Err(error);
                }
            };
            winlink_key = None;
        }
    }
    if let Some(winlink) = existing_winlink {
        if arguments.flag_count(b'd') != 0 {
            return Ok(CmdFlow::Normal);
        }
        if core
            .sessions()
            .set_current(session_key, Some(winlink))
            == 0
        {
            ServerActions::new(core).redraw_session(session_key);
        }
        if let Some(client) = client_key {
            core.with_registry_mut(|registry| {
                if registry
                    .client_session(client)
                    .is_none()
                {
                    return;
                }
                let session = registry
                    .session(session_key)
                    .expect("target session is live");
                let current = session
                    .current_key()
                    .expect("target session has a current window");
                let winlink = registry
                    .winlink(current)
                    .expect("current winlink is live");
                let window = winlink
                    .window_key()
                    .expect("current winlink has a window");
                registry
                    .window_mut(window)
                    .expect("current window is live")
                    .latest = Some(client);
            });
        }
        recalculate_sizes(core);
        return Ok(CmdFlow::Normal);
    }

    let before = arguments.flag_count(b'b') != 0;
    let index = if arguments.flag_count(b'a') != 0 || before {
        let shuffled = match winlink_key {
            Some(winlink) => core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .shuffle_winlinks_up(session_key, winlink, before)
            }),
            None => None,
        };
        shuffled.or(index)
    } else {
        index
    };
    let mut spawn = SpawnContext::default();
    core.with_registry(|registry| spawn.set_session(target.session_in(registry)));
    spawn.name = window_name;
    spawn.index = index.unwrap_or(-1);
    spawn.cwd = arguments
        .get(b'c')
        .map(BString::from);
    spawn.set_arguments(arguments);
    for value in arguments.flag_values(b'e') {
        let variable = value
            .string()
            .expect("environment flag must be a string");
        spawn
            .environment
            .put(variable, false);
    }
    if arguments.flag_count(b'E') != 0 || count == 1 && has_empty_command {
        spawn.flags |= SPAWN_EMPTY;
    }
    if arguments.flag_count(b'd') != 0 {
        spawn.flags |= SPAWN_DETACHED;
    }
    if arguments.flag_count(b'k') != 0 {
        spawn.flags |= SPAWN_KILL;
    }
    let new_winlink = match spawn_window(core, &mut spawn, Some(ctx.item_id()), ctx.target_client_key()) {
        Ok(key) => key,
        Err(cause) => {
            ctx.error_fmt(|message| {
                message.bytes(b"create window failed: ");
                message.bytes(&cause);
            });
            return Err(CmdError);
        }
    };
    let current_link = core.with_registry(|registry| {
        registry
            .session(session_key)
            .expect("spawn session is live")
            .current_key()
    });
    if arguments.flag_count(b'd') == 0 || current_link == Some(new_winlink) {
        current.fill_from_winlink(core, new_winlink, FindFlags::empty());
        ctx.set_current_target(current);
        ServerActions::new(core).redraw_session_group(session_key);
    } else {
        ServerActions::new(core).status_session_group(session_key);
    }
    if arguments.flag_count(b'P') != 0 {
        let template = arguments
            .get(b'F')
            .map_or(NEW_WINDOW_TEMPLATE.to_bytes(), AsRef::as_ref);
        let active_pane = core.with_registry(|registry| {
            let winlink = registry
                .winlink(new_winlink)
                .expect("new window link is live");
            let window_key = winlink
                .window_key()
                .expect("new window key");
            let window = registry
                .window(window_key)
                .expect("new window is live");
            window.active_key()
        });
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            template,
            ctx.target_client_key(),
            Some(session_key),
            Some(new_winlink),
            active_pane,
        );
        ctx.print_data(&expanded);
    }
    let mut new_target = FindState::default();
    new_target.fill_from_winlink(core, new_winlink, FindFlags::empty());
    ctx.insert_hook(Some(&new_target), |name| name.bytes(b"after-new-window"));
    Ok(CmdFlow::Normal)
}
