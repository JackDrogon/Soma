use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::command::arguments::parse_number;
use crate::events::{Notification, NotificationData};
use crate::terminal::tty_keys::MouseEvent;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_mouse_pane, cmd_mouse_window};
use crate::command::cmd_queue::CmdCtx;
use crate::mux::layout::{
    layout_fix_offsets, layout_fix_panes, layout_resize_floating_pane, layout_resize_floating_pane_to,
    layout_resize_layout, layout_resize_pane, layout_resize_pane_to, layout_search_by_border,
};
use crate::mux::model::{ClientKey, LayoutNodeKey};
use crate::mux::window::{LayoutCellKind, WinLink};
use crate::mux::window::{window_redraw_active_switch, window_set_active_pane, window_unzoom, window_zoom};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub use crate::platform::libc_bindings::{INT_MAX, INT_MIN};
pub const PANE_MINIMUM: i32 = 1 as i32;
pub const PANE_MAXIMUM: i32 = 10000 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_SCROLLBARS_RIGHT: i32 = 0 as i32;
pub const PANE_SCROLLBARS_LEFT: i32 = 1 as i32;
use crate::command::cmd::CmdEntryFlags;
pub static cmd_resize_pane_entry: CommandEntry = CommandEntry {
    name: c"resize-pane",
    alias: Some(c"resizep"),
    args: ArgumentParseSpec {
        template: c"D::L::MR::Tt:U::x:y:Z",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_resize_pane_exec,
};
fn cmd_resize_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    if arguments.flag_count(b'T') != 0 {
        let pane_key = ctx
            .target()
            .pane_key()
            .expect("trim target has a pane");
        ctx.core()
            .with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("trim target is registered");
                if pane
                    .current_mode_id()
                    .is_some()
                {
                    return;
                }
                let cursor_y = pane
                    .base()
                    .cursor_y;
                let grid = pane
                    .base_mut()
                    .grid_mut();
                let adjustment = (grid.height - 1 - cursor_y).min(grid.history_size);
                grid.remove_history(adjustment);
                pane.base_mut()
                    .cursor_y += adjustment;
                pane.flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
            });
        return Ok(CmdFlow::Normal);
    }
    let core = ctx.core();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("resize target has a pane");
    let window_key = target
        .window_key()
        .expect("resize target has a window");
    let mut opposite = false;
    if arguments.flag_count(b'M') != 0 {
        return cmd_resize_pane_mouse_update(ctx);
    }
    if arguments.flag_count(b'Z') != 0 {
        let zoomed = core.with_registry(|registry| {
            registry
                .window(window_key)
                .expect("resize window is registered")
                .flags
                & WINDOW_ZOOMED
                != 0
        });
        if zoomed {
            window_unzoom(core, window_key, true);
        } else {
            window_zoom(core, pane_key);
        }
        ServerActions::new(ctx.core()).redraw_window(
            target
                .window_key()
                .expect("target window key"),
        );
        return Ok(CmdFlow::Normal);
    }
    ServerActions::new(ctx.core()).unzoom_window(
        target
            .window_key()
            .expect("resize target window key"),
    );
    let (layout_cell, floating, window_width, window_height) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("resize pane is registered");
        let window = registry
            .window(window_key)
            .expect("resize window is registered");
        (pane.layout_cell(), pane.is_floating(&window.layout), window.sx, window.sy)
    });
    if arguments.flag_count(b'x') != 0 {
        let width = match arguments.percentage(b'x', 0, PANE_MAXIMUM.into(), window_width.into()) {
            Ok(value) => value as i32,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"width ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        if floating {
            if let Err(error) = layout_resize_floating_pane_to(
                ctx.core(),
                pane_key,
                LayoutCellKind::LAYOUT_LEFTRIGHT,
                width as u32,
            ) {
                ctx.error_fmt(|message| {
                    message.bytes(b"size ");
                    message.bytes(error.message());
                });
                return Err(CmdError);
            }
        } else {
            layout_resize_pane_to(ctx.core(), pane_key, LayoutCellKind::LAYOUT_LEFTRIGHT, width as u32);
        }
    }
    if arguments.flag_count(b'y') != 0 {
        let mut height = match arguments.percentage(b'y', 0, PANE_MAXIMUM.into(), window_height.into()) {
            Ok(value) => value as i32,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"height ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        let status: i32 = core
            .window_pane_status(window_key)
            .into();
        let (pane_y, pane_height) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("resize pane is registered");
            (pane.yoff, pane.sy)
        });
        match status {
            PANE_STATUS_TOP if height != INT_MAX && pane_y == 1 => height += 1,
            PANE_STATUS_BOTTOM
                if height != INT_MAX && pane_y >= 0 && pane_y as u32 + pane_height == window_height - 1 =>
            {
                height += 1;
            }
            _ => {}
        }
        if floating {
            if let Err(error) = layout_resize_floating_pane_to(
                ctx.core(),
                pane_key,
                LayoutCellKind::LAYOUT_TOPBOTTOM,
                height as u32,
            ) {
                ctx.error_fmt(|message| {
                    message.bytes(b"size ");
                    message.bytes(error.message());
                });
                return Err(CmdError);
            }
        } else {
            layout_resize_pane_to(ctx.core(), pane_key, LayoutCellKind::LAYOUT_TOPBOTTOM, height as u32);
        }
    }
    for flag in *b"UDLR" {
        if arguments.flag_count(flag) == 0 {
            continue;
        }
        let argument: &[u8] = match arguments.get(flag) {
            Some(value) => value,
            None => {
                if arguments.count() == 0 {
                    b"1"
                } else {
                    arguments
                        .string(0)
                        .expect("resize adjustment must be text")
                }
            }
        };
        let mut adjustment = match parse_number(argument, INT_MIN.into(), INT_MAX.into()) {
            Ok(value) => value as i32,
            Err(error) => {
                ctx.error_fmt(|message| {
                    message.bytes(b"adjustment ");
                    message.bytes(error);
                });
                return Err(CmdError);
            }
        };
        let kind = if flag == b'L' || flag == b'R' {
            LayoutCellKind::LAYOUT_LEFTRIGHT
        } else {
            LayoutCellKind::LAYOUT_TOPBOTTOM
        };
        if floating {
            if flag == b'L' || flag == b'U' {
                opposite = true;
            }
            if let Err(error) = layout_resize_floating_pane(core, pane_key, kind, adjustment, opposite) {
                ctx.error_fmt(|message| {
                    message.bytes(b"adjustment ");
                    message.bytes(error.message());
                });
                return Err(CmdError);
            }
        } else {
            if flag == b'L' || flag == b'U' {
                adjustment = -adjustment;
            }
            layout_resize_pane(core, pane_key, kind, adjustment, true);
        }
    }
    if let Some(cell) = layout_cell {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("resize window is registered");
            if window
                .layout
                .parent(cell)
                .is_some()
            {
                layout_fix_offsets(window);
            }
        });
    }
    layout_fix_panes(core, window_key, None);
    core.events()
        .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
    ServerActions::new(ctx.core()).redraw_window(
        target
            .window_key()
            .expect("target window key"),
    );
    Ok(CmdFlow::Normal)
}
fn cmd_resize_pane_mouse_update(ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let core = ctx.core();
    let (_, mouse) = ctx.input_event();
    if !mouse.valid {
        return Ok(CmdFlow::Normal);
    }
    let Some(client_key) = ctx.client_key() else {
        return Ok(CmdFlow::Normal);
    };
    let Some((pane_key, session_key, mouse_winlink)) = cmd_mouse_pane(core, &mouse) else {
        return Ok(CmdFlow::Normal);
    };
    let window_key = ctx
        .target()
        .window_key()
        .expect("resize target has a window");
    let matches_session = core.with_registry(|registry| {
        registry
            .client(client_key)
            .expect("resize client is registered")
            .session_key()
            == Some(session_key)
    });
    if !matches_session {
        return Ok(CmdFlow::Normal);
    }
    let floating = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("mouse pane is registered");
        let mouse_window = registry
            .winlink(mouse_winlink)
            .expect("mouse winlink is registered")
            .window_key()
            .expect("mouse winlink has a window");
        let window = registry
            .window(mouse_window)
            .expect("mouse window is registered");
        pane.is_floating(&window.layout)
    });
    let callback = if floating {
        cmd_resize_pane_mouse_resize_move_floating
    } else {
        cmd_resize_pane_mouse_resize_tiled
    };
    if floating {
        window_redraw_active_switch(core, window_key, pane_key);
        window_set_active_pane(core, window_key, pane_key, true);
    }
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("resize client is registered")
            .tty
            .mouse_drag_update = Some(callback);
    });
    callback(core, client_key, &mouse);
    Ok(CmdFlow::Normal)
}
fn cmd_resize_pane_mouse_resize_move_floating(core: &CoreState, client: ClientKey, mouse: &MouseEvent) {
    let Some((pane_key, _, winlink)) = cmd_mouse_pane(core, mouse) else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is registered")
                .tty
                .mouse_drag_update = None;
        });
        return;
    };
    let (window_key, cell, geometry, pane_y, pane_height, left, right) = core.with_registry(|registry| {
        let window_key = registry
            .winlink(winlink)
            .expect("mouse winlink is registered")
            .window_key()
            .expect("mouse winlink has a window");
        let pane = registry
            .pane(pane_key)
            .expect("mouse pane is registered");
        let window = registry
            .window(window_key)
            .expect("mouse window is registered");
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        let mut left = pane.xoff - 1;
        let mut right = pane.xoff + pane.sx as i32;
        if pane.reserves_scrollbar(window, registry) {
            let scrollbar = pane
                .scrollbar_style
                .scrollbar_width()
                + pane
                    .scrollbar_style
                    .scrollbar_pad();
            if window.sb_pos == PANE_SCROLLBARS_LEFT {
                left -= scrollbar;
            } else if window.sb_pos == PANE_SCROLLBARS_RIGHT {
                right += scrollbar;
            }
        }
        (
            window_key,
            cell,
            window
                .layout
                .geometry(cell),
            pane.yoff,
            pane.sy as i32,
            left,
            right,
        )
    });
    // Mouse reports may exceed i32; retain C's unsigned sum before signed drag deltas.
    let mut y = mouse
        .y
        .wrapping_add(mouse.offset_y) as i32;
    let x = mouse
        .x
        .wrapping_add(mouse.offset_x) as i32;
    let mut last_y = mouse
        .last_y
        .wrapping_add(mouse.offset_y) as i32;
    let last_x = mouse
        .last_x
        .wrapping_add(mouse.offset_x) as i32;
    for row in [&mut y, &mut last_y] {
        if mouse.status_at == 0 && *row >= mouse.status_lines as i32 {
            *row -= mouse.status_lines as i32;
        } else if mouse.status_at > 0 && *row >= mouse.status_at {
            *row = mouse.status_at - 1;
        }
    }
    let (width, height, offset_x, offset_y) = if (last_x == left || last_x == left + 1) && last_y == pane_y - 1 {
        (
            (geometry.sx as i32 + (last_x - x)).max(PANE_MINIMUM),
            (geometry.sy as i32 + (last_y - y)).max(PANE_MINIMUM),
            x + 1,
            y + 1,
        )
    } else if (last_x == right + 1 || last_x == right) && last_y == pane_y - 1 {
        (
            (x - geometry.xoff).max(PANE_MINIMUM),
            (geometry.sy as i32 + (last_y - y)).max(PANE_MINIMUM),
            geometry.xoff,
            y + 1,
        )
    } else if (last_x == left || last_x == left + 1) && last_y == pane_y + pane_height {
        ((geometry.sx as i32 + (last_x - x)).max(PANE_MINIMUM), y - geometry.yoff, x + 1, geometry.yoff)
    } else if (last_x == right + 1 || last_x == right) && last_y == pane_y + pane_height {
        ((x - geometry.xoff).max(PANE_MINIMUM), y - geometry.yoff, geometry.xoff, geometry.yoff)
    } else if last_x == right {
        (x - geometry.xoff, geometry.sy as i32, geometry.xoff, geometry.yoff)
    } else if last_x == left {
        (geometry.sx as i32 + (last_x - x), geometry.sy as i32, x + 1, geometry.yoff)
    } else if last_y == pane_y + pane_height {
        (geometry.sx as i32, y - geometry.yoff, geometry.xoff, geometry.yoff)
    } else if last_y == pane_y - 1 {
        (geometry.sx as i32, geometry.sy as i32, geometry.xoff + (x - last_x), y + 1)
    } else {
        return;
    };
    if width < PANE_MINIMUM || height < PANE_MINIMUM {
        return;
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("resized window is registered")
            .layout
            .set_size(cell, width as u32, height as u32, offset_x, offset_y);
    });
    layout_fix_panes(core, window_key, None);
    ServerActions::new(core).redraw_window(window_key);
    ServerActions::new(core).redraw_window_borders(window_key);
}
fn cmd_resize_pane_mouse_resize_tiled(core: &CoreState, client: ClientKey, mouse: &MouseEvent) {
    let Some(window_key) = cmd_mouse_window(core, mouse).and_then(|(winlink, _)| {
        core.with_registry(|registry| {
            registry
                .winlink(winlink)
                .and_then(WinLink::window_key)
        })
    }) else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is registered")
                .tty
                .mouse_drag_update = None;
        });
        return;
    };
    // Wraps like C: mouse reports can be unbounded before the window offset is applied.
    let mut y = mouse
        .y
        .wrapping_add(mouse.offset_y);
    let x = mouse
        .x
        .wrapping_add(mouse.offset_x);
    let mut last_y = mouse
        .last_y
        .wrapping_add(mouse.offset_y);
    let last_x = mouse
        .last_x
        .wrapping_add(mouse.offset_x);
    for row in [&mut y, &mut last_y] {
        if mouse.status_at == 0 && *row >= mouse.status_lines {
            *row -= mouse.status_lines;
        } else if mouse.status_at > 0 && *row >= mouse.status_at as u32 {
            *row = (mouse.status_at - 1) as u32;
        }
    }
    const OFFSETS: [[i32; 2]; 5] = [[0, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
    let cells: smallvec::SmallVec<[LayoutNodeKey; 5]> = core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("mouse window is registered");
        let mut cells = smallvec::SmallVec::new();
        for offset in OFFSETS {
            // Wraps like C: external mouse coordinates may cross either unsigned border.
            let border_x = last_x.wrapping_add_signed(offset[0]);
            let border_y = last_y.wrapping_add_signed(offset[1]);
            let key = match window.layout_root() {
                Some(root) => layout_search_by_border(&window.layout, root, border_x, border_y),
                None => None,
            };
            let Some(cell) = key else {
                continue;
            };
            if !cells.contains(&cell) {
                cells.push(cell);
            }
        }
        cells
    });
    let mut resized = false;
    for cell in cells {
        let kind = core.with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("mouse window is registered");
            let parent = window
                .layout
                .parent(cell)
                .expect("border cell must have a parent");
            window
                .layout
                .kind(parent)
        });
        let adjustment = if y != last_y && kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            super::assign_i32(i64::from(y) - i64::from(last_y))
        } else if x != last_x && kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            super::assign_i32(i64::from(x) - i64::from(last_x))
        } else {
            continue;
        };
        layout_resize_layout(core, window_key, cell, kind, adjustment, false);
        resized = true;
    }
    if resized {
        ServerActions::new(core).redraw_window(window_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::Client;

    mod mouse_targets {
        use super::*;

        /// Given an invalid mouse report, when a drag continues, then both resize callbacks clear the drag.
        #[test]
        fn invalid_reports_stop_tiled_and_floating_drags() {
            // Given
            let core = crate::app::core::test_core();
            let client = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(Client::empty()))
                    .ok()
                    .unwrap()
            });
            let mouse = MouseEvent::default();
            for callback in [cmd_resize_pane_mouse_resize_tiled, cmd_resize_pane_mouse_resize_move_floating] {
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .tty
                        .mouse_drag_update = Some(callback);
                });
                // When
                callback(&core, client, &mouse);
                // Then
                assert!(
                    core.with_registry(|registry| registry
                        .client(client)
                        .unwrap()
                        .tty
                        .mouse_drag_update
                        .is_none()),
                    "invalid report kept a drag callback"
                );
            }
        }
    }
}
