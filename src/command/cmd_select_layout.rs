use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_WINDOW_USAGE, CmdEntryFlags};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::layout_spread_out;
use crate::mux::layout_custom::{layout_dump, layout_parse};
use crate::mux::layout_set::{layout_set_lookup, layout_set_next, layout_set_previous, layout_set_select};
use crate::mux::resize::recalculate_sizes;
use crate::platform::bytes::build_c_string_or_fatal;

pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 1;
pub static cmd_select_layout_entry: CommandEntry = CommandEntry {
    name: c"select-layout",
    alias: Some(c"selectl"),
    args: ArgumentParseSpec {
        template: c"Enopt:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-Enop] [-t target-pane] [layout-name]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
pub static cmd_next_layout_entry: CommandEntry = CommandEntry {
    name: c"next-layout",
    alias: Some(c"nextl"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};
pub static cmd_previous_layout_entry: CommandEntry = CommandEntry {
    name: c"previous-layout",
    alias: Some(c"prevl"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE,
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_select_layout_exec,
};

fn cmd_select_layout_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("layout target window key");
    crate::app::server_actions::ServerActions::new(core).unzoom_window(window);
    let next = ptr::eq(command.entry(), &cmd_next_layout_entry) || arguments.flag_count(b'n') != 0;
    let previous = ptr::eq(command.entry(), &cmd_previous_layout_entry) || arguments.flag_count(b'p') != 0;
    let old_format = core.with_registry(|registry| {
        ctx.target_client_key()
            .and_then(|key| registry.client(key))
            .is_some_and(|client| {
                client
                    .flags
                    .contains(crate::app::server_client::ClientFlags::CONTROL)
                    && !client
                        .flags
                        .contains(crate::app::server_client::ClientFlags::CONTROL_NEW_LAYOUTS)
            })
    });
    let flags = if old_format { LAYOUT_CUSTOM_OLD_FORMAT } else { 0 };
    let old_layout = core.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .old_layout
            .take()
    });
    let saved_layout = layout_dump(core, window, false, flags);
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .old_layout = saved_layout;
    });

    '_changed: {
        if next || previous {
            if next {
                layout_set_next(core, window);
            } else {
                layout_set_previous(core, window);
            }
        } else if arguments.flag_count(b'E') != 0 {
            layout_spread_out(
                core,
                target
                    .pane_key()
                    .expect("layout target pane key"),
            );
        } else {
            let layout_name: Option<&[u8]> = if arguments.count() != 0 {
                Some(
                    arguments
                        .string(0)
                        .expect("layout argument must be text")
                        .as_ref(),
                )
            } else if arguments.flag_count(b'o') != 0 {
                match &old_layout {
                    Some(layout) => Some(layout.as_slice()),
                    None => None,
                }
            } else {
                None
            };
            if arguments.flag_count(b'o') == 0 {
                let layout = if let Some(layout_name) = layout_name {
                    layout_set_lookup(build_c_string_or_fatal(|output| output.bytes(layout_name)).as_c_str())
                } else {
                    core.with_registry(|registry| {
                        registry
                            .window(window)
                            .expect("layout window must be live")
                            .lastlayout
                    })
                };
                if layout != -1 {
                    layout_set_select(core, window, layout as u32);
                    break '_changed;
                }
            }
            let Some(layout_name) = layout_name else {
                return Ok(CmdFlow::Normal);
            };
            if let Err(cause) = layout_parse(core, window, layout_name) {
                ctx.error_fmt(|message| {
                    message.bytes(&cause);
                    message.bytes(b": ");
                    message.bytes(layout_name);
                });
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .expect("layout window must be live")
                        .old_layout = old_layout;
                });
                return Err(CmdError);
            }
        }
    }

    recalculate_sizes(core);
    crate::app::server_actions::ServerActions::new(core).redraw_window(window);
    Events::new(core).fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window)));
    Ok(CmdFlow::Normal)
}
