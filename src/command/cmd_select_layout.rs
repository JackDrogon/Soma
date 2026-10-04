use std::ptr;

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{Error, MuxError};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::{CMD_TARGET_WINDOW_USAGE, CmdEntryFlags};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::layout_spread_out;
use crate::mux::layout_custom::{layout_dump, layout_parse};
use crate::mux::layout_set::{layout_set_next, layout_set_previous, layout_set_select, preset_layout_index};
use crate::mux::resize::WindowResizes;

pub static CMD_SELECT_LAYOUT_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_NEXT_LAYOUT_ENTRY: CommandEntry = CommandEntry {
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
pub static CMD_PREVIOUS_LAYOUT_ENTRY: CommandEntry = CommandEntry {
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
    let next = ptr::eq(command.entry(), &CMD_NEXT_LAYOUT_ENTRY) || arguments.flag_count(b'n') != 0;
    let previous = ptr::eq(command.entry(), &CMD_PREVIOUS_LAYOUT_ENTRY) || arguments.flag_count(b'p') != 0;
    let old_format = core.with_registry(|registry| {
        ctx.target_client_key()
            .and_then(|key| registry.client(key))
            .is_some_and(|client| {
                client
                    .flags()
                    .contains(crate::app::server_client::ClientFlags::CONTROL)
                    && !client
                        .flags()
                        .contains(crate::app::server_client::ClientFlags::CONTROL_NEW_LAYOUTS)
            })
    });
    let old_layout = core.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .replace_old_layout(None)
    });
    let saved_layout = layout_dump(core, window, false, old_format);
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .replace_old_layout(saved_layout);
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
                    preset_layout_index(layout_name)
                } else {
                    core.with_registry(|registry| {
                        registry
                            .window(window)
                            .expect("layout window must be live")
                            .last_layout()
                    })
                };
                if let Some(layout) = layout {
                    layout_set_select(core, window, layout as u32);
                    break '_changed;
                }
            }
            let Some(layout_name) = layout_name else {
                return Ok(CmdFlow::Normal);
            };
            if let Err(cause) = layout_parse(core, window, layout_name) {
                let error = Error::from(MuxError::LayoutApply {
                    layout: layout_name.into(),
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .expect("layout window must be live")
                        .replace_old_layout(old_layout);
                });
                return Err(error);
            }
        }
    }

    WindowResizes::new(core).recalculate_all(false);
    crate::app::server_actions::ServerActions::new(core).redraw_window(window);
    Events::new(core).fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window)));
    Ok(CmdFlow::Normal)
}
