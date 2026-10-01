use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::server_client_remove_pane;
use crate::command::arguments::parse_number;
pub use crate::command::cmd_find::FindState;
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::{
    layout_assign_pane, layout_close_pane, layout_fix_offsets, layout_fix_panes, layout_get_tiled_cell,
    layout_insert_tile,
};
use crate::mux::resize::recalculate_sizes;
use crate::mux::window::WindowRegistryMut;
use crate::mux::window::{
    PaneFlags, window_fire_pane_moved, window_lost_pane, window_redraw_active_switch, window_set_active_pane,
};
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::screen_redraw::redraw_invalidate_scene;
use std::{mem, ptr};

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_mouse_pane};
use crate::command::cmd_queue::CmdCtx;
use crate::config::options::{OptionOwner, number as option_number};
use crate::geometry::Size;

pub use crate::mux::window::PaneBorderLines;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub const WINDOW_ZOOMED: i32 = 0x8;
pub const SPAWN_BEFORE: i32 = 0x8;
pub const SPAWN_FULLSIZE: i32 = 0x20;
pub const SPAWN_HORIZONTAL: i32 = 0x200;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_join_pane_entry: CommandEntry = CommandEntry {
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
pub static cmd_move_pane_entry: CommandEntry = CommandEntry {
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
                .layout
                .geometry(cell),
            window.sx as i32,
            window.sy as i32,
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
            ctx.error_fmt(|message| {
                message.bytes(b"unknown position: ");
                message.bytes(position);
            });
            return Err(CmdError);
        }
    };
    if xoff != geometry.xoff || yoff != geometry.yoff {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("floating target window disappeared");
            window
                .layout
                .set_xoff(cell, xoff);
            window
                .layout
                .set_yoff(cell, yoff);
        });
        layout_fix_panes(core, window_key, None);
    }
    core.with_registry_mut(|registry| {
        redraw_invalidate_scene(
            registry
                .window_mut(window_key)
                .expect("floating target window disappeared"),
        );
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
                forward.and_then(|forward| window.ordered_pane_neighbor(&window.z_order, pane_key, forward))?;
            let pane = registry
                .pane(neighbor)
                .expect("z-order neighbor disappeared");
            if forward == Some(true)
                && !pane
                    .layout_cell()
                    .is_some_and(|cell| {
                        window
                            .layout
                            .is_floating(cell)
                    })
            {
                return None;
            }
            window
                .z_order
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
                .layout
                .geometry(cell),
            Size {
                width: window.sx,
                height: window.sy,
            },
        )
    });
    let mut xoff = geometry.xoff;
    let mut yoff = geometry.yoff;
    // This path is entered only for a floating pane, whose own border option applies.
    let lines = PaneBorderLines(option_number(core, OptionOwner::Pane(pane_key), b"pane-border-lines") as u32);
    let position_error = |error: &bstr::BStr| {
        ctx.error_fmt(|message| {
            message.bytes(b"position ");
            message.bytes(error);
        });
        CmdError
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
        if lines.0 != PaneBorderLines::PANE_LINES_NONE.0 {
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
        if lines.0 != PaneBorderLines::PANE_LINES_NONE.0 {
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
        let adjust = parse_number(value, i32::MIN.into(), i32::MAX.into()).map_err(|error| {
            ctx.error_fmt(|message| {
                message.bytes(b"offset ");
                message.bytes(error);
            });
            CmdError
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
                .layout
                .set_xoff(cell, xoff);
            window
                .layout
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
    let Some((pane, session, winlink)) = cmd_mouse_pane(core, &mouse) else {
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
            .is_floating(&window.layout)
            .then_some(window_key)
    });
    let Some(window) = window else {
        return Ok(CmdFlow::Normal);
    };
    window_redraw_active_switch(core, window, pane);
    window_set_active_pane(core, window, pane, true);
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client)
            .expect("drag client is live")
            .tty
            .mouse_drag_update = Some(cmd_join_pane_mouse_move);
    });
    cmd_join_pane_mouse_move(core, client, &mouse);
    Ok(CmdFlow::Normal)
}
fn cmd_join_pane_mouse_move(core: &CoreState, client: crate::mux::model::ClientKey, mouse: &MouseEvent) {
    let Some((pane, _, winlink)) = cmd_mouse_pane(core, mouse) else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is live")
                .tty
                .mouse_drag_update = None;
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
        if mouse.status_at == 0 && *row >= mouse.status_lines as i32 {
            *row -= mouse.status_lines as i32;
        } else if mouse.status_at > 0 && *row >= mouse.status_at {
            *row = mouse.status_at - 1;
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
            .layout
            .geometry(cell);
        window
            .layout
            .set_xoff(cell, geometry.xoff + (x - last_x));
        window
            .layout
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
        Err(error) => {
            ctx.error_fmt(|message| {
                message.bytes(b"z-index ");
                message.bytes(error);
            });
            return Err(CmdError);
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
                            .layout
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
            redraw_invalidate_scene(
                registry
                    .window_mut(window_key)
                    .expect("floating target window disappeared"),
            );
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
            pane.is_floating(&window.layout),
            window.flags & WINDOW_ZOOMED != 0,
            window
                .layout
                .geometry(cell),
        )
    });
    if !floating {
        ctx.error_fmt(|message| message.bytes(b"pane is not floating"));
        return Err(CmdError);
    }
    if zoomed {
        ctx.error_fmt(|message| message.bytes(b"can't tile a pane while window is zoomed"));
        return Err(CmdError);
    }
    core.with_registry_mut(|registry| {
        registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared")
            .layout
            .set_floating_geometry(cell, geometry);
    });
    if !layout_insert_tile(core, window_key, cell) {
        ctx.error_fmt(|message| message.bytes(b"no space for a new pane"));
        return Err(CmdError);
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        window
            .layout
            .set_floating(cell, false);
        let back = window
            .z_order
            .len()
            - 1;
        window.move_pane_in_z_order(pane_key, back);
    });
    if arguments.flag_count(b'd') == 0 {
        window_set_active_pane(core, window_key, pane_key, true);
    }
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        layout_fix_offsets(window);
    });
    layout_fix_panes(core, window_key, None);
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        redraw_invalidate_scene(window);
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
            .idx
    });
    let actions = ServerActions::new(core);
    if ptr::eq(command.entry(), &cmd_move_pane_entry) {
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
                pane.is_floating(&window.layout)
            });
            if !floating {
                ctx.error_fmt(|message| message.bytes(b"pane is not floating"));
                return Err(CmdError);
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
        ctx.error_fmt(|message| message.bytes(b"pane is modal"));
        return Err(CmdError);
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
            pane.is_floating(&window.layout)
        });
        if floating {
            return cmd_join_pane_tile(ctx, arguments);
        }
        ctx.error_fmt(|message| message.bytes(b"source and target panes must be different"));
        return Err(CmdError);
    }

    let mut flags = 0;
    if arguments.flag_count(b'h') != 0 {
        flags |= SPAWN_HORIZONTAL;
    }
    if arguments.flag_count(b'b') != 0 {
        flags |= SPAWN_BEFORE;
    }
    if arguments.flag_count(b'f') != 0 {
        flags |= SPAWN_FULLSIZE;
    }
    let layout_cell =
        match layout_get_tiled_cell(core, ctx.item_id(), arguments, destination_window, destination_pane, flags)
        {
            Ok(cell) => cell,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"size or position ");
                    message.bytes(&error);
                });
                return Err(CmdError);
            }
        };
    layout_close_pane(core, source_pane);
    let source_id = core.with_registry(|registry| {
        source
            .pane_in(registry)
            .expect("source pane disappeared")
            .id
    });
    server_client_remove_pane(core, source_id);
    let (previous_key, next_key) = core.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("source window disappeared");
        (
            window.ordered_pane_neighbor(&window.panes, source_pane, false),
            window.ordered_pane_neighbor(&window.panes, source_pane, true),
        )
    });
    window_lost_pane(core, source_window, source_pane, previous_key, next_key);

    // Remove first so a same-window move finds its target in the remaining order.
    core.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(source_window)
            .expect("source window disappeared");
        window
            .panes
            .retain(|&pane| pane != source_pane);
        window
            .z_order
            .retain(|&pane| pane != source_pane);
        let pane = registry
            .pane_mut(source_pane)
            .expect("source pane disappeared");
        pane.window = Some(destination_window);
        pane.flags
            .insert(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED);
        let window = registry
            .window_storage_mut(destination_window)
            .expect("destination window disappeared");
        let pane_index = window
            .panes
            .iter()
            .position(|&key| key == destination_pane)
            .expect("target pane missing");
        let z_index = window
            .z_order
            .iter()
            .position(|&key| key == destination_pane)
            .expect("target z entry missing");
        let offset = usize::from(flags & SPAWN_BEFORE == 0);
        window
            .panes
            .insert(pane_index + offset, source_pane);
        window
            .z_order
            .insert(z_index + offset, source_pane);
    });
    layout_assign_pane(core, destination_window, layout_cell, source_pane, false);

    // The option read has no callbacks; keep application overrides while reloading inherited pane colours.
    let mut palette = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(source_pane)
            .expect("source pane disappeared");
        mem::take(&mut pane.palette)
    });
    palette.update_from_options(core, OptionOwner::Pane(source_pane));
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(source_pane)
            .expect("source pane disappeared")
            .palette = palette;
    });
    recalculate_sizes(core);
    actions.redraw_window(source_window);
    actions.redraw_window(destination_window);
    let destination_session = target
        .session_key()
        .expect("destination session key");
    if arguments.flag_count(b'd') == 0 {
        window_set_active_pane(core, destination_window, source_pane, true);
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
            .idx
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
