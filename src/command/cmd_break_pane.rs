use crate::app::server_actions::ServerActions;
use crate::app::server_client::server_client_remove_pane;
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::Args;
use crate::command::cmd::{CmdEntryFlags, CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::config::options::OptionOwner;
use crate::events::{Events, Notification, NotificationData};
use crate::format::FormatTree;
use crate::mux::layout::{
    PaneBorderLines, layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_floating_args_parse,
    layout_init, layout_remove_tile,
};
use crate::mux::names::default_window_name;
use crate::mux::window::{
    PaneFlags, window_add_ref, window_fire_pane_moved, window_lost_pane, window_remove_ref,
    window_set_active_pane, window_set_name,
};
use crate::ui::window_border::window_set_fill_cells;
use std::ffi::CStr;
use std::mem;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const WINDOW_ZOOMED: i32 = 0x8;
pub const BREAK_PANE_TEMPLATE: &CStr = c"#{session_name}:#{window_index}.#{pane_index}";
pub static cmd_break_pane_entry: CommandEntry = CommandEntry {
    name: c"break-pane",
    alias: Some(c"breakp"),
    args: ArgumentParseSpec {
        template: c"abdPF:n:s:t:Wx:X:y:Y:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::WINDOW_INDEX,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_break_pane_exec,
};
fn cmd_break_pane_float(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    let core = ctx.core();
    let source = ctx.source();
    let window_key = source
        .window_key()
        .expect("floating window key");
    let pane_key = source
        .pane_key()
        .expect("floating pane key");
    let lines = PaneBorderLines(
        core.options(OptionOwner::Window(window_key))
            .number(b"pane-border-lines") as u32,
    );
    let geometry = core.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("floating window must be live");
        let pane = source
            .pane_in(registry)
            .expect("floating pane must be live");
        if pane.is_floating(&window.layout) {
            return Err(b"pane is already floating".as_slice());
        }
        // A zoom hides every other pane's layout cell, so the cell is only read after this check.
        if window.flags & WINDOW_ZOOMED != 0 {
            return Err(b"can't float a pane while window is zoomed".as_slice());
        }
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        Ok((
            cell,
            window
                .layout
                .floating_geometry(cell),
        ))
    });
    let (cell, floating_geometry) = match geometry {
        Ok(geometry) => geometry,
        Err(error) => {
            ctx.error_fmt(|message| message.bytes(error));
            return Err(CmdError);
        }
    };
    let floating_geometry =
        match layout_floating_args_parse(core, ctx.item_id(), arguments, lines, window_key, floating_geometry) {
            Ok(geometry) => geometry,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"failed to float pane: ");
                    message.bytes(&error);
                });
                return Err(CmdError);
            }
        };
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window
            .layout
            .set_floating_geometry(cell, floating_geometry);
    });
    layout_remove_tile(core, window_key, cell);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window
            .layout
            .set_geometry(cell, floating_geometry);
        window
            .layout
            .set_floating(cell, true);
        window.move_pane_in_z_order(pane_key, 0);
    });
    if arguments.flag_count(b'd') == 0 {
        window_set_active_pane(core, window_key, pane_key, true);
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        layout_fix_offsets(window);
    });
    layout_fix_panes(core, window_key, None);
    Events::new(core).fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
    ServerActions::new(core).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}
fn cmd_break_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let core = ctx.core();
    let actions = ServerActions::new(core);
    let arguments = command.args();
    let mut current = ctx.current_target();
    let target = ctx.target();
    let source = ctx.source();
    let target_client = ctx.target_client_key();
    let source_session = source
        .session_key()
        .expect("source session key");
    let destination_session = target
        .session_key()
        .expect("destination session key");
    let source_link = source
        .winlink_key()
        .expect("source link key");
    let source_window = source
        .window_key()
        .expect("source window key");
    let pane_key = source
        .pane_key()
        .expect("source pane key");
    let mut index = (target.index != -1).then_some(target.index);
    let name = arguments.get(b'n');
    let detached = arguments.flag_count(b'd') != 0;
    let (old_index, modal) = core.with_registry(|registry| {
        let winlink = source
            .winlink_in(registry)
            .expect("source link must be live");
        let window = source
            .window_in(registry)
            .expect("source window must be live");
        (winlink.idx, window.modal_key() == Some(pane_key))
    });
    if modal {
        ctx.error_fmt(|message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'W') != 0 {
        return cmd_break_pane_float(ctx, arguments);
    }
    if let Some(name) = name
        && !check_name(name)
    {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid window name: ");
            message.bytes(name);
        });
        return Err(CmdError);
    }
    let before = arguments.flag_count(b'b') != 0;
    if arguments.flag_count(b'a') != 0 || before {
        let link = match target.winlink_key() {
            Some(key) => Some(key),
            None => core.with_registry(|registry| {
                target
                    .session_in(registry)
                    .expect("destination session must be live")
                    .current_key()
            }),
        };
        let link = link.ok_or(CmdError)?;
        index = Some(
            core.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .shuffle_winlinks_up(destination_session, link, before)
            })
            .ok_or(CmdError)?,
        );
    }
    actions.unzoom_window(source_window);
    let pane_count = core.with_registry(|registry| {
        let window = registry
            .window_storage(source_window)
            .expect("source window disappeared");
        window.count_panes(registry, true)
    });

    // A lone pane moves its existing window; otherwise transfer it into a new window.
    let destination_link = if pane_count == 1 {
        if let Err(cause) =
            actions.link_window(source_session, source_link, destination_session, index, false, !detached)
        {
            ctx.error_fmt(|message| message.bytes(&cause));
            return Err(CmdError);
        }
        if let Some(name) = name {
            window_set_name(core, source_window, name, false);
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_storage_mut(source_window)
                    .expect("linked window disappeared");
                window
                    .options
                    .set_number(b"automatic-rename", 0);
            });
        }
        actions.unlink_window(source_session, source_link);
        let (link, destination_index) = core
            .with_registry(|registry| {
                let session = registry
                    .session(destination_session)
                    .expect("destination session disappeared");
                let link = registry
                    .winlinks()
                    .winlink_by_window(&session.windows, source_window)?;
                let winlink = registry
                    .winlink(link)
                    .expect("destination link disappeared");
                Some((link, winlink.idx))
            })
            .ok_or(CmdError)?;
        window_fire_pane_moved(core, pane_key, source_window, old_index, source_window, destination_index);
        link
    } else {
        if let Some(index) = index {
            let index_in_use = core.with_registry(|registry| {
                let session = registry
                    .session(destination_session)
                    .expect("destination session disappeared");
                session
                    .winlink_at_index(index)
                    .is_some()
            });
            if index_in_use {
                ctx.error_fmt(|message| write!(message, "index in use: {index}"));
                return Err(CmdError);
            }
        }
        let (pane_id, previous_key, next_key) = core.with_registry_mut(|registry| {
            let pane_id = registry
                .pane(pane_key)
                .expect("source pane disappeared")
                .id;
            let window = registry
                .window_storage_mut(source_window)
                .expect("source window disappeared");
            let previous = window.ordered_pane_neighbor(&window.panes, pane_key, false);
            let next = window.ordered_pane_neighbor(&window.panes, pane_key, true);
            window
                .panes
                .retain(|pane| *pane != pane_key);
            window
                .z_order
                .retain(|pane| *pane != pane_key);
            (pane_id, previous, next)
        });
        server_client_remove_pane(core, pane_id);
        window_lost_pane(core, source_window, pane_key, previous_key, next_key);
        layout_close_pane(core, pane_key);
        let (width, height, xpixel, ypixel) = core.with_registry(|registry| {
            let window = registry
                .window_storage(source_window)
                .expect("source window disappeared");
            (window.sx, window.sy, window.xpixel, window.ypixel)
        });
        let window_key = core
            .windows()
            .create_window(width, height, xpixel, ypixel);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("source pane disappeared")
                .window = Some(window_key);
        });
        window_add_ref(core, window_key, b"cmd_break_pane_exec");
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("source pane disappeared");
            pane.flags
                .insert(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
            let window = registry
                .window_mut(window_key)
                .expect("new window disappeared");
            window
                .panes
                .insert(0, pane_key);
            window
                .z_order
                .insert(0, pane_key);
            window.set_active(Some(pane_key));
            window.latest = target_client;
            if let Some(name) = name {
                window.name = clean_name(name, false).expect("validated window name must be cleanable");
                window
                    .options
                    .set_number(b"automatic-rename", 0);
            }
        });
        if name.is_none() {
            let default_name = default_window_name(core, window_key);
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("new window disappeared")
                    .name = default_name;
            });
        }
        window_set_fill_cells(core, window_key);
        let attach_index = match index {
            Some(index) => index,
            None => {
                (-1 - core
                    .options(OptionOwner::Session(destination_session))
                    .number(b"base-index")) as i32
            }
        };
        let link = core
            .sessions()
            .attach(destination_session, window_key, attach_index)
            .expect("validated destination index must accept the new window");
        layout_init(core, window_key, pane_key);

        // Option reads have no callbacks, so the palette can be moved out while preserving application overrides.
        let mut palette = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("source pane disappeared");
            pane.flags
                .insert(PaneFlags::CHANGED);
            mem::take(&mut pane.palette)
        });
        palette.update_from_options(core, OptionOwner::Pane(pane_key));
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("source pane disappeared")
                .palette = palette;
        });
        window_remove_ref(core, window_key, b"cmd_break_pane_exec");
        Events::new(core).fire(Notification::WindowCreated(NotificationData::for_window(core, window_key)));
        let destination_index = core.with_registry(|registry| {
            registry
                .winlink(link)
                .expect("destination link disappeared")
                .idx
        });
        window_fire_pane_moved(core, pane_key, source_window, old_index, window_key, destination_index);
        if !detached {
            let destination_index = core.with_registry(|registry| {
                registry
                    .winlink(link)
                    .expect("destination link disappeared")
                    .idx
            });
            core.sessions()
                .select(destination_session, destination_index);
            current.fill_from_session(core, destination_session, FindFlags::empty());
            ctx.set_current_target(current);
        }
        actions.redraw_session(source_session);
        if source_session != destination_session {
            actions.redraw_session(destination_session);
        }
        actions.status_session_group(source_session);
        if source_session != destination_session {
            actions.status_session_group(destination_session);
        }
        link
    };
    if arguments.flag_count(b'P') != 0 {
        let template = arguments
            .get(b'F')
            .map_or(BREAK_PANE_TEMPLATE.to_bytes(), AsRef::as_ref);
        let expanded = FormatTree::expand_single(
            core,
            ctx.item_id(),
            template,
            target_client,
            Some(destination_session),
            Some(destination_link),
            Some(pane_key),
        );
        ctx.print_data(&expanded);
    }
    Ok(CmdFlow::Normal)
}
