use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::server_client_remove_pane;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{PaneKey, WindowKey};

use crate::mux::window::{
    window_fire_pane_moved, window_pane_resize, window_pop_zoom, window_push_zoom, window_set_active_pane,
};
use crate::ui::screen_redraw::redraw_invalidate_scene;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_swap_pane_entry: CommandEntry = CommandEntry {
    name: c"swap-pane",
    alias: Some(c"swapp"),
    args: ArgumentParseSpec {
        template: c"dDs:t:UZ",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dDUZ] [-s src-pane] [-t dst-pane]",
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
    exec: cmd_swap_pane_exec,
};
fn tiled_neighbor(core: &CoreState, window_key: WindowKey, pane_key: PaneKey, forward: bool) -> PaneKey {
    core.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("target window is registered");
        let count = window
            .panes
            .len();
        let start = window
            .panes
            .iter()
            .position(|&key| key == pane_key)
            .expect("target pane is in window");
        for distance in 1..=count {
            let index = if forward {
                (start + distance) % count
            } else {
                (start + count - distance) % count
            };
            let key = window.panes[index];
            let pane = registry
                .pane(key)
                .expect("window pane is registered");
            let cell = pane
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout
                .is_tiled(cell)
            {
                return key;
            }
        }
        unreachable!("the nonfloating target is a tiled pane")
    })
}
fn cmd_swap_pane_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let source = ctx.source();
    let target = ctx.target();
    let mut source_window = source
        .window_key()
        .expect("source window");
    let destination_window = target
        .window_key()
        .expect("destination window");
    let mut source_pane = source
        .pane_key()
        .expect("source pane");
    let destination_pane = target
        .pane_key()
        .expect("destination pane");
    let (source_index, destination_index, modal) = core.with_registry(|registry| {
        let source_window = registry
            .window(source_window)
            .expect("source window");
        let destination_window = registry
            .window(destination_window)
            .expect("destination window");
        (
            registry
                .winlink(
                    source
                        .winlink_key()
                        .expect("source winlink"),
                )
                .expect("source winlink")
                .idx,
            registry
                .winlink(
                    target
                        .winlink_key()
                        .expect("destination winlink"),
                )
                .expect("destination winlink")
                .idx,
            source_window.modal_key() == Some(source_pane)
                || destination_window.modal_key() == Some(destination_pane),
        )
    });
    if modal {
        ctx.error_fmt(|message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    let actions = ServerActions::new(core);
    if window_push_zoom(core, destination_window, false, arguments.flag_count(b'Z') != 0) {
        actions.redraw_window(destination_window);
    }
    if arguments.flag_count(b'D') != 0 || arguments.flag_count(b'U') != 0 {
        let forward = arguments.flag_count(b'D') != 0;
        let floating = core.with_registry(|registry| {
            let pane = registry
                .pane(destination_pane)
                .expect("destination pane");
            let window = registry
                .window(destination_window)
                .expect("destination window");
            pane.is_floating(&window.layout)
        });
        if floating {
            ctx.error_fmt(|message| {
                message.bytes(if forward {
                    b"cannot swap down on floating pane"
                } else {
                    b"cannot swap up on floating pane"
                })
            });
            return Err(CmdError);
        }
        source_window = destination_window;
        source_pane = tiled_neighbor(core, destination_window, destination_pane, forward);
    }
    if source_window != destination_window
        && window_push_zoom(core, source_window, false, arguments.flag_count(b'Z') != 0)
    {
        actions.redraw_window(source_window);
    }
    if source_pane != destination_pane {
        let (source_id, destination_id) = core.with_registry(|registry| {
            (
                registry
                    .pane(source_pane)
                    .expect("source pane")
                    .id,
                registry
                    .pane(destination_pane)
                    .expect("destination pane")
                    .id,
            )
        });
        server_client_remove_pane(core, source_id);
        server_client_remove_pane(core, destination_id);

        // Commit membership and layout cells before resize and focus callbacks.
        let (source_size, destination_size, source_position) = core.with_registry_mut(|registry| {
            let source = registry
                .pane(source_pane)
                .expect("source pane");
            let source_cell = source.layout_cell();
            let source_position = (source.xoff, source.yoff);
            let source_size = crate::geometry::Size {
                width: source.sx,
                height: source.sy,
            };
            let destination = registry
                .pane(destination_pane)
                .expect("destination pane");
            let destination_cell = destination.layout_cell();
            let destination_position = (destination.xoff, destination.yoff);
            let destination_size = crate::geometry::Size {
                width: destination.sx,
                height: destination.sy,
            };

            for (window_key, from, to) in [
                (source_window, source_pane, destination_pane),
                (destination_window, destination_pane, source_pane),
            ] {
                let window = registry
                    .window_mut(window_key)
                    .expect("swap window");
                for order in [&mut window.panes, &mut window.z_order] {
                    let index = order
                        .iter()
                        .position(|&key| key == from)
                        .expect("ordered swap pane");
                    if source_window == destination_window {
                        let other = order
                            .iter()
                            .position(|&key| key == to)
                            .expect("ordered swap pane");
                        order.swap(index, other);
                    } else {
                        order[index] = to;
                    }
                }
                if source_window == destination_window {
                    break;
                }
            }
            let changed =
                crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED;
            let source = registry
                .pane_mut(source_pane)
                .expect("source pane");
            source.window = Some(destination_window);
            source
                .flags
                .insert(changed);
            source.set_layout_cell(destination_cell);
            (source.xoff, source.yoff) = destination_position;
            let destination = registry
                .pane_mut(destination_pane)
                .expect("destination pane");
            destination.window = Some(source_window);
            destination
                .flags
                .insert(changed);
            destination.set_layout_cell(source_cell);
            if let Some(cell) = source_cell {
                registry
                    .window_mut(source_window)
                    .expect("source window")
                    .layout
                    .set_pane(cell, Some(destination_pane));
            }
            if let Some(cell) = destination_cell {
                registry
                    .window_mut(destination_window)
                    .expect("destination window")
                    .layout
                    .set_pane(cell, Some(source_pane));
            }
            (source_size, destination_size, source_position)
        });
        window_pane_resize(core, source_pane, destination_size);
        core.with_registry_mut(|registry| {
            let destination = registry
                .pane_mut(destination_pane)
                .expect("destination pane");
            (destination.xoff, destination.yoff) = source_position;
        });
        window_pane_resize(core, destination_pane, source_size);
        if arguments.flag_count(b'd') == 0 {
            window_set_active_pane(core, source_window, destination_pane, true);
            if source_window != destination_window {
                window_set_active_pane(core, destination_window, source_pane, true);
            }
        } else {
            // The second check observes the first selection, including a same-window swap.
            for (window, previous, replacement) in [
                (source_window, source_pane, destination_pane),
                (destination_window, destination_pane, source_pane),
            ] {
                let active = core.with_registry(|registry| {
                    registry
                        .window(window)
                        .expect("swap window")
                        .active_key()
                });
                if active == Some(previous) {
                    window_set_active_pane(core, window, replacement, true);
                }
            }
        }
        if source_window != destination_window {
            core.with_registry_mut(|registry| {
                let mut windows = registry.window_registry_mut();
                windows.remove_pane_history(source_window, source_pane);
                windows.remove_pane_history(destination_window, destination_pane);
            });
            // Reading pane-colours has no callback; retain the existing application overrides while changing parents.
            for pane in [source_pane, destination_pane] {
                let mut palette = core.with_registry_mut(|registry| {
                    std::mem::take(
                        &mut registry
                            .pane_mut(pane)
                            .expect("moved pane")
                            .palette,
                    )
                });
                palette.update_from_options(core, crate::config::options::OptionOwner::Pane(pane));
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane)
                        .expect("moved pane")
                        .palette = palette
                });
            }
            layout_fix_panes(core, source_window, None);
            core.with_registry_mut(|registry| {
                redraw_invalidate_scene(
                    registry
                        .window_mut(source_window)
                        .expect("source window"),
                )
            });
            actions.redraw_window(source_window);
        }
        layout_fix_panes(core, destination_window, None);
        core.with_registry_mut(|registry| {
            redraw_invalidate_scene(
                registry
                    .window_mut(destination_window)
                    .expect("destination window"),
            )
        });
        actions.redraw_window(destination_window);
        if source_window != destination_window {
            window_fire_pane_moved(
                core,
                source_pane,
                source_window,
                source_index,
                destination_window,
                destination_index,
            );
            window_fire_pane_moved(
                core,
                destination_pane,
                destination_window,
                destination_index,
                source_window,
                source_index,
            );
        }
        Events::new(core)
            .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, source_window)));
        if source_window != destination_window {
            Events::new(core)
                .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, destination_window)));
        }
    }
    if window_pop_zoom(core, source_window) {
        actions.redraw_window(source_window);
    }
    if source_window != destination_window && window_pop_zoom(core, destination_window) {
        actions.redraw_window(destination_window);
    }
    Ok(CmdFlow::Normal)
}
