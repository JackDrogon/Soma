use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::command::arguments::parse_number;
use crate::error::{CommandError, Error, NumberArgument};
use crate::events::{Notification, NotificationData};
use crate::terminal::tty_keys::MouseEvent;

use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::command::target_finder::TargetFinder;
use crate::mux::layout::{
    layout_fix_panes, layout_resize_floating_pane, layout_resize_floating_pane_to, layout_resize_layout,
    layout_resize_pane,
};
use crate::mux::model::{ClientKey, LayoutNodeKey};
use crate::mux::resize::WindowResizes;
use crate::mux::window::{
    LayoutCellKind, MAX_PANE_SIZE, MIN_PANE_SIZE, PaneStatus, ScrollbarPosition, WinLink, WindowFlags,
};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_RESIZE_PANE_ENTRY: CommandEntry = CommandEntry {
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
                    .cursor_y();
                let grid = pane
                    .base_mut()
                    .grid_mut();
                let adjustment = (grid.height() - 1 - cursor_y).min(grid.history_size());
                grid.remove_history(adjustment);
                pane.base_mut()
                    .set_cursor_y(cursor_y + adjustment);
                pane.insert_flags(crate::mux::window::PaneFlags::REDRAW);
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
                .flags()
                .contains(WindowFlags::ZOOMED)
        });
        if zoomed {
            core.windows()
                .unzoom(window_key, true);
        } else {
            core.windows()
                .zoom(pane_key);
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
        let size = window.size();
        (pane.layout_cell(), pane.is_floating(window.layout()), size.width, size.height)
    });
    if arguments.flag_count(b'x') != 0 {
        let width = match arguments.percentage(b'x', 0, MAX_PANE_SIZE.into(), window_width.into()) {
            Ok(value) => value as i32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Width,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        };
        if floating {
            if let Err(cause) = layout_resize_floating_pane_to(
                ctx.core(),
                pane_key,
                LayoutCellKind::LAYOUT_LEFTRIGHT,
                width as u32,
            ) {
                let error = Error::from(CommandError::ArgumentsSizeRefused {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        } else {
            WindowResizes::new(ctx.core()).resize_pane_to(
                pane_key,
                LayoutCellKind::LAYOUT_LEFTRIGHT,
                width as u32,
            );
        }
    }
    if arguments.flag_count(b'y') != 0 {
        let mut height = match arguments.percentage(b'y', 0, MAX_PANE_SIZE.into(), window_height.into()) {
            Ok(value) => value as i32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Height,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        };
        let status = core.window_pane_status(window_key);
        let (pane_y, pane_height) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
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
        if floating {
            if let Err(cause) = layout_resize_floating_pane_to(
                ctx.core(),
                pane_key,
                LayoutCellKind::LAYOUT_TOPBOTTOM,
                height as u32,
            ) {
                let error = Error::from(CommandError::ArgumentsSizeRefused {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        } else {
            WindowResizes::new(ctx.core()).resize_pane_to(
                pane_key,
                LayoutCellKind::LAYOUT_TOPBOTTOM,
                height as u32,
            );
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
        if floating {
            if flag == b'L' || flag == b'U' {
                opposite = true;
            }
            if let Err(cause) = layout_resize_floating_pane(core, pane_key, kind, adjustment, opposite) {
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
            layout_resize_pane(core, pane_key, kind, adjustment, true);
        }
    }
    if let Some(cell) = layout_cell {
        core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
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
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(&mouse));
    let Some((pane_key, session_key, mouse_winlink)) = target else {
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
        pane.is_floating(window.layout())
    });
    let callback = if floating {
        cmd_resize_pane_mouse_resize_move_floating
    } else {
        cmd_resize_pane_mouse_resize_tiled
    };
    if floating {
        core.windows()
            .redraw_active_switch(window_key, pane_key);
        core.windows()
            .set_active_pane(window_key, pane_key, true);
    }
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .expect("resize client is registered")
            .tty_mut()
            .set_drag_update(Some(callback));
    });
    callback(core, client_key, &mouse);
    Ok(CmdFlow::Normal)
}
fn cmd_resize_pane_mouse_resize_move_floating(core: &CoreState, client: ClientKey, mouse: &MouseEvent) {
    let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(mouse));
    let Some((pane_key, _, winlink)) = target else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is registered")
                .tty_mut()
                .set_drag_update(None);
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
        let position = pane.position();
        let size = pane.size();
        let mut left = position.x - 1;
        let mut right = position.x + size.width as i32;
        if pane.reserves_scrollbar(window, registry) {
            let scrollbar = pane
                .scrollbar_style()
                .scrollbar_width()
                + pane
                    .scrollbar_style()
                    .scrollbar_pad();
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
        }
        (
            window_key,
            cell,
            window
                .layout()
                .geometry(cell),
            position.y,
            size.height as i32,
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
        if mouse.status_at == Some(0) && *row >= mouse.status_lines as i32 {
            *row -= mouse.status_lines as i32;
        } else if let Some(status_at) = mouse.bottom_status_row()
            && *row >= status_at as i32
        {
            *row = status_at as i32 - 1;
        }
    }
    let (width, height, offset_x, offset_y) = if (last_x == left || last_x == left + 1) && last_y == pane_y - 1 {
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
        ((geometry.sx as i32 + (last_x - x)).max(MIN_PANE_SIZE as i32), y - geometry.yoff, x + 1, geometry.yoff)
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
        return;
    };
    if width < MIN_PANE_SIZE as i32 || height < MIN_PANE_SIZE as i32 {
        return;
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("resized window is registered")
            .layout_mut()
            .set_size(cell, width as u32, height as u32, offset_x, offset_y);
    });
    layout_fix_panes(core, window_key, None);
    ServerActions::new(core).redraw_window(window_key);
    ServerActions::new(core).redraw_window_borders(window_key);
}
fn cmd_resize_pane_mouse_resize_tiled(core: &CoreState, client: ClientKey, mouse: &MouseEvent) {
    let window = core.with_registry(|registry| {
        let (winlink, _) = TargetFinder::new(registry).mouse_window_target(mouse)?;
        registry
            .winlink(winlink)
            .and_then(WinLink::window_key)
    });
    let Some(window_key) = window else {
        core.with_registry_mut(|registry| {
            registry
                .client_mut(client)
                .expect("drag client is registered")
                .tty_mut()
                .set_drag_update(None);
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
        if mouse.status_at == Some(0) && *row >= mouse.status_lines {
            *row -= mouse.status_lines;
        } else if let Some(status_at) = mouse.bottom_status_row()
            && *row >= status_at
        {
            *row = status_at - 1;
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
    let mut resized = false;
    for cell in cells {
        let kind = core.with_registry(|registry| {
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

    mod failures {
        use super::*;
        use crate::command::cmd::{CmdList, CmdListPrint};
        use crate::command::cmd_queue::{cmdq_get_command, cmdq_next};
        use crate::config::options::OptionDef;
        use crate::geometry::Size;

        /// Runs a real queued command against linked panes without starting a pane process.
        fn check_messages(cases: &[(&[u8], &[u8])], floating: bool, size: Size) {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let (window, pane, _) =
                    crate::mux::layout::test_support::split_window(&core, size.width, size.height);
                let session = crate::app::server_client::test_support::session(&core, b"layout-errors");
                let link = core.with_registry_mut(|registry| {
                    let link = registry
                        .winlinks_mut()
                        .add_winlink(session, 0)
                        .unwrap();
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    let _ = registry.index_pane(pane);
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
                core.windows()
                    .set_link_window(link, window);
                core.global_options()
                    .borrow_mut()
                    .set_default(&core, OptionDef::find(b"message-limit").unwrap());
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                crate::config::cfg::test_support::finish_loading(&mut driver.io_context());
                for &(command, expected) in cases {
                    let list = CmdList::parse(&core, command, None)
                        .unwrap_or_else(|_| panic!("invalid command fixture: {command:?}"));
                    let printed = list.print(CmdListPrint::empty());
                    core.command_queues()
                        .append(None, cmdq_get_command(list, None));
                    let message_count = ServerActions::new(&core)
                        .messages_newest_first()
                        .len();
                    let before = core.with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        (pane.size(), pane.position())
                    });

                    // When
                    assert_eq!(cmdq_next(None, &mut driver.io_context()), 1);

                    // Then
                    let messages = ServerActions::new(&core).messages_newest_first();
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
                    core.with_registry(|registry| {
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
                    (b"resize-pane -t layout-errors:0.0 -y bad", b"height invalid"),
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

    mod mouse_targets {
        use super::*;

        /// Given an invalid mouse report, when a drag continues, then both resize callbacks clear the drag.
        #[test]
        fn invalid_reports_stop_tiled_and_floating_drags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = crate::app::server_client::test_support::register_test_client(&core, b"resize");
            let mouse = MouseEvent::default();
            for callback in [cmd_resize_pane_mouse_resize_tiled, cmd_resize_pane_mouse_resize_move_floating] {
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_drag_update(Some(callback));
                });
                // When
                callback(&core, client, &mouse);
                // Then
                assert!(
                    core.with_registry(|registry| registry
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
}
