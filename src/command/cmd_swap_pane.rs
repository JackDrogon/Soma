use crate::app::core::CoreState;
use crate::app::server_actions::ServerActions;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{PaneKey, WindowKey};

use crate::mux::window::{window_fire_pane_moved, window_pane_resize};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SWAP_PANE_ENTRY: CommandEntry = CommandEntry {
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
            .panes()
            .len();
        let start = window
            .panes()
            .iter()
            .position(|&key| key == pane_key)
            .expect("target pane is in window");
        for distance in 1..=count {
            let index = if forward {
                (start + distance) % count
            } else {
                (start + count - distance) % count
            };
            let key = window.panes()[index];
            let pane = registry
                .pane(key)
                .expect("window pane is registered");
            let cell = pane
                .layout_cell()
                .expect("pane must have a layout cell");
            if window
                .layout()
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
                .index(),
            registry
                .winlink(
                    target
                        .winlink_key()
                        .expect("destination winlink"),
                )
                .expect("destination winlink")
                .index(),
            source_window.modal_key() == Some(source_pane)
                || destination_window.modal_key() == Some(destination_pane),
        )
    });
    if modal {
        ctx.error_fmt(|message| message.bytes(b"pane is modal"));
        return Err(CmdError);
    }
    let actions = ServerActions::new(core);
    if core
        .windows()
        .push_zoom(destination_window, false, arguments.flag_count(b'Z') != 0)
    {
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
            pane.is_floating(window.layout())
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
        && core
            .windows()
            .push_zoom(source_window, false, arguments.flag_count(b'Z') != 0)
    {
        actions.redraw_window(source_window);
    }
    if source_pane != destination_pane {
        let (source_id, destination_id) = core.with_registry(|registry| {
            (
                registry
                    .pane(source_pane)
                    .expect("source pane")
                    .id(),
                registry
                    .pane(destination_pane)
                    .expect("destination pane")
                    .id(),
            )
        });
        actions.remove_pane(source_id);
        actions.remove_pane(destination_id);

        // Commit membership and layout cells before resize and focus callbacks.
        let (source_size, destination_size, source_position) = core.with_registry_mut(|registry| {
            let source = registry
                .pane(source_pane)
                .expect("source pane");
            let source_cell = source.layout_cell();
            let source_position = source.position();
            let source_size = source.size();
            let destination = registry
                .pane(destination_pane)
                .expect("destination pane");
            let destination_cell = destination.layout_cell();
            let destination_position = destination.position();
            let destination_size = destination.size();

            for (window_key, from, to) in [
                (source_window, source_pane, destination_pane),
                (destination_window, destination_pane, source_pane),
            ] {
                let window = registry
                    .window_mut(window_key)
                    .expect("swap window");
                window.swap_panes(from, to);
                if source_window == destination_window {
                    break;
                }
            }
            let changed =
                crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED;
            let source = registry
                .pane_mut(source_pane)
                .expect("source pane");
            source.move_to_window(destination_window);
            source.insert_flags(changed);
            source.set_layout_cell(destination_cell);
            source.set_position(destination_position);
            let destination = registry
                .pane_mut(destination_pane)
                .expect("destination pane");
            destination.move_to_window(source_window);
            destination.insert_flags(changed);
            destination.set_layout_cell(source_cell);
            if let Some(cell) = source_cell {
                registry
                    .window_mut(source_window)
                    .expect("source window")
                    .layout_mut()
                    .set_pane(cell, Some(destination_pane));
            }
            if let Some(cell) = destination_cell {
                registry
                    .window_mut(destination_window)
                    .expect("destination window")
                    .layout_mut()
                    .set_pane(cell, Some(source_pane));
            }
            (source_size, destination_size, source_position)
        });
        window_pane_resize(core, source_pane, destination_size);
        core.with_registry_mut(|registry| {
            let destination = registry
                .pane_mut(destination_pane)
                .expect("destination pane");
            destination.set_position(source_position);
        });
        window_pane_resize(core, destination_pane, source_size);
        if arguments.flag_count(b'd') == 0 {
            core.windows()
                .set_active_pane(source_window, destination_pane, true);
            if source_window != destination_window {
                core.windows()
                    .set_active_pane(destination_window, source_pane, true);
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
                    core.windows()
                        .set_active_pane(window, replacement, true);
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
                        registry
                            .pane_mut(pane)
                            .expect("moved pane")
                            .colour_palette_mut(),
                    )
                });
                palette.update_from_options(core, crate::config::options::OptionOwner::Pane(pane));
                core.with_registry_mut(|registry| {
                    *registry
                        .pane_mut(pane)
                        .expect("moved pane")
                        .colour_palette_mut() = palette
                });
            }
            layout_fix_panes(core, source_window, None);
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(source_window)
                    .expect("source window")
                    .bump_redraw_scene_generation()
            });
            actions.redraw_window(source_window);
        }
        layout_fix_panes(core, destination_window, None);
        core.with_registry_mut(|registry| {
            registry
                .window_mut(destination_window)
                .expect("destination window")
                .bump_redraw_scene_generation()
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
    if core
        .windows()
        .pop_zoom(source_window)
    {
        actions.redraw_window(source_window);
    }
    if source_window != destination_window
        && core
            .windows()
            .pop_zoom(destination_window)
    {
        actions.redraw_window(destination_window);
    }
    Ok(CmdFlow::Normal)
}
