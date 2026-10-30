use crate::command::CommandBorrow;
use crate::command::interaction::drag;
use crate::events::{Notification, NotificationData};
use crate::kernel::error::{CommandError, Error, NumberArgument, Result};
use crate::kernel::geometry::Rect;
use crate::kernel::model_key::{ClientKey, LayoutNodeKey};
use crate::kernel::model_key::{PaneKey, WinLinkKey, WindowKey};
use crate::kernel::mouse::MouseEvent;
use crate::kernel::number::parse_number;
use crate::language::Args;
use crate::mux::layout::{layout_resize_floating_pane, layout_resize_floating_pane_to};
use crate::mux::window::Windows;
use crate::mux::window::{LayoutGeometry, MAX_PANE_SIZE, PaneStatus};
use crate::server::ServerActions;
use crate::tty::DragAction;

use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::mux::window::{LayoutCellKind, MIN_PANE_SIZE, ScrollbarPosition, WinLink, WindowFlags};
use crate::server::layout_fix::{self, fix_panes};

/// Short-lived CLI resize rules for a resolved pane after applying its zoom policy.
/// Borrows command arguments and reporting context without retaining a registry
/// borrow. Keys and floating classification come from the post-unzoom snapshot;
/// this view owns no model state. Encapsulates the geometry part of tmux's
/// `cmd_resize_pane_exec()`; mouse resizing remains a separate path.
struct ResizeCommand<'command, 'ctx, 'root> {
    ctx: &'command CmdCtx<'ctx, 'root>,
    arguments: &'command Args,
    pane_key: PaneKey,
    window_key: WindowKey,
    floating: bool,
}

impl ResizeCommand<'_, '_, '_> {
    /// Finalizes `cmd_resize_pane_exec()` only after all requested dimensions succeeded.
    /// Repairs offsets before pane geometry, then emits the layout event before requesting redraw.
    /// # Panics
    /// The post-unzoom layout cell, if present, and its window must remain registered.
    fn finish(&self, layout_cell: Option<LayoutNodeKey>) {
        let command = self
            .ctx
            .command_borrow();
        if let Some(cell) = layout_cell {
            command
                .mux()
                .with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(self.window_key)
                        .expect("resize window is registered");
                    if window
                        .layout()
                        .parent(cell)
                        .is_some()
                    {
                        window.fix_layout_offsets();
                    }
                });
        }
        fix_panes(command.server(), self.window_key, None);
        crate::server::event_dispatch::fire(
            command.server(),
            Notification::WindowLayoutChanged(NotificationData::for_window(command.mux(), self.window_key)),
        );
        ServerActions::new(command.server()).redraw_window(self.window_key);
    }

    /// Applies optional absolute width, then height, using the captured window size.
    /// Height includes a pane-status row when the pane meets that border after the
    /// width change. Numeric and floating-size refusals are reported and returned;
    /// a later refusal does not roll back an earlier axis change.
    fn resize_dimensions(&self, window_width: u32, window_height: u32) -> Result<()> {
        if self
            .arguments
            .flag_count(b'x')
            != 0
        {
            let width = self.dimension(b'x', window_width, NumberArgument::Width)?;
            self.resize_to(LayoutCellKind::LAYOUT_LEFTRIGHT, width as u32)?;
        }
        if self
            .arguments
            .flag_count(b'y')
            == 0
        {
            return Ok(());
        }

        // Width resizing can fix pane geometry, so do not snapshot this before it.
        let mut height = self.dimension(b'y', window_height, NumberArgument::Height)?;
        let command = self
            .ctx
            .command_borrow();
        let status = Windows::new(command.mux()).pane_status(self.window_key);
        let (pane_y, pane_height) = command
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(self.pane_key)
                    .expect("resize pane is registered");
                (
                    pane.position()
                        .y,
                    pane.size()
                        .height,
                )
            });
        match status {
            PaneStatus::Top if height != i32::MAX && pane_y == 1 => height += 1,
            PaneStatus::Bottom
                if height != i32::MAX && pane_y >= 0 && pane_y as u32 + pane_height == window_height - 1 =>
            {
                height += 1;
            }
            _ => {}
        }
        self.resize_to(LayoutCellKind::LAYOUT_TOPBOTTOM, height as u32)
    }

    /// Parses an absolute dimension or percentage under the pane-size bound.
    /// Requires the flag to be present; reports and returns its width/height
    /// numeric refusal without mutating geometry.
    fn dimension(&self, flag: u8, window_size: u32, argument: NumberArgument) -> Result<i32> {
        match self
            .arguments
            .percentage(flag, 0, MAX_PANE_SIZE.into(), window_size.into())
        {
            Ok(value) => Ok(value as i32),
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument,
                    refusal,
                });
                self.ctx
                    .report(&error);
                Err(error)
            }
        }
    }

    /// Dispatches an absolute axis size to floating geometry or the nearest tiled split.
    /// Ports the shared axis rule in `cmd_resize_pane_exec()`. Floating refusals
    /// receive the `size` prefix and are reported once; tiled resizing may clamp or
    /// do nothing. Successful layout changes remain pending command finalization.
    fn resize_to(&self, kind: LayoutCellKind, amount: u32) -> Result<()> {
        let ctx = self.ctx;
        let command = ctx.command_borrow();
        if self.floating {
            if let Err(cause) = layout_resize_floating_pane_to(command.mux(), self.pane_key, kind, amount) {
                let error = Error::from(CommandError::ArgumentsSizeRefused {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        } else {
            layout_fix::resize_pane_to(command.server(), self.pane_key, kind, amount);
        }
        Ok(())
    }

    /// Applies U/D/L/R in tmux order, using flag values, positional adjustment or one.
    /// Floating U/L makes `opposite` sticky for all later flags in the command;
    /// tiled U/L negates only its own adjustment. Reports and returns the first
    /// numeric or floating-adjustment refusal without rolling back prior changes.
    fn adjust_directions(&self) -> Result<()> {
        let ctx = self.ctx;
        let command = ctx.command_borrow();
        let arguments = self.arguments;
        let mut opposite = false;
        for flag in *b"UDLR" {
            if arguments.flag_count(flag) == 0 {
                continue;
            }
            let argument: &[u8] = match arguments.get(flag) {
                Some(value) => value,
                None if arguments.count() == 0 => b"1",
                None => arguments
                    .string(0)
                    .expect("resize adjustment must be text"),
            };
            let mut adjustment = match parse_number(argument, i32::MIN.into(), i32::MAX.into()) {
                Ok(value) => value as i32,
                Err(refusal) => {
                    let error = Error::from(CommandError::ArgumentsNumber {
                        argument: NumberArgument::Adjustment,
                        refusal,
                    });
                    ctx.report(&error);
                    return Err(error);
                }
            };
            let kind = if flag == b'L' || flag == b'R' {
                LayoutCellKind::LAYOUT_LEFTRIGHT
            } else {
                LayoutCellKind::LAYOUT_TOPBOTTOM
            };
            if self.floating {
                if flag == b'L' || flag == b'U' {
                    opposite = true;
                }
                if let Err(cause) =
                    layout_resize_floating_pane(command.mux(), self.pane_key, kind, adjustment, opposite)
                {
                    let error = Error::from(CommandError::ArgumentsAdjustmentRefused {
                        cause: Box::new(cause),
                    });
                    ctx.report(&error);
                    return Err(error);
                }
            } else {
                if flag == b'L' || flag == b'U' {
                    adjustment = -adjustment;
                }
                layout_fix::resize_pane_cell(command.server(), self.pane_key, kind, adjustment, true);
            }
        }
        Ok(())
    }
}

pub(crate) const CMD_RESIZE_PANE_EXEC: CmdExec = cmd_resize_pane_exec;
/// Executes the resolved pane's resize command; port of `cmd_resize_pane_exec()`.
/// Trim, mouse and zoom flags take precedence over geometry arguments. Ordinary
/// resizing unzooms non-floating targets, applies width before height and then U/D/L/R, and fixes
/// offsets and panes before layout notification and redraw. Refusals are reported
/// once and returned without finalization; earlier successful changes remain.
/// # Panics
/// The resolved pane/window and their screen/layout records must remain registered.
/// # Errors
/// Reports numeric or floating-size/adjustment refusals without rolling back earlier axes.
fn cmd_resize_pane_exec(cmd: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: trim, mouse and zoom requests take precedence over ordinary geometry arguments.
    let arguments = cmd.args();
    if arguments.flag_count(b'T') != 0 {
        trim_history_below_cursor(ctx);
        return Ok(QueueFlow::Normal);
    }
    let command = ctx.command_borrow();
    let target = ctx.target();
    let pane_key = target
        .pane_key()
        .expect("resize target has a pane");
    let window_key = target
        .window_key()
        .expect("resize target has a window");
    if arguments.flag_count(b'M') != 0 {
        return cmd_resize_pane_mouse_update(ctx);
    }
    if arguments.flag_count(b'Z') != 0 {
        let zoomed = command
            .mux()
            .with_registry(|registry| {
                registry
                    .window(window_key)
                    .expect("resize window is registered")
                    .flags()
                    .contains(WindowFlags::ZOOMED)
            });
        if zoomed {
            crate::server::window_zoom::unzoom(command.server(), window_key, true);
        } else {
            crate::server::window_zoom::zoom(command.server(), pane_key);
        }
        ServerActions::new(command.server()).redraw_window(window_key);
        return Ok(QueueFlow::Normal);
    }
    // Step 2: unzoom tiled panes before capturing layout identity and applying ordered axis changes.
    let floating = command
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("resize pane is registered");
            let window = registry
                .window(window_key)
                .expect("resize window is registered");
            pane.is_floating(window.layout())
        });
    if !floating {
        ServerActions::new(command.server()).unzoom_window(window_key);
    }
    // Unzoom can replace the layout cell; retain only its post-unzoom identity.
    let (layout_cell, floating, window_width, window_height) = command
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("resize pane is registered");
            let window = registry
                .window(window_key)
                .expect("resize window is registered");
            let size = window.size();
            (pane.layout_cell(), pane.is_floating(window.layout()), size.width, size.height)
        });
    let resize = ResizeCommand {
        ctx,
        arguments,
        pane_key,
        window_key,
        floating,
    };
    resize.resize_dimensions(window_width, window_height)?;
    resize.adjust_directions()?;

    // Step 3: repair and publish layout only after every requested adjustment succeeded.
    resize.finish(layout_cell);
    Ok(QueueFlow::Normal)
}

/// Implements the trim branch of `cmd_resize_pane_exec()` without touching an active mode's screen.
/// Moves available history below the cursor into the visible grid before requesting pane redraw.
/// # Panics
/// The resolved pane and its base screen must remain registered, with the cursor inside the screen.
fn trim_history_below_cursor(ctx: &CmdCtx<'_, '_>) {
    let command = ctx.command_borrow();
    let ui = command.ui();
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("trim target has a pane");
    command
        .mux()
        .with_registry_and_screens_mut(|registry, screens| {
            registry
                .pane(pane_key)
                .expect("trim target is registered");
            if ui
                .with_pane_ui(pane_key, |ui| {
                    ui.current_mode_id()
                        .is_some()
                })
                .unwrap_or(false)
            {
                return;
            }
            let base = screens
                .get_mut(pane_key)
                .expect("trim pane screens are registered")
                .base_mut();
            let cursor_y = base.cursor_y();
            let grid = base.grid_mut();
            let adjustment = (grid.height() - 1 - cursor_y).min(grid.history_size());
            grid.remove_history(adjustment);
            base.set_cursor_y(cursor_y + adjustment);
            screens
                .get_mut(pane_key)
                .expect("trim pane screens are registered")
                .insert_flags(crate::emulator::pane_screens::ScreenFlags::REDRAW);
        });
}

/// Starts a resize drag from the queued mouse report; port of `cmd_resize_pane_mouse_update()`.
/// Invalid reports, missing targets/clients or another session are silent no-ops.
/// Floating panes become active before the callback is installed and invoked;
/// tiled panes keep their selection. The selected callback owns subsequent drags.
fn cmd_resize_pane_mouse_update(ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let command = ctx.command_borrow();
    let (_, mouse) = ctx.input_event();
    if !mouse.valid {
        return Ok(QueueFlow::Normal);
    }
    let Some(client_key) = ctx.client_key() else {
        return Ok(QueueFlow::Normal);
    };
    let target = command
        .mux()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_pane_target(&mouse)
        });
    let Some((pane_key, session_key, mouse_winlink)) = target else {
        return Ok(QueueFlow::Normal);
    };
    let window_key = ctx
        .target()
        .window_key()
        .expect("resize target has a window");
    let matches_session = command
        .clients()
        .with_clients(|clients| {
            clients
                .client(client_key)
                .expect("resize client is registered")
                .session_key()
                == Some(session_key)
        });
    if !matches_session {
        return Ok(QueueFlow::Normal);
    }
    let floating = command
        .mux()
        .with_registry(|registry| {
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
            pane.is_floating(window.layout())
        });
    let action = if floating {
        DragAction::ResizeFloating
    } else {
        DragAction::ResizeTiled
    };
    if floating {
        Windows::new(command.mux()).redraw_active_switch(window_key, pane_key);
        crate::server::pane_selection::set_active_pane(command.server(), window_key, pane_key, true);
    }
    command
        .clients()
        .with_clients_mut(|clients| {
            clients
                .client_mut(client_key)
                .expect("resize client is registered")
                .tty_mut()
                .set_drag_update(Some(action));
        });
    drag::dispatch(command, action, client_key, &mouse);
    Ok(QueueFlow::Normal)
}
/// Continues a floating border/corner resize or top-border move.
/// Port of `cmd_resize_pane_mouse_resize_move_floating()`; the client must be live.
/// A missing mouse target clears its drag callback; non-border drags and undersized
/// geometry do nothing. Commits layout size, fixes panes, then redraws window and borders.
/// # Panics
/// Resolved model/layout records must exist and signed drag arithmetic must fit in `i32`.
pub(crate) fn cmd_resize_pane_mouse_resize_move_floating(
    command: CommandBorrow<'_>,
    client: ClientKey,
    mouse: &MouseEvent,
) {
    // Step 1: resolve the drag target and its scrollbar-adjusted border before changing geometry.
    let target = command
        .mux()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_pane_target(mouse)
        });
    let Some((pane_key, _, winlink)) = target else {
        clear_resize_drag(command, client);
        return;
    };
    let drag = floating_drag_snapshot(command, pane_key, winlink);
    // Step 2: interpret corners before edges, preserving the top-border move exception.
    let Some(geometry) = drag.geometry_for(mouse) else {
        return;
    };
    // Step 3: commit valid geometry before pane repair and ordered redraw requests.
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .window_mut(drag.window)
                .expect("resized window is registered")
                .layout_mut()
                .set_size(drag.cell, geometry.sx, geometry.sy, geometry.xoff, geometry.yoff);
        });
    fix_panes(command.server(), drag.window, None);
    let mut fx = crate::mux::MuxEffects::new();
    Windows::new(command.mux()).redraw_floating_pane(pane_key, drag.old, &mut fx);
    crate::server::mux_effects::flush(command.server(), &mut fx);
    ServerActions::new(command.server()).redraw_window_borders(drag.window);
}

/// Borrow-free floating resize input captured before geometry mutation.
/// Border columns include reserved scrollbar space; `old` retains pane geometry for redraw.
struct FloatingDrag {
    window: WindowKey,
    cell: LayoutNodeKey,
    geometry: LayoutGeometry,
    old: Rect<i32>,
    left: i32,
    right: i32,
}

impl FloatingDrag {
    /// Computes the signed border/corner rule from `cmd_resize_pane_mouse_resize_move_floating()`.
    /// Corners include the adjacent cell; the top edge moves instead of resizing. Invalid sizes
    /// or reports away from all borders are ignored without changing model state.
    /// # Panics
    /// Signed coordinate differences and resulting offsets must fit in `i32`, as in the original path.
    fn geometry_for(&self, mouse: &MouseEvent) -> Option<LayoutGeometry> {
        let geometry = self.geometry;
        let pane_y = self
            .old
            .origin
            .y;
        let pane_height = self
            .old
            .size
            .height as i32;
        let left = self.left;
        let right = self.right;
        // Step 1: remove status rows from signed, viewport-adjusted mouse coordinates.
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
            if mouse.status_at == Some(0) && *row >= mouse.status_lines as i32 {
                *row -= mouse.status_lines as i32;
            } else if let Some(status_at) = mouse.bottom_status_row()
                && *row >= status_at as i32
            {
                *row = status_at as i32 - 1;
            }
        }
        // Step 2: corners take precedence over edges, with the top edge reserved for movement.
        let (width, height, offset_x, offset_y) =
            if (last_x == left || last_x == left + 1) && last_y == pane_y - 1 {
                (
                    (geometry.sx as i32 + (last_x - x)).max(MIN_PANE_SIZE as i32),
                    (geometry.sy as i32 + (last_y - y)).max(MIN_PANE_SIZE as i32),
                    x + 1,
                    y + 1,
                )
            } else if (last_x == right + 1 || last_x == right) && last_y == pane_y - 1 {
                (
                    (x - geometry.xoff).max(MIN_PANE_SIZE as i32),
                    (geometry.sy as i32 + (last_y - y)).max(MIN_PANE_SIZE as i32),
                    geometry.xoff,
                    y + 1,
                )
            } else if (last_x == left || last_x == left + 1) && last_y == pane_y + pane_height {
                (
                    (geometry.sx as i32 + (last_x - x)).max(MIN_PANE_SIZE as i32),
                    y - geometry.yoff,
                    x + 1,
                    geometry.yoff,
                )
            } else if (last_x == right + 1 || last_x == right) && last_y == pane_y + pane_height {
                ((x - geometry.xoff).max(MIN_PANE_SIZE as i32), y - geometry.yoff, geometry.xoff, geometry.yoff)
            } else if last_x == right {
                (x - geometry.xoff, geometry.sy as i32, geometry.xoff, geometry.yoff)
            } else if last_x == left {
                (geometry.sx as i32 + (last_x - x), geometry.sy as i32, x + 1, geometry.yoff)
            } else if last_y == pane_y + pane_height {
                (geometry.sx as i32, y - geometry.yoff, geometry.xoff, geometry.yoff)
            } else if last_y == pane_y - 1 {
                (geometry.sx as i32, geometry.sy as i32, geometry.xoff + (x - last_x), y + 1)
            } else {
                return None;
            };
        // Step 3: reject undersized edge drags before constructing geometry for the commit phase.
        if width < MIN_PANE_SIZE as i32 || height < MIN_PANE_SIZE as i32 {
            return None;
        }
        Some(LayoutGeometry {
            sx: width as u32,
            sy: height as u32,
            xoff: offset_x,
            yoff: offset_y,
        })
    }
}

/// Captures the geometry phase of `cmd_resize_pane_mouse_resize_move_floating()` under one borrow.
/// Scrollbar mode and alternate-screen state are read before the layout geometry, as in the caller.
/// # Panics
/// The resolved mouse pane, winlink, window and layout cell must remain registered.
fn floating_drag_snapshot(command: CommandBorrow<'_>, pane_key: PaneKey, winlink: WinLinkKey) -> FloatingDrag {
    let mux = command.mux();
    mux.with_registry(|registry| {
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
        let position = pane.position();
        let size = pane.size();
        let mut left = position.x - 1;
        let mut right = position.x + size.width as i32;
        let scrollbar = pane.reserved_scrollbar_width(
            window,
            pane.scrollbar_modes(registry, window)
                .active_hides,
            mux.screens()
                .is_alternate(pane_key),
        );
        if window
            .scrollbar()
            .1
            == ScrollbarPosition::Left
        {
            left -= scrollbar;
        } else if window
            .scrollbar()
            .1
            == ScrollbarPosition::Right
        {
            right += scrollbar;
        }
        FloatingDrag {
            window: window_key,
            cell,
            geometry: window
                .layout()
                .geometry(cell),
            old: Rect {
                origin: position,
                size,
            },
            left,
            right,
        }
    })
}
/// Continues a tiled border resize; port of `cmd_resize_pane_mouse_resize_tiled()`.
/// The client must be live. A missing mouse window clears the drag callback;
/// otherwise unique nearby border cells resize on their parent axis in discovery
/// order, with window redraw only if a matching axis was adjusted.
pub(crate) fn cmd_resize_pane_mouse_resize_tiled(
    command: CommandBorrow<'_>,
    client: ClientKey,
    mouse: &MouseEvent,
) {
    // Step 1: resolve the window, cancelling the drag if the mouse target disappeared.
    let window = command
        .mux()
        .with_registry(|registry| {
            let (winlink, _) = registry
                .targets()
                .mouse_window_target(mouse)?;
            registry
                .winlink(winlink)
                .and_then(WinLink::window_key)
        });
    let Some(window_key) = window else {
        clear_resize_drag(command, client);
        return;
    };
    // Step 2: collect unique border cells around the previous report before resizing any split.
    let (x, y, last_x, last_y) = tiled_drag_coordinates(mouse);
    const OFFSETS: [[i32; 2]; 5] = [[0, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
    let cells: smallvec::SmallVec<[LayoutNodeKey; 5]> = command
        .mux()
        .with_registry(|registry| {
            let window = registry
                .window(window_key)
                .expect("mouse window is registered");
            let mut cells = smallvec::SmallVec::new();
            for offset in OFFSETS {
                // Wraps like C: external mouse coordinates may cross either unsigned border.
                let border_x = last_x.wrapping_add_signed(offset[0]);
                let border_y = last_y.wrapping_add_signed(offset[1]);
                let key = match window.layout_root() {
                    Some(root) => window
                        .layout()
                        .search_by_border(root, border_x, border_y),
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
    // Step 3: resize on each parent axis in discovery order, then redraw once if anything moved.
    let mut resized = false;
    for cell in cells {
        let kind = command
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("mouse window is registered");
                let parent = window
                    .layout()
                    .parent(cell)
                    .expect("border cell must have a parent");
                window
                    .layout()
                    .kind(parent)
            });
        let adjustment = if y != last_y && kind == LayoutCellKind::LAYOUT_TOPBOTTOM {
            assign_i32(i64::from(y) - i64::from(last_y))
        } else if x != last_x && kind == LayoutCellKind::LAYOUT_LEFTRIGHT {
            assign_i32(i64::from(x) - i64::from(last_x))
        } else {
            continue;
        };
        layout_fix::resize_layout_cell(command.server(), window_key, cell, kind, adjustment, false);
        resized = true;
    }
    if resized {
        ServerActions::new(command.server()).redraw_window(window_key);
    }
}

/// Ends either resize mode when its mouse target no longer exists.
/// # Panics
/// The client owning the drag callback must still be registered.
fn clear_resize_drag(command: CommandBorrow<'_>, client: ClientKey) {
    command
        .clients()
        .with_clients_mut(|clients| {
            clients
                .client_mut(client)
                .expect("drag client is registered")
                .tty_mut()
                .set_drag_update(None);
        });
}

/// Converts current/previous tiled drag reports to window coordinates, excluding status rows.
/// Port of `cmd_resize_pane_mouse_resize_tiled()`'s unsigned coordinate arithmetic;
/// unlike floating drags, comparisons remain unsigned even when reports cross the i32 boundary.
fn tiled_drag_coordinates(mouse: &MouseEvent) -> (u32, u32, u32, u32) {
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
        if mouse.status_at == Some(0) && *row >= mouse.status_lines {
            *row -= mouse.status_lines;
        } else if let Some(status_at) = mouse.bottom_status_row()
            && *row >= status_at
        {
            *row = status_at - 1;
        }
    }
    (x, y, last_x, last_y)
}

/// Low 32 bits of a C assignment to `int`.
#[inline]
fn assign_i32(value: i64) -> i32 {
    value as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::geometry::Size;

    #[test]
    fn resizing_over_zoom_floats_keeps_zoom_and_saves_the_new_geometry() {
        crate::command::test_support::run_role(|| async {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let (window, base, other) = crate::command::test_support::root::split_window(&core, 81, 24);
            let floating = crate::server::pane_create::add_pane(
                core.server_borrow(),
                window,
                Some(other),
                0,
                Default::default(),
            );
            let cell = mux.with_registry_mut(|registry| {
                let owner = registry
                    .window_mut(window)
                    .unwrap();
                crate::mux::layout::layout_floating_pane(
                    owner,
                    None,
                    crate::mux::window::LayoutGeometry {
                        sx: 18,
                        sy: 6,
                        xoff: 4,
                        yoff: 2,
                    },
                )
            });
            crate::server::layout_fix::assign_pane(core.server_borrow(), window, cell, floating, false);
            mux.with_registry_mut(|registry| {
                registry
                    .pane_mut(floating)
                    .unwrap()
                    .insert_flags(crate::mux::window::PaneFlags::FLOATOVERZOOM)
            });
            let session = crate::command::test_support::root::clients::session(&core, b"over-zoom");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            assert!(crate::server::window_zoom::zoom(core.server_borrow(), base));
            let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
            crate::command::test_support::finish_loading(core.command_borrow(), &mut driver.io_context());
            for command in
                ["resize-pane -t over-zoom:0.2 -x 30 -y 10", "resize-pane -t over-zoom:0.2 -x invalid"]
            {
                let list =
                    crate::command::parser::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(None, crate::queue::cmdq_get_command(list, None));
                assert_eq!(
                    crate::command::queue::cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                    1
                );
                mux.with_registry(|registry| {
                    assert!(
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)
                    )
                });
            }
            assert!(crate::server::window_zoom::unzoom(core.server_borrow(), window, false));
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(floating)
                    .unwrap();
                assert_eq!(
                    pane.size(),
                    Size {
                        width: 28,
                        height: 8
                    }
                );
            });
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod failures {
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::finish_loading;
        use crate::command::test_support::root::clients as test_support;
        use crate::config::options::OptionDef;
        use crate::kernel::geometry::Size;
        use crate::language::CmdListPrint;
        use crate::queue::cmdq_get_command;

        /// Runs a real queued command against linked panes without starting a pane process.
        fn check_messages(cases: &[(&[u8], &[u8])], floating: bool, size: Size) {
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let (window, pane, _) =
                    crate::command::test_support::root::split_window(&core, size.width, size.height);
                let session = test_support::session(&core, b"layout-errors");
                let link = mux.with_registry_mut(|registry| {
                    let link = registry
                        .winlinks_mut()
                        .add_winlink(session, 0)
                        .unwrap();
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    let _ = crate::mux::test_support::model_registry::index_pane(registry, pane);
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
                        .set_floating(cell, floating);
                    link
                });
                crate::server::window_lifecycle::set_link_window(core.server_borrow(), link, window);
                let globals = mux.globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(OptionDef::find(b"message-limit").unwrap(), None);
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                for &(command, expected) in cases {
                    let list = crate::command::parser::parse(core.command_borrow(), command, None)
                        .unwrap_or_else(|_| panic!("invalid command fixture: {command:?}"));
                    let printed = list.print(CmdListPrint::empty());
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    let ui = core.ui_borrow();
                    let message_count = ui
                        .message_log()
                        .newest_first()
                        .len();
                    let before = mux.with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        (pane.size(), pane.position())
                    });

                    // When
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);

                    // Then
                    let messages = ui
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), message_count + 2, "command {command:?} report count");
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        [b"message: ".as_slice(), expected].concat()
                    );
                    assert_eq!(
                        messages[1]
                            .text
                            .as_slice(),
                        [b"command: ".as_slice(), &printed].concat()
                    );
                    mux.with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert_eq!((pane.size(), pane.position()), before, "refused command changed the pane");
                    });
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a floating pane, when size or adjustment is refused, then exactly one prefixed message is reported.
        #[test]
        fn resize_messages() {
            check_messages(
                &[
                    (b"resize-pane -t layout-errors:0.0 -x 0", b"size size is too big or too small"),
                    (b"resize-pane -t layout-errors:0.0 -y 0", b"size size is too big or too small"),
                    (
                        b"resize-pane -t layout-errors:0.0 -R 2147483647",
                        b"adjustment change is too big or too small",
                    ),
                    (
                        b"resize-pane -t layout-errors:0.0 -U -2147483648",
                        b"adjustment change is too big or too small",
                    ),
                    (b"resize-pane -t layout-errors:0.0 -x bad", b"width invalid"),
                    (b"resize-pane -t layout-errors:0.0 -x bad -y bad -R bad", b"width invalid"),
                    (b"resize-pane -t layout-errors:0.0 -x 0 -y bad", b"size size is too big or too small"),
                    (b"resize-pane -t layout-errors:0.0 -y bad", b"height invalid"),
                    (b"resize-pane -t layout-errors:0.0 -y bad -R bad", b"height invalid"),
                    (b"resize-pane -t layout-errors:0.0 -R bad", b"adjustment invalid"),
                ],
                true,
                Size {
                    width: 81,
                    height: 24,
                },
            );
        }

        /// Given tiled panes, when selection fails, then split reports the cause and join adds its own prefix.
        #[test]
        fn tiled_messages() {
            check_messages(
                &[
                    (b"split-window -t layout-errors:0.0 -l bad", b"invalid tiled geometry invalid"),
                    (b"split-window -t layout-errors:0.0 -p 101", b"invalid tiled geometry too large"),
                    (b"split-window -h -t layout-errors:0.0", b"no space for a new pane"),
                    (
                        b"join-pane -s layout-errors:0.1 -t layout-errors:0.0 -l bad",
                        b"size or position invalid tiled geometry invalid",
                    ),
                    (
                        b"join-pane -h -s layout-errors:0.1 -t layout-errors:0.0",
                        b"size or position no space for a new pane",
                    ),
                ],
                false,
                Size {
                    width: 5,
                    height: 3,
                },
            );
        }

        /// Given a window, when a floating pane has invalid dimensions or position, then the cause is reported directly.
        #[test]
        fn floating_messages() {
            check_messages(
                &[
                    (b"new-pane -t layout-errors:0.0 -x 1", b"invalid width"),
                    (b"new-pane -t layout-errors:0.0 -y 1", b"invalid height"),
                    (b"new-pane -t layout-errors:0.0 -X bad", b"position invalid"),
                    (b"new-pane -t layout-errors:0.0 -Y bad", b"position invalid"),
                ],
                false,
                Size {
                    width: 81,
                    height: 24,
                },
            );
        }

        /// Given a tiny floating pane, when split, then the failure reports no space without resizing the pane.
        #[test]
        fn floating_space_refused() {
            check_messages(
                &[(b"split-window -h -t layout-errors:0.0", b"no space for a new pane")],
                true,
                Size {
                    width: 5,
                    height: 3,
                },
            );
        }
    }

    mod rules {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::finish_loading;
        use crate::command::test_support::root::clients::session;
        use crate::command::test_support::root::split_window;
        use crate::command::test_support::test_core;
        use crate::command::test_support::{IoFixture, run_role};
        use crate::config::options::OptionDef;
        use crate::queue::cmdq_get_command;

        /// Given conflicting flags and a floating pane, queued resizing preserves guards, axis order and sticky U/L.
        #[test]
        fn precedence_axis_order_and_opposite_accumulation() {
            run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let (window, pane, _) = split_window(&core, 81, 24);
                let session = session(&core, b"resize-rules");
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
                    let _ = crate::mux::test_support::model_registry::index_pane(registry, pane);
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
                let globals = mux.globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(OptionDef::find(b"message-limit").unwrap(), None);
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());

                let ui = core.ui_borrow();
                for (command, zoomed) in [
                    (b"resize-pane -t resize-rules:0.0 -TMZ -x bad -y bad -R bad".as_slice(), false),
                    (b"resize-pane -t resize-rules:0.0 -MZ -x bad".as_slice(), false),
                    (b"resize-pane -t resize-rules:0.0 -Z -x bad -y bad".as_slice(), true),
                    (b"resize-pane -t resize-rules:0.0 -Z -x bad".as_slice(), false),
                ] {
                    let list = crate::command::parser::parse(core.command_borrow(), command, None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    let count = ui
                        .message_log()
                        .newest_first()
                        .len();

                    // When
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);

                    // Then: invalid dimensions were never parsed by any guard path.
                    assert_eq!(
                        ui.message_log()
                            .newest_first()
                            .len(),
                        count + 1
                    );
                    assert_eq!(
                        mux.with_registry(|registry| registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::ZOOMED)),
                        zoomed
                    );
                }

                let cell = mux.with_registry_mut(|registry| {
                    let cell = registry
                        .pane(pane)
                        .unwrap()
                        .layout_cell()
                        .unwrap();
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    window
                        .layout_mut()
                        .set_floating(cell, true);
                    window
                        .options_mut()
                        .set_number(b"pane-border-lines", 6);
                    window
                        .options_mut()
                        .set_number(b"pane-border-status", 0);
                    cell
                });
                for (arguments, size, position, refused) in [
                    ("-x 30 -y 10", (30, 10), (10, 5), false),
                    ("-x 30 -y bad", (30, 8), (10, 5), true),
                    ("-U 2 -D 3 -L 4 -R 5", (29, 13), (1, 0), false),
                    ("-U 2 -R 3", (23, 10), (7, 3), false),
                    ("-D 2 -R 3", (23, 10), (10, 5), false),
                    ("-L 2 -R 3", (25, 8), (5, 5), false),
                ] {
                    mux.with_registry_mut(|registry| {
                        registry
                            .window_mut(window)
                            .unwrap()
                            .layout_mut()
                            .set_size(cell, 20, 8, 10, 5);
                    });
                    fix_panes(core.server_borrow(), window, None);
                    let command = format!("resize-pane -t resize-rules:0.0 {arguments}");
                    let list =
                        crate::command::parser::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    let count = ui
                        .message_log()
                        .newest_first()
                        .len();

                    // When
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);

                    // Then
                    assert_eq!(
                        ui.message_log()
                            .newest_first()
                            .len(),
                        count + if refused { 2 } else { 1 }
                    );
                    mux.with_registry(|registry| {
                        let geometry = registry
                            .window(window)
                            .unwrap()
                            .layout()
                            .geometry(cell);
                        assert_eq!((geometry.sx, geometry.sy), size, "{command}");
                        assert_eq!((geometry.xoff, geometry.yoff), position, "{command}");
                        let actual = registry
                            .pane(pane)
                            .unwrap()
                            .size();
                        assert_eq!(
                            (actual.width, actual.height),
                            if refused { (20, 8) } else { size },
                            "{command}: finalization"
                        );
                    });
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod mouse_targets {
        use super::*;
        use crate::command::test_support::root::clients::register_test_client;

        /// Given an invalid mouse report, when a drag continues, then both resize callbacks clear the drag.
        #[test]
        fn invalid_reports_stop_tiled_and_floating_drags() {
            // Given
            let core = crate::command::test_support::test_core();
            let client = register_test_client(&core, b"resize");
            let mouse = MouseEvent::default();
            for action in [DragAction::ResizeTiled, DragAction::ResizeFloating] {
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .tty_mut()
                            .set_drag_update(Some(action));
                    });
                // When
                drag::dispatch(core.command_borrow(), action, client, &mouse);
                // Then
                assert!(
                    core.client_borrow()
                        .with_clients(|clients| clients
                            .client(client)
                            .unwrap()
                            .tty()
                            .drag_update()
                            .is_none()),
                    "invalid report kept a drag callback"
                );
            }
        }
    }

    mod floating_geometry {
        use super::*;
        use crate::kernel::geometry::{Point, Size};

        /// Given a floating border snapshot, corners precede edges and undersized edge drags are refused.
        #[test]
        fn corners_edges_and_top_border_keep_the_original_geometry_rules() {
            let core = crate::command::test_support::test_core();
            let (window, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let cell = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .layout_cell()
                        .unwrap()
                });
            let drag = FloatingDrag {
                window,
                cell,
                geometry: LayoutGeometry {
                    sx: 20,
                    sy: 8,
                    xoff: 10,
                    yoff: 5,
                },
                old: Rect {
                    origin: Point {
                        x: 10,
                        y: 5,
                    },
                    size: Size {
                        width: 20,
                        height: 8,
                    },
                },
                left: 9,
                right: 30,
            };
            for (previous, current, expected) in [
                ((9, 4), (7, 2), Some((22, 10, 8, 3))),
                ((10, 4), (7, 2), Some((23, 10, 8, 3))),
                ((30, 4), (32, 2), Some((22, 10, 10, 3))),
                ((31, 4), (32, 2), Some((22, 10, 10, 3))),
                ((9, 13), (7, 15), Some((22, 10, 8, 5))),
                ((30, 13), (32, 15), Some((22, 10, 10, 5))),
                ((30, 8), (32, 10), Some((22, 8, 10, 5))),
                ((9, 8), (7, 10), Some((22, 8, 8, 5))),
                ((15, 13), (17, 15), Some((20, 10, 10, 5))),
                ((15, 4), (17, 6), Some((20, 8, 12, 7))),
                ((15, 8), (17, 10), None),
                ((30, 8), (10, 8), None),
                ((15, 13), (15, 5), None),
                ((9, 4), (40, 30), Some((MIN_PANE_SIZE, MIN_PANE_SIZE, 41, 31))),
            ] {
                let mouse = MouseEvent {
                    last_x: previous.0,
                    last_y: previous.1,
                    x: current.0,
                    y: current.1,
                    ..MouseEvent::default()
                };
                let actual = drag
                    .geometry_for(&mouse)
                    .map(|geometry| (geometry.sx, geometry.sy, geometry.xoff, geometry.yoff));
                assert_eq!(actual, expected, "{previous:?} -> {current:?}");
            }
        }
    }
}
