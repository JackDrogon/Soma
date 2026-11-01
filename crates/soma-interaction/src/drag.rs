use soma_client::client_view::ClientView;
use soma_command::command_borrow::CommandBorrow;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::geometry::Rect;
use soma_kernel::model_key::{ClientKey, LayoutNodeKey, PaneKey, WinLinkKey, WindowKey};
use soma_kernel::mouse::MouseEvent;
use soma_kernel::pane_id::PaneId;
use soma_mux::mux_effects as soma_mux_mux_effects;
use soma_mux::window::MIN_PANE_SIZE;
use soma_mux::window::appearance::ScrollbarPosition;
use soma_mux::window::layout_types::{LayoutCellKind, LayoutGeometry};
use soma_mux::window::win_link::WinLink;
use soma_mux::window::windows::Windows;
use soma_server::layout_fix::{self, fix_panes};
use soma_server::mux_effects;
use soma_server::server_actions::ServerActions;
use soma_tty::client_tty::tty::DragAction;

use super::mode::copy::copy_selection::{window_copy_drag_release, window_copy_drag_update};

/// Which installed terminal action to read without consuming its slot or ending the live drag.
pub(crate) enum DragCallback {
    Update,
    Release,
}

/// Snapshots the installed action, releasing the client/TTY borrow before executing it.
/// Release dispatch leaves the live drag intact for the caller's subsequent `end_drag`.
pub(crate) fn dispatch_installed(
    command: CommandBorrow<'_>,
    client: ClientKey,
    mouse: &MouseEvent,
    kind: DragCallback,
) {
    let action = ClientView::new(command.clients(), client).read(|client| match kind {
        DragCallback::Update => Some(
            client
                .tty()
                .drag_update()
                .expect("drag update action missing"),
        ),
        DragCallback::Release => client
            .tty()
            .drag_release(),
    });
    if let Some(action) = action {
        dispatch(command, action, client, mouse);
    }
}

/// Executes a command/mode drag action without retaining client or model borrows.
pub fn dispatch(command: CommandBorrow<'_>, action: DragAction, client: ClientKey, mouse: &MouseEvent) {
    match action {
        DragAction::JoinMove => cmd_join_pane_mouse_move(command, client, mouse),
        DragAction::ResizeFloating => cmd_resize_pane_mouse_resize_move_floating(command, client, mouse),
        DragAction::ResizeTiled => cmd_resize_pane_mouse_resize_tiled(command, client, mouse),
        DragAction::SplitResize => cmd_split_window_mouse_resize(command, client, mouse),
        DragAction::CopyUpdate => window_copy_drag_update(command, client, mouse),
        DragAction::CopyRelease => window_copy_drag_release(command, client, mouse),
    }
}

/// Ports `cmd_join_pane_mouse_move()` from `cmd-join-pane.c`.
/// Moves a drag target by viewport/status-adjusted mouse deltas, fixes panes, and redraws borders.
/// A lost mouse target clears the client's drag callback; unchanged coordinates do nothing.
pub fn cmd_join_pane_mouse_move(command: CommandBorrow<'_>, client: ClientKey, mouse: &MouseEvent) {
    use soma_kernel::geometry::Rect;
    let mux = command.mux();
    let target = mux.with_registry(|registry| {
        registry
            .targets()
            .mouse_pane_target(mouse)
    });
    let Some((pane, _, winlink)) = target else {
        command
            .clients()
            .with_clients_mut(|clients| {
                clients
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
    let (window, old) = mux.with_registry_mut(|registry| {
        let window_key = registry
            .winlink(winlink)
            .expect("mouse link is live")
            .window_key()
            .expect("mouse link has a window");
        let pane = registry
            .pane(pane)
            .expect("mouse pane is live");
        let old = Rect {
            origin: pane.position(),
            size: pane.size(),
        };
        let cell = pane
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
        (window_key, old)
    });
    fix_panes(command.server(), window, None);
    let mut fx = soma_mux_mux_effects::MuxEffects::new();
    Windows::new(mux).redraw_floating_pane(pane, old, &mut fx);
    mux_effects::flush(command.server(), &mut fx);
    ServerActions::new(command.server()).redraw_window_borders(window);
}

/// Ports `cmd_split_window_mouse_resize()` from `cmd-split-window.c`.
/// Resizes the client's last floating pane from drag origin to viewport/status-adjusted mouse position,
/// preserving border/minimum size constraints, then fixes/redraws. A lost/non-floating pane ends dragging.
/// # Panics
/// The drag client must remain registered; a surviving floating pane must have a live window/cell.
pub fn cmd_split_window_mouse_resize(command: CommandBorrow<'_>, client: ClientKey, mouse: &MouseEvent) {
    use soma_kernel::geometry::Rect;
    // Step 1: an unset drag pane is silent; a lost or tiled target clears the drag callback.
    let mux = command.mux();
    let clients = command.clients();
    let (last_pane, origin) = clients.with_clients(|clients| {
        let tty = clients
            .client(client)
            .expect("drag client is registered")
            .tty();
        (tty.last_mouse_pane(), tty.drag_origin())
    });
    let Some(last_pane) = last_pane else { return };
    let (drag_x, drag_y) = (origin.x, origin.y);
    let target = mux.with_registry(|registry| {
        let pane_key = registry.pane_key_by_id(PaneId::new(last_pane))?;
        let pane = registry.pane(pane_key)?;
        let window_key = pane
            .window_key()
            .expect("drag pane has a window");
        let window = registry
            .window(window_key)
            .expect("drag window is registered");
        pane.is_floating(window.layout())
            .then_some((pane_key, window_key, pane.layout_cell()))
    });
    let Some((pane_key, window_key, layout_cell)) = target else {
        clients.with_clients_mut(|clients| {
            clients
                .client_mut(client)
                .expect("drag client is registered")
                .tty_mut()
                .set_drag_update(None);
        });
        return;
    };
    // Step 2: resolve the border before computing a status-adjusted drag rectangle.
    let lines = PaneBorderLines::from_option(
        clients
            .options()
            .at(OptionOwner::Pane(pane_key))
            .number(b"pane-border-lines"),
    );
    let border = u32::from(lines != PaneBorderLines::PANE_LINES_NONE);
    let geometry = floating_drag_geometry(mouse, drag_x, drag_y, border);
    // Step 3: commit the cell before pane fixes and redraw of the old floating rectangle.
    let old = mux.with_registry_mut(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("drag pane is registered");
        let old = Rect {
            origin: pane.position(),
            size: pane.size(),
        };
        registry
            .window_mut(window_key)
            .expect("drag window is registered")
            .layout_mut()
            .set_size(
                layout_cell.expect("pane must have a layout cell"),
                geometry
                    .sx
                    .max(MIN_PANE_SIZE),
                geometry
                    .sy
                    .max(MIN_PANE_SIZE),
                geometry.xoff,
                geometry.yoff,
            );
        old
    });
    fix_panes(command.server(), window_key, None);
    let mut fx = soma_mux_mux_effects::MuxEffects::new();
    Windows::new(mux).redraw_floating_pane(pane_key, old, &mut fx);
    mux_effects::flush(command.server(), &mut fx);
    ServerActions::new(command.server()).redraw_window_borders(window_key);
}

/// Computes the rectangle phase of C `cmd_split_window_mouse_resize()` without model effects.
/// Viewport coordinates wrap before signed comparisons; status rows and pane borders are excluded.
/// The caller applies the final minimum size at the original layout commit point.
fn floating_drag_geometry(mouse: &MouseEvent, drag_x: u32, drag_y: u32, border: u32) -> LayoutGeometry {
    // External mouse coordinates can wrap before the signed drag comparison.
    let x = mouse
        .x
        .wrapping_add(mouse.offset_x) as i32;
    let mut y = mouse
        .y
        .wrapping_add(mouse.offset_y) as i32;
    if mouse.status_at == Some(0) && y >= mouse.status_lines as i32 {
        y -= mouse.status_lines as i32;
    } else if let Some(status_at) = mouse.bottom_status_row()
        && y >= status_at as i32
    {
        y = status_at as i32 - 1;
    }
    let (mut width, offset_x) = floating_drag_axis(x, drag_x, border);
    let (mut height, offset_y) = floating_drag_axis(y, drag_y, border);
    if border != 0 {
        width = if width <= 2 { MIN_PANE_SIZE } else { width - 2 };
        height = if height <= 2 { MIN_PANE_SIZE } else { height - 2 };
    }
    LayoutGeometry {
        sx: width,
        sy: height,
        xoff: offset_x,
        yoff: offset_y,
    }
}

/// Computes one inclusive drag extent and its bordered origin from C `cmd_split_window_mouse_resize()`.
/// The terminal can supply the full u32 coordinate range, so subtraction retains C wrapping semantics.
fn floating_drag_axis(position: i32, origin: u32, border: u32) -> (u32, i32) {
    if position >= origin as i32 {
        return (
            (position as u32)
                .wrapping_sub(origin)
                .wrapping_add(1),
            origin.wrapping_add(border) as i32,
        );
    }
    let extent = origin
        .wrapping_sub(position as u32)
        .wrapping_add(1);
    let offset = origin
        .wrapping_sub(extent)
        .wrapping_add(1) as i32;
    (extent, offset + border as i32)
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
    let mut fx = soma_mux_mux_effects::MuxEffects::new();
    Windows::new(command.mux()).redraw_floating_pane(pane_key, drag.old, &mut fx);
    mux_effects::flush(command.server(), &mut fx);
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
    use soma_kernel::geometry::Point;

    use super::*;
    use crate::test_fixtures::root::clients::register_test_client;

    /// Given signed/wrapped mouse reports, dragging retains the C rectangle, status and border arithmetic.
    #[test]
    fn floating_drag_rectangles_preserve_status_borders_and_wrapping() {
        for (x, y, border, expected) in [
            (20, 12, 0, (11, 5, 10, 8)),
            (4, 3, 0, (7, 6, 4, 3)),
            (20, 12, 1, (9, 3, 11, 9)),
            (4, 3, 1, (5, 4, 5, 4)),
            (10, 8, 1, (MIN_PANE_SIZE, MIN_PANE_SIZE, 11, 9)),
            (u32::MAX, u32::MAX, 0, (12, 10, -1, -1)),
        ] {
            let mouse = MouseEvent {
                x,
                y,
                ..Default::default()
            };
            let geometry = floating_drag_geometry(&mouse, 10, 8, border);
            assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), expected);
        }
        for (status_at, y, expected_height) in [(Some(0), 14, 5), (Some(13), 20, 5)] {
            let mouse = MouseEvent {
                x: 20,
                y,
                status_at,
                status_lines: 2,
                ..Default::default()
            };
            let geometry = floating_drag_geometry(&mouse, 10, 8, 0);
            assert_eq!((geometry.sx, geometry.sy, geometry.xoff, geometry.yoff), (11, expected_height, 10, 8));
        }
    }

    mod floating_geometry {
        use soma_kernel::geometry::{Point, Size};

        use super::*;

        /// Given a floating border snapshot, corners precede edges and undersized edge drags are refused.
        #[test]
        fn corners_edges_and_top_border_keep_the_original_geometry_rules() {
            use crate::test_fixtures;
            use crate::test_fixtures::root;
            let core = test_fixtures::test_core();
            let (window, pane, _) = root::split_window(&core, 81, 24);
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

    #[test]
    fn updates_dispatch_after_the_lookup_and_preserve_the_release_slot() {
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        let key = register_test_client(&core, b"drag");
        let view = ClientView::new(core.client_borrow(), key);
        for action in [DragAction::JoinMove, DragAction::ResizeFloating, DragAction::ResizeTiled] {
            view.update(|client| {
                let tty = client.tty_mut();
                tty.note_drag(0, Point::default());
                tty.set_drag_update(Some(action));
                tty.set_drag_release(Some(DragAction::CopyRelease));
            });

            // A missing target makes the original handler re-enter the client registry to clear update.
            dispatch_installed(core.command_borrow(), key, &MouseEvent::default(), DragCallback::Update);

            view.read(|client| {
                let tty = client.tty();
                assert_eq!(tty.drag_update(), None);
                assert_eq!(tty.drag_release(), Some(DragAction::CopyRelease));
                assert!(tty.is_dragging());
            });
        }
    }

    #[test]
    fn release_dispatch_does_not_end_the_live_drag_or_consume_its_slot() {
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        let key = register_test_client(&core, b"release");
        let view = ClientView::new(core.client_borrow(), key);
        view.update(|client| {
            let tty = client.tty_mut();
            tty.note_drag(0, Point::default());
            tty.set_last_mouse_pane(42);
            tty.grab_slider(7);
            tty.set_drag_update(Some(DragAction::CopyUpdate));
            tty.set_drag_release(Some(DragAction::SplitResize));
        });

        // SplitResize reads the live pane ID before clearing update for this missing pane.
        dispatch_installed(core.command_borrow(), key, &MouseEvent::default(), DragCallback::Release);

        view.read(|client| {
            let tty = client.tty();
            assert_eq!(tty.drag_update(), None);
            assert_eq!(tty.drag_release(), Some(DragAction::SplitResize));
            assert_eq!(tty.last_mouse_pane(), Some(42));
            assert!(tty.is_dragging());
            assert!(tty.is_slider_scrolling());
            assert_eq!(tty.slider_grab(), 7);
        });
        view.update(|client| {
            client
                .tty_mut()
                .set_drag_release(None)
        });
        dispatch_installed(core.command_borrow(), key, &MouseEvent::default(), DragCallback::Release);
        assert!(view.read(|client| {
            client
                .tty()
                .is_dragging()
        }));
    }
}
