use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::command::arguments::parse_number;
pub use crate::command::cmd_find::FindState;
use crate::error::{CommandError, Error, MuxError, NumberArgument, NumberRefusal};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::{
    layout_assign_pane, layout_close_pane, layout_fix_panes, layout_get_tiled_cell, layout_insert_tile,
};
use crate::mux::resize::WindowResizes;
use crate::mux::spawn::SpawnFlags;
use crate::mux::window::WindowRegistryMut;
use crate::mux::window::{PaneFlags, WindowFlags, window_fire_pane_moved};
use crate::terminal::tty_keys::MouseEvent;
use bstr::BString;
use std::{mem, ptr};

use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::command::target_finder::TargetFinder;
use crate::config::options::{OptionOwner, number as option_number};

pub use crate::mux::window::PaneBorderLines;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_JOIN_PANE_ENTRY: CommandEntry = CommandEntry {
    name: c"join-pane",
    alias: Some(c"joinp"),
    args: ArgumentParseSpec {
        template: c"bdfhvp:l:s:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhv] [-l size] [-s src-pane] [-t dst-pane]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_join_pane_exec,
};
pub static CMD_MOVE_PANE_ENTRY: CommandEntry = CommandEntry {
    name: c"move-pane",
    alias: Some(c"movep"),
    args: ArgumentParseSpec {
        template: c"bdD::fhMvl:L::P:R::s:t:U::X:Y:z:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-bdfhMv] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-X x-position] [-Y y-position] [-z z-index]",
    source: CommandTargetSpec {
        flag: Some(b's'),
        r#type: TargetKind::Pane,
        flags: FindFlags::DEFAULT_MARKED,
    },
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_join_pane_exec,
};
fn cmd_join_pane_place(ctx: &CmdCtx<'_, '_>, position: &[u8]) -> CmdResult {
    let core = ctx.core();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("floating target window key");
    let pane_key = target
        .pane_key()
        .expect("floating target pane key");
    let (cell, geometry, width, height) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("floating target pane disappeared");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        let window = registry
            .window(window_key)
            .expect("floating target window disappeared");
        (
            cell,
            window
                .layout()
                .geometry(cell),
            window
                .size()
                .width as i32,
            window
                .size()
                .height as i32,
        )
    });
    let pane_width = geometry.sx as i32;
    let pane_height = geometry.sy as i32;
    let border = i32::from(
        core.panes()
            .pane_border_lines(pane_key)
            != PaneBorderLines::PANE_LINES_NONE,
    );
    let (xoff, yoff) = match position {
        b"top-left" => (border, border),
        b"top-centre" | b"top-center" => ((width - pane_width) / 2, border),
        b"top-right" => (width - pane_width - border, border),
        b"centre-left" | b"center-left" => (border, (height - pane_height) / 2),
        b"centre" | b"center" => ((width - pane_width) / 2, (height - pane_height) / 2),
        b"centre-right" | b"center-right" => (width - pane_width - border, (height - pane_height) / 2),
        b"bottom-left" => (border, height - pane_height - border),
        b"bottom-centre" | b"bottom-center" => ((width - pane_width) / 2, height - pane_height - border),
        b"bottom-right" => (width - pane_width - border, height - pane_height - border),
        b"top-left-centre" | b"top-left-center" => (width / 4 - pane_width / 2, height / 4 - pane_height / 2),
        b"top-right-centre" | b"top-right-center" => {
            (3 * width / 4 - pane_width / 2, height / 4 - pane_height / 2)
        }
        b"bottom-left-centre" | b"bottom-left-center" => {
            (width / 4 - pane_width / 2, 3 * height / 4 - pane_height / 2)
        }
        b"bottom-right-centre" | b"bottom-right-center" => {
            (3 * width / 4 - pane_width / 2, 3 * height / 4 - pane_height / 2)
        }
        _ if cmd_join_pane_position_z_order(ctx, position) => (geometry.xoff, geometry.yoff),
        _ => {
            let error = Error::from(CommandError::ArgumentsPositionUnknown {
                position: BString::from(position),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    if xoff != geometry.xoff || yoff != geometry.yoff {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("floating target window disappeared");
            window
                .layout_mut()
                .set_xoff(cell, xoff);
            window
                .layout_mut()
                .set_yoff(cell, yoff);
        });
        layout_fix_panes(core, window_key, None);
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("floating target window disappeared")
            .bump_redraw_scene_generation();
    });
    cmd_join_pane_notify_layout(ctx, target);
    ServerActions::new(core).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}

fn cmd_join_pane_notify_layout(ctx: &CmdCtx<'_, '_>, target: &FindState) {
    let core = ctx.core();
    let window = target
        .window_key()
        .expect("layout target window key");
    let mut event_target = FindState::default();
    event_target.fill_from_window(core, window, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &event_target);
    payload.set_window_key(core, b"window", window);
    Events::new(core).fire(Notification::WindowLayoutChanged(payload));
}
fn cmd_join_pane_position_z_order(ctx: &CmdCtx<'_, '_>, position: &[u8]) -> bool {
    let forward = match position {
        b"front" | b"back" => None,
        b"forward" | b"forward-loop" => Some(false),
        b"backward" | b"backward-loop" => Some(true),
        _ => return false,
    };
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("floating target window key");
    let pane_key = target
        .pane_key()
        .expect("floating target pane key");
    let index = ctx
        .core()
        .with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("floating target window disappeared");
            let neighbor =
                forward.and_then(|forward| window.ordered_pane_neighbor(window.z_order(), pane_key, forward))?;
            let pane = registry
                .pane(neighbor)
                .expect("z-order neighbor disappeared");
            if forward == Some(true)
                && !pane
                    .layout_cell()
                    .is_some_and(|cell| {
                        window
                            .layout()
                            .is_floating(cell)
                    })
            {
                return None;
            }
            window
                .z_order()
                .iter()
                .position(|&key| key == neighbor)
        });
    ctx.core()
        .with_registry_mut(|registry| {
            if let Some(index) = index {
                registry
                    .window_mut(window_key)
                    .expect("floating target window disappeared")
                    .move_pane_in_z_order(pane_key, index);
            } else if position == b"back" || position == b"forward-loop" {
                WindowRegistryMut::new(registry).move_floating_pane_back(window_key, pane_key);
            } else if position == b"front" || position == b"backward-loop" {
                registry
                    .window_mut(window_key)
                    .expect("floating target window disappeared")
                    .move_pane_in_z_order(pane_key, 0);
            }
        });
    true
}
fn cmd_join_pane_move(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    let core = ctx.core();
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("move target pane key");
    let window_key = ctx
        .target()
        .window_key()
        .expect("move target window key");
    let (cell, geometry, size) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("move target pane is live");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        let window = registry
            .window(window_key)
            .expect("move target window is live");
        (
            cell,
            window
                .layout()
                .geometry(cell),
            window.size(),
        )
    });
    let mut xoff = geometry.xoff;
    let mut yoff = geometry.yoff;
    // This path is entered only for a floating pane, whose own border option applies.
    let lines =
        PaneBorderLines::from_option(option_number(core, OptionOwner::Pane(pane_key), b"pane-border-lines"));
    let position_error = |refusal: NumberRefusal| {
        let error = Error::from(CommandError::ArgumentsNumber {
            argument: NumberArgument::Position,
            refusal,
        });
        ctx.report(&error);
        error
    };
    if arguments.flag_count(b'X') != 0 {
        xoff = arguments
            .percentage_and_expand(
                ctx.core(),
                ctx.item_id(),
                b'X',
                -(size.width as i32) as i64,
                size.width as i64,
                size.width as i64,
            )
            .map_err(position_error)? as i32;
        if lines != PaneBorderLines::PANE_LINES_NONE {
            xoff += 1;
        }
    }
    if arguments.flag_count(b'Y') != 0 {
        yoff = arguments
            .percentage_and_expand(
                ctx.core(),
                ctx.item_id(),
                b'Y',
                -(size.height as i32) as i64,
                size.height as i64,
                size.height as i64,
            )
            .map_err(position_error)? as i32;
        if lines != PaneBorderLines::PANE_LINES_NONE {
            yoff += 1;
        }
    }
    for flag in *b"UDLR" {
        if arguments.flag_count(flag) == 0 {
            continue;
        }
        let value = arguments
            .get(flag)
            .map_or(&b"1"[..], AsRef::as_ref);
        let adjust = parse_number(value, i32::MIN.into(), i32::MAX.into()).map_err(|refusal| {
            let error = Error::from(CommandError::ArgumentsNumber {
                argument: NumberArgument::Offset,
                refusal,
            });
            ctx.report(&error);
            error
        })? as i32;
        if flag == b'U' {
            yoff -= adjust;
        } else if flag == b'D' {
            yoff += adjust;
        } else if flag == b'L' {
            xoff -= adjust;
        } else {
            xoff += adjust;
        }
    }
    if xoff != geometry.xoff || yoff != geometry.yoff {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("move target window is live");
            window
                .layout_mut()
                .set_xoff(cell, xoff);
            window
                .layout_mut()
                .set_yoff(cell, yoff);
        });
        layout_fix_panes(core, window_key, None);
        Events::new(ctx.core())
            .fire(Notification::WindowLayoutChanged(NotificationData::for_window(ctx.core(), window_key)));
        ServerActions::new(core).redraw_window(window_key);
    }
    Ok(CmdFlow::Normal)
}
fn cmd_join_pane_mouse_update(ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let core = ctx.core();
    let mouse = ctx
        .state()
        .mouse_event();
    let Some(client) = ctx.client_key() else {
        return Ok(CmdFlow::Normal);
    };
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(&mouse));
    let Some((pane, session, winlink)) = target else {
        return Ok(CmdFlow::Normal);
    };
    let window = core.with_registry(|registry| {
        let client = registry.client(client)?;
        if client.session_key() != Some(session) {
            return None;
        }
        let window_key = registry
            .winlink(winlink)?
            .window_key()?;
        let window = registry.window(window_key)?;
        registry
            .pane(pane)?
            .is_floating(window.layout())
            .then_some(window_key)
    });
    let Some(window) = window else {
        return Ok(CmdFlow::Normal);
    };
    core.windows()
        .redraw_active_switch(window, pane);
    core.windows()
        .set_active_pane(window, pane, true);
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client)
            .expect("drag client is live")
            .tty_mut()
            .set_drag_update(Some(cmd_join_pane_mouse_move));
    });
    cmd_join_pane_mouse_move(core, client, &mouse);
    Ok(CmdFlow::Normal)
}
fn cmd_join_pane_mouse_move(core: &CoreState, client: crate::mux::model::ClientKey, mouse: &MouseEvent) {
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(mouse));
    let Some((pane, _, winlink)) = target else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is live")
                .tty_mut()
                .set_drag_update(None);
        });
        return;
    };
    // Terminal reports can span u32; C adds the viewport offset before casting to int.
    let x = mouse
        .x
        .wrapping_add(mouse.offset_x) as i32;
    let last_x = mouse
        .last_x
        .wrapping_add(mouse.offset_x) as i32;
    let mut y = mouse
        .y
        .wrapping_add(mouse.offset_y) as i32;
    let mut last_y = mouse
        .last_y
        .wrapping_add(mouse.offset_y) as i32;
    for row in [&mut y, &mut last_y] {
        if mouse.status_at == Some(0) && *row >= mouse.status_lines as i32 {
            *row -= mouse.status_lines as i32;
        } else if let Some(status_at) = mouse.bottom_status_row()
            && *row >= status_at as i32
        {
            *row = status_at as i32 - 1;
        }
    }
    if x == last_x && y == last_y {
        return;
    }
    let window = core.with_registry_mut(|registry| {
        let window_key = registry
            .winlink(winlink)
            .expect("mouse link is live")
            .window_key()
            .expect("mouse link has a window");
        let cell = registry
            .pane(pane)
            .expect("mouse pane is live")
            .layout_cell()
            .expect("pane must have a layout cell");
        let window = registry
            .window_mut(window_key)
            .expect("mouse window is live");
        let geometry = window
            .layout()
            .geometry(cell);
        window
            .layout_mut()
            .set_xoff(cell, geometry.xoff + (x - last_x));
        window
            .layout_mut()
            .set_yoff(cell, geometry.yoff + (y - last_y));
        window_key
    });
    layout_fix_panes(core, window, None);
    ServerActions::new(core).redraw_window(window);
    ServerActions::new(core).redraw_window_borders(window);
}
fn cmd_join_pane_zindex(ctx: &CmdCtx<'_, '_>, value: &[u8]) -> CmdResult {
    let z = match parse_number(value, 0, u32::MAX.into()) {
        Ok(index) => index as u32,
        Err(refusal) => {
            let error = Error::from(CommandError::ArgumentsNumber {
                argument: NumberArgument::ZIndex,
                refusal,
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    let window_key = ctx
        .target()
        .window_key()
        .expect("floating target window key");
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("floating target pane key");
    let index = ctx
        .core()
        .with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("floating target window disappeared");
            let mut index = 0;
            for key in window.z_order_keys() {
                if index == z {
                    break;
                }
                if key == pane_key {
                    continue;
                }
                let pane = registry
                    .pane(key)
                    .expect("z-order pane disappeared");
                if !pane
                    .layout_cell()
                    .is_some_and(|cell| {
                        window
                            .layout()
                            .is_floating(cell)
                    })
                {
                    break;
                }
                index += 1;
            }
            index as usize
        });
    ctx.core()
        .with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("floating target window disappeared")
                .move_pane_in_z_order(pane_key, index)
        });
    ctx.core()
        .with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("floating target window disappeared")
                .bump_redraw_scene_generation();
        });
    cmd_join_pane_notify_layout(ctx, ctx.target());
    ServerActions::new(ctx.core()).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}
fn cmd_join_pane_tile(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    let core = ctx.core();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("tile window key");
    let pane_key = target
        .pane_key()
        .expect("tile pane key");
    let (cell, floating, zoomed, geometry) = core.with_registry(|registry| {
        let window = target
            .window_in(registry)
            .expect("tile window disappeared");
        let pane = target
            .pane_in(registry)
            .expect("tile pane disappeared");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        (
            cell,
            pane.is_floating(window.layout()),
            window
                .flags()
                .contains(WindowFlags::ZOOMED),
            window
                .layout()
                .geometry(cell),
        )
    });
    if !floating {
        let error = Error::from(MuxError::PaneNotFloating);
        ctx.report(&error);
        return Err(error);
    }
    if zoomed {
        let error = Error::from(MuxError::LayoutTileZoomed);
        ctx.report(&error);
        return Err(error);
    }
    core.with_registry_mut(|registry| {
        registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared")
            .layout_mut()
            .set_floating_geometry(cell, geometry);
    });
    if !layout_insert_tile(core, window_key, cell) {
        let error = Error::from(MuxError::LayoutNoSpace);
        ctx.report(&error);
        return Err(error);
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        window
            .layout_mut()
            .set_floating(cell, false);
        let back = window
            .z_order()
            .len()
            - 1;
        window.move_pane_in_z_order(pane_key, back);
    });
    if arguments.flag_count(b'd') == 0 {
        core.windows()
            .set_active_pane(window_key, pane_key, true);
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        window.fix_layout_offsets();
    });
    layout_fix_panes(core, window_key, None);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        window.bump_redraw_scene_generation();
    });
    Events::new(core).fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
    ServerActions::new(core).redraw_window(window_key);
    Ok(CmdFlow::Normal)
}
fn cmd_join_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let mut current = ctx.current_target();
    let target = *ctx.target();
    let source = *ctx.source();
    let destination_window = target
        .window_key()
        .expect("destination window key");
    let destination_pane = target
        .pane_key()
        .expect("destination pane key");
    let destination_index = core.with_registry(|registry| {
        target
            .winlink_in(registry)
            .expect("destination winlink disappeared")
            .index()
    });
    let actions = ServerActions::new(core);
    if ptr::eq(command.entry(), &CMD_MOVE_PANE_ENTRY) {
        if arguments.flag_count(b'M') != 0 {
            return cmd_join_pane_mouse_update(ctx);
        }
        if arguments.flag_count(b'P') != 0
            || arguments.flag_count(b'z') != 0
            || arguments.flag_count(b'X') != 0
            || arguments.flag_count(b'Y') != 0
            || arguments.flag_count(b'U') != 0
            || arguments.flag_count(b'D') != 0
            || arguments.flag_count(b'L') != 0
            || arguments.flag_count(b'R') != 0
        {
            let floating = core.with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("destination pane disappeared");
                let window = target
                    .window_in(registry)
                    .expect("destination window disappeared");
                pane.is_floating(window.layout())
            });
            if !floating {
                let error = Error::from(MuxError::PaneNotFloating);
                ctx.report(&error);
                return Err(error);
            }
            actions.unzoom_window(destination_window);
            if let Some(position) = arguments.get(b'P') {
                return cmd_join_pane_place(ctx, position);
            }
            if let Some(index) = arguments.get(b'z') {
                return cmd_join_pane_zindex(ctx, index);
            }
            return cmd_join_pane_move(ctx, arguments);
        }
    }
    let source_window = source
        .window_key()
        .expect("source window key");
    let source_pane = source
        .pane_key()
        .expect("source pane key");
    let modal = core.with_registry(|registry| {
        let source_window = source
            .window_in(registry)
            .expect("source window disappeared");
        let destination_window = target
            .window_in(registry)
            .expect("destination window disappeared");
        source_window.modal_key() == Some(source_pane)
            || destination_window.modal_key() == Some(destination_pane)
    });
    if modal {
        let error = Error::from(MuxError::PaneModal);
        ctx.report(&error);
        return Err(error);
    }
    actions.unzoom_window(destination_window);
    actions.unzoom_window(source_window);
    if source_pane == destination_pane {
        let floating = core.with_registry(|registry| {
            let pane = source
                .pane_in(registry)
                .expect("source pane disappeared");
            let window = source
                .window_in(registry)
                .expect("source window disappeared");
            pane.is_floating(window.layout())
        });
        if floating {
            return cmd_join_pane_tile(ctx, arguments);
        }
        let error = Error::from(MuxError::PaneSameTarget);
        ctx.report(&error);
        return Err(error);
    }

    let mut flags = SpawnFlags::empty();
    if arguments.flag_count(b'h') != 0 {
        flags.insert(SpawnFlags::HORIZONTAL);
    }
    if arguments.flag_count(b'b') != 0 {
        flags.insert(SpawnFlags::BEFORE);
    }
    if arguments.flag_count(b'f') != 0 {
        flags.insert(SpawnFlags::FULLSIZE);
    }
    let layout_cell =
        match layout_get_tiled_cell(core, ctx.item_id(), arguments, destination_window, destination_pane, flags)
        {
            Ok(cell) => cell,
            Err(cause) => {
                let error = Error::from(CommandError::ArgumentsSizeOrPosition {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        };
    layout_close_pane(core, source_pane);
    let source_id = core.with_registry(|registry| {
        source
            .pane_in(registry)
            .expect("source pane disappeared")
            .id()
    });
    ServerActions::new(core).remove_pane(source_id);
    let (previous_key, next_key) = core.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("source window disappeared");
        (
            window.ordered_pane_neighbor(window.panes(), source_pane, false),
            window.ordered_pane_neighbor(window.panes(), source_pane, true),
        )
    });
    core.windows()
        .lose_pane(source_window, source_pane, previous_key, next_key);

    // Remove first so a same-window move finds its target in the remaining order.
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(source_window)
            .expect("source window disappeared");
        window.remove_pane_order(source_pane);
        let pane = registry
            .pane_mut(source_pane)
            .expect("source pane disappeared");
        pane.move_to_window(destination_window);
        pane.insert_flags(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
        let window = registry
            .window_storage_mut(destination_window)
            .expect("destination window disappeared");
        let pane_index = window
            .panes()
            .iter()
            .position(|&key| key == destination_pane)
            .expect("target pane missing");
        let z_index = window
            .z_order()
            .iter()
            .position(|&key| key == destination_pane)
            .expect("target z entry missing");
        let offset = usize::from(!flags.contains(SpawnFlags::BEFORE));
        window.insert_pane_at(pane_index + offset, z_index + offset, source_pane);
    });
    layout_assign_pane(core, destination_window, layout_cell, source_pane, false);

    // The option read has no callbacks; keep application overrides while reloading inherited pane colours.
    let mut palette = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(source_pane)
            .expect("source pane disappeared");
        mem::take(pane.colour_palette_mut())
    });
    palette.update_from_options(core, OptionOwner::Pane(source_pane));
    core.with_registry_mut(|registry| {
        *registry
            .pane_mut(source_pane)
            .expect("source pane disappeared")
            .colour_palette_mut() = palette;
    });
    WindowResizes::new(core).recalculate_all(false);
    actions.redraw_window(source_window);
    actions.redraw_window(destination_window);
    let destination_session = target
        .session_key()
        .expect("destination session key");
    if arguments.flag_count(b'd') == 0 {
        core.windows()
            .set_active_pane(destination_window, source_pane, true);
        core.sessions()
            .select(destination_session, destination_index);
        current.fill_from_session(core, destination_session, FindFlags::empty());
        ctx.set_current_target(current);
        actions.redraw_session(destination_session);
    } else {
        actions.status_session(destination_session);
    }
    let source_index = core.with_registry(|registry| {
        source
            .winlink_in(registry)
            .expect("source winlink disappeared")
            .index()
    });
    window_fire_pane_moved(
        core,
        source_pane,
        source_window,
        source_index,
        destination_window,
        destination_index,
    );
    let source_empty = core.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("source window disappeared");
        window.count_panes(registry, true) == 0
    });
    if source_empty {
        actions.kill_window(source_window, true);
    } else {
        Events::new(core)
            .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, source_window)));
    }
    Events::new(core)
        .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, destination_window)));
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    mod command_errors {
        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::app::server_actions::ServerActions;
        use crate::command::arguments::ArgValue;
        use crate::command::cmd::CmdList;
        use crate::command::cmd::test_support::parse_command;
        use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};
        use crate::command::command_queues::CommandQueues;
        use crate::command::parser::CmdParseFlags;
        use crate::geometry::Size;
        use crate::mux::model::{PaneKey, WindowKey};
        use crate::mux::spawn::SpawnFlags;

        type Report<'a> = (&'a [&'a [u8]], Option<&'a [u8]>);

        /// A linked single-pane window; argv keeps invalid UTF-8 intact through the real command queue.
        fn check_reports(cases: &[Report<'_>], prepare: impl FnOnce(&CoreState, WindowKey, PaneKey)) {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                let window = crate::command::test_support::window(
                    &core,
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let pane = core
                    .panes()
                    .add(window, None, 0, SpawnFlags::empty());
                crate::mux::layout::layout_init(&core, window, pane);
                let session = crate::app::server_client::test_support::session(&core, b"panes");
                let link = core.with_registry_mut(|registry| {
                    let link = registry
                        .winlinks_mut()
                        .add_winlink(session, 0)
                        .unwrap();
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                    link
                });
                core.windows()
                    .set_link_window(link, window);
                prepare(&core, window, pane);
                for &(words, expected) in cases {
                    let mut values = vec![
                        ArgValue::String(words[0].into()),
                        ArgValue::String(b"-t".into()),
                        ArgValue::String(b"panes:0".into()),
                    ];
                    values.extend(
                        words[1..]
                            .iter()
                            .map(|word| ArgValue::String((*word).into())),
                    );
                    let command = parse_command(&mut values, None, 0, CmdParseFlags::empty())
                        .unwrap_or_else(|_| panic!("invalid command fixture: {words:?}"));
                    let mut list = CmdList::new(&core);
                    list.append(command);
                    CommandQueues::new(&core).append(None, cmdq_get_command(std::rc::Rc::new(list), None));
                    let before = ServerActions::new(&core)
                        .messages_newest_first()
                        .len();

                    // When
                    cmdq_next(None, &mut driver.io_context());

                    // Then
                    let messages = ServerActions::new(&core).messages_newest_first();
                    assert_eq!(messages.len(), before + 1 + usize::from(expected.is_some()), "{words:?}");
                    if let Some(expected) = expected {
                        assert_eq!(
                            messages[0]
                                .text
                                .as_slice(),
                            [b"message: ".as_slice(), expected].concat(),
                            "{words:?}"
                        );
                    }
                    let command_message = &messages[usize::from(expected.is_some())].text;
                    assert!(command_message.starts_with(b"command: "), "{words:?}");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given tiled panes, when invalid commands run, then each refusal is reported once with its exact bytes.
        #[test]
        fn tiled_refusals_report_once() {
            // Given
            let cases: &[Report<'_>] = &[
                (&[b"join-pane", b"-s", b"panes:0"], Some(b"source and target panes must be different")),
                (&[b"move-pane", b"-P", b"centre"], Some(b"pane is not floating")),
                (&[b"new-pane", b"-L", b"-O"], Some(b"modal pane must be floating")),
                (&[b"split-window", b"-E", b"echo"], Some(b"command cannot be given for empty pane")),
                (&[b"kill-pane", b"-f", b"1"], Some(b"-f only valid with -a")),
                (&[b"list-panes", b"-O", b"unknown"], Some(b"invalid sort order")),
                (&[b"select-pane", b"-l"], Some(b"no last pane")),
                (&[b"break-pane", b"-n", b"bad.name-\xff"], Some(b"invalid window name: bad.name-\xff")),
                (&[b"capture-pane", b"-a"], Some(b"no alternate screen")),
            ];
            // When / Then
            check_reports(cases, |_, _, _| {});
        }

        /// Given floating panes, when position or directional swapping is invalid, then raw arguments and direction survive.
        #[test]
        fn floating_refusals_keep_arguments() {
            // Given
            let cases: &[Report<'_>] = &[
                (&[b"move-pane", b"-P", b"unknown-\xff"], Some(b"unknown position: unknown-\xff")),
                (&[b"swap-pane", b"-D"], Some(b"cannot swap down on floating pane")),
                (&[b"swap-pane", b"-U"], Some(b"cannot swap up on floating pane")),
                (&[b"break-pane", b"-W"], Some(b"pane is already floating")),
            ];
            // When / Then
            check_reports(cases, |core, window, pane| {
                core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    let cell = pane
                        .layout_cell()
                        .unwrap();
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    window
                        .layout_mut()
                        .set_floating(cell, true);
                });
            });
        }

        /// Given a modal pane, when it is moved, broken or swapped, then the modal guard wins over later validation.
        #[test]
        fn modal_refusals_take_precedence() {
            // Given
            let cases: &[Report<'_>] = &[
                (&[b"join-pane", b"-s", b"panes:0"], Some(b"pane is modal")),
                (&[b"break-pane", b"-n", b"bad.name"], Some(b"pane is modal")),
                (&[b"swap-pane", b"-D"], Some(b"pane is modal")),
                (&[b"new-pane", b"-O"], Some(b"window already has a modal pane")),
            ];
            // When / Then
            check_reports(cases, |core, window, pane| {
                core.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .begin_modal(pane);
                });
            });
        }

        /// Given no alternate screen, when quiet capture runs, then it succeeds without reporting the missing screen.
        #[test]
        fn quiet_capture_stays_silent() {
            // Given / When / Then
            check_reports(&[(&[b"capture-pane", b"-a", b"-q"], None)], |_, _, _| {});
        }

        /// Given an exited pane, when pipe-pane runs, then the exit guard reports before preparing a pipe.
        #[test]
        fn exited_pipe_is_refused() {
            // Given / When / Then
            check_reports(&[(&[b"pipe-pane", b"cat"], Some(b"target pane has exited"))], |core, _, pane| {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .record_exit_status(0);
                });
            });
        }
    }
}
