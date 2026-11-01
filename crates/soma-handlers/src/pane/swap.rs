use std::mem;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_config::options::option_owner::OptionOwner;
use soma_config::palette;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_events::payload::window_notifications::pane_moved_notification;
use soma_kernel::error;
use soma_kernel::error::{Error, MuxError};
use soma_kernel::geometry::{Point, Size};
use soma_kernel::model_key::{PaneKey, WindowKey};
use soma_kernel::queue_item::QueueFlow;
use soma_language::args::Args;
use soma_language::command::Command;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::window::panes::Panes;
use soma_server::layout_fix::{fix_panes, resize_pane};
use soma_server::server_actions::ServerActions;
use soma_server::{event_dispatch, pane_selection, window_zoom};

pub(crate) const CMD_SWAP_PANE_EXEC: CmdExec = cmd_swap_pane_exec;
/// Finds the next/previous tiled pane in cyclic pane order, skipping floating panes.
/// The registered starting pane must be tiled, guaranteeing at least itself as a match.
/// # Panics
/// The window, its pane order and each tiled candidate's layout cell must remain registered.
fn tiled_neighbor(registry: &ModelRegistry, window_key: WindowKey, pane_key: PaneKey, forward: bool) -> PaneKey {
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
}
/// Executes `swap-pane`, port of `cmd_swap_pane_exec()` in `cmd-swap-pane.c`.
/// Swaps `-s`/`-t` membership and geometry, or uses a tiled neighbor (`-D`/`-U`); `-d` controls active
/// selection and `-Z` zoom restoration. Reports modal/floating-neighbor failures, commits membership
/// before resize callbacks, then redraws and emits move/layout notifications.
/// # Panics
/// Both resolved targets and their model/screen records must remain live across command effects.
/// # Errors
/// Reports modal targets before zoom changes, or floating directional targets after destination unzoom.
fn cmd_swap_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    // Step 1: freeze original link indexes, reject modal targets, then resolve directional zoom policy.
    let mut targets = swap_targets(ctx)?;
    prepare_swap_direction(ctx, arguments, &mut targets)?;
    let command_pack = ctx.command_borrow();
    let actions = ServerActions::new(command_pack.server());
    if targets.source_window != targets.destination_window
        && window_zoom::push_zoom(
            command_pack.server(),
            targets.source_window,
            false,
            arguments.flag_count(b'Z') != 0,
        )
    {
        actions.redraw_window(targets.source_window);
    }

    // Step 2: commit membership before resize/focus callbacks, then publish the resulting layouts.
    if targets.source_pane != targets.destination_pane {
        swap_pane_geometry(ctx, &targets);
        select_swapped_panes(ctx, arguments, &targets);
        redraw_swapped_panes(ctx, &targets);
        notify_swapped_panes(ctx, &targets);
    }

    // Step 3: even a same-pane no-op restores source zoom before destination zoom.
    if window_zoom::pop_zoom(command_pack.server(), targets.source_window) {
        actions.redraw_window(targets.source_window);
    }
    if targets.source_window != targets.destination_window
        && window_zoom::pop_zoom(command_pack.server(), targets.destination_window)
    {
        actions.redraw_window(targets.destination_window);
    }
    Ok(QueueFlow::Normal)
}

/// Non-owning identities for one C `cmd_swap_pane_exec()` dispatch.
/// Directional resolution replaces only the source window/pane; link indexes remain the original snapshot.
struct SwapTargets {
    source_window: WindowKey,
    source_pane: PaneKey,
    destination_window: WindowKey,
    destination_pane: PaneKey,
    /// Original `-s` link index, retained even when `-D`/`-U` chooses another source pane.
    source_index: i32,
    destination_index: i32,
}

/// Snapshots the C `cmd_swap_pane_exec()` targets before any zoom or directional effects.
/// # Panics
/// Both resolved targets and their links/windows must remain registered.
/// # Errors
/// Reports the modal guard once before any mutation.
fn swap_targets(ctx: &CmdCtx<'_, '_>) -> error::Result<SwapTargets> {
    let command = ctx.command_borrow();
    let source = ctx.source();
    let target = ctx.target();
    let source_window = source
        .window_key()
        .expect("source window");
    let destination_window = target
        .window_key()
        .expect("destination window");
    let source_pane = source
        .pane_key()
        .expect("source pane");
    let destination_pane = target
        .pane_key()
        .expect("destination pane");
    let (source_index, destination_index, modal) = command
        .mux()
        .with_registry(|registry| {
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
        let error = Error::from(MuxError::PaneModal);
        ctx.report(&error);
        return Err(error);
    }
    Ok(SwapTargets {
        source_window,
        source_pane,
        destination_window,
        destination_pane,
        source_index,
        destination_index,
    })
}

/// Applies destination zoom and tiled-neighbor selection from C `cmd_swap_pane_exec()`.
/// The original source index is deliberately not replaced by a directional neighbor's index.
/// # Panics
/// The destination pane/window and its tiled neighbors must remain registered.
/// # Errors
/// Reports a floating directional refusal, then restores destination zoom before returning it.
fn prepare_swap_direction(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    targets: &mut SwapTargets,
) -> error::Result<()> {
    let command = ctx.command_borrow();
    let destination_window = targets.destination_window;
    let destination_pane = targets.destination_pane;
    let actions = ServerActions::new(command.server());
    if window_zoom::push_zoom(command.server(), destination_window, false, arguments.flag_count(b'Z') != 0) {
        actions.redraw_window(destination_window);
    }
    if arguments.flag_count(b'D') != 0 || arguments.flag_count(b'U') != 0 {
        let forward = arguments.flag_count(b'D') != 0;
        let floating = command
            .mux()
            .with_registry(|registry| {
                let pane = registry
                    .pane(destination_pane)
                    .expect("destination pane");
                let window = registry
                    .window(destination_window)
                    .expect("destination window");
                pane.is_floating(window.layout())
            });
        if floating {
            let error = Error::from(MuxError::PaneFloatingSwap {
                down: forward,
            });
            ctx.report(&error);
            if window_zoom::pop_zoom(command.server(), destination_window) {
                actions.redraw_window(destination_window);
            }
            return Err(error);
        }
        targets.source_window = destination_window;
        targets.source_pane = command
            .mux()
            .with_registry(|registry| tiled_neighbor(registry, destination_window, destination_pane, forward));
    }
    Ok(())
}

/// Removes client pane references and swaps geometry in C `cmd_swap_pane_exec()` order.
/// Membership/cell ownership is committed before resizing the source; the destination position changes afterward.
/// # Panics
/// Both distinct panes, their windows and their screen/process companions must remain live.
fn swap_pane_geometry(ctx: &CmdCtx<'_, '_>, targets: &SwapTargets) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let (source_pane, destination_pane) = (targets.source_pane, targets.destination_pane);
    let actions = ServerActions::new(command.server());
    let (source_id, destination_id) = mux.with_registry(|registry| {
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

    let (source_size, destination_size, source_position) = commit_swap_membership(ctx, targets);
    for pane in [source_pane, destination_pane] {
        Panes::new(mux).refresh_emulator_settings(pane);
    }
    resize_pane(command.server(), source_pane, destination_size);
    mux.with_registry_mut(|registry| {
        let destination = registry
            .pane_mut(destination_pane)
            .expect("destination pane");
        destination.set_position(source_position);
    });
    resize_pane(command.server(), destination_pane, source_size);
}

/// Commits pane order, parents and layout cells from C `cmd_swap_pane_exec()` without callbacks.
/// Returns the old sizes/position so the caller preserves the interleaved resize/position order.
/// # Panics
/// Both panes and their order/cell entries must remain live in the supplied windows.
fn commit_swap_membership(ctx: &CmdCtx<'_, '_>, targets: &SwapTargets) -> (Size, Size, Point<i32>) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let (source_window, destination_window) = (targets.source_window, targets.destination_window);
    let (source_pane, destination_pane) = (targets.source_pane, targets.destination_pane);
    mux.with_registry_mut(|registry| {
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

        for (window_key, from, to) in
            [(source_window, source_pane, destination_pane), (destination_window, destination_pane, source_pane)]
        {
            let window = registry
                .window_mut(window_key)
                .expect("swap window");
            window.swap_panes(from, to);
            if source_window == destination_window {
                break;
            }
        }
        let source = registry
            .pane_mut(source_pane)
            .expect("source pane");
        source.move_to_window(destination_window);
        mux.screens()
            .mark_style_changed(source_pane, true);
        source.set_layout_cell(destination_cell);
        source.set_position(destination_position);
        let destination = registry
            .pane_mut(destination_pane)
            .expect("destination pane");
        destination.move_to_window(source_window);
        mux.screens()
            .mark_style_changed(destination_pane, true);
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
    })
}

/// Applies active-pane policy from C `cmd_swap_pane_exec()` after both resize callbacks.
/// Detached same-window swaps intentionally let the second check observe the first selection.
/// # Panics
/// Both windows and the swapped panes must remain live across selection callbacks.
fn select_swapped_panes(ctx: &CmdCtx<'_, '_>, arguments: &Args, targets: &SwapTargets) {
    let command = ctx.command_borrow();
    let (source_window, destination_window) = (targets.source_window, targets.destination_window);
    let (source_pane, destination_pane) = (targets.source_pane, targets.destination_pane);
    if arguments.flag_count(b'd') == 0 {
        pane_selection::set_active_pane(command.server(), source_window, destination_pane, true);
        if source_window != destination_window {
            pane_selection::set_active_pane(command.server(), destination_window, source_pane, true);
        }
    } else {
        // The second check observes the first selection, including a same-window swap.
        for (window, previous, replacement) in
            [(source_window, source_pane, destination_pane), (destination_window, destination_pane, source_pane)]
        {
            let active = command
                .mux()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .expect("swap window")
                        .active_key()
                });
            if active == Some(previous) {
                pane_selection::set_active_pane(command.server(), window, replacement, true);
            }
        }
    }
}

/// Refreshes history, inherited palettes and layouts from C `cmd_swap_pane_exec()` after selection.
/// Source redraw precedes destination fixes; no palette borrow crosses an option read or callback.
/// # Panics
/// Both panes, screen records and windows must remain registered.
fn redraw_swapped_panes(ctx: &CmdCtx<'_, '_>, targets: &SwapTargets) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let clients = command.clients();
    let actions = ServerActions::new(command.server());
    let (source_window, destination_window) = (targets.source_window, targets.destination_window);
    let (source_pane, destination_pane) = (targets.source_pane, targets.destination_pane);
    if source_window != destination_window {
        mux.with_registry_mut(|registry| {
            let mut windows = registry.window_registry_mut();
            windows.remove_pane_history(source_window, source_pane);
            windows.remove_pane_history(destination_window, destination_pane);
        });
        // Reading pane-colours has no callback; retain the existing application overrides while changing parents.
        for pane in [source_pane, destination_pane] {
            let mut palette = mux
                .screens()
                .with_pane_mut(pane, |screens| mem::take(screens.colour_palette_mut()))
                .expect("moved pane screens are registered");
            clients
                .options()
                .at(OptionOwner::Pane(pane))
                .with_entry(palette::PANE_COLOURS, |entry| {
                    palette::update_palette(&mut palette, entry);
                });
            mux.screens()
                .with_pane_mut(pane, |screens| *screens.colour_palette_mut() = palette)
                .expect("moved pane screens are registered");
        }
        fix_panes(command.server(), source_window, None);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(source_window)
                .expect("source window")
                .bump_redraw_scene_generation()
        });
        actions.redraw_window(source_window);
    }
    fix_panes(command.server(), destination_window, None);
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(destination_window)
            .expect("destination window")
            .bump_redraw_scene_generation()
    });
    actions.redraw_window(destination_window);
}

/// Emits C `cmd_swap_pane_exec()` move notifications before layout notifications and zoom restoration.
/// Events resolve live model state only after all preceding redraw/fix effects have completed.
/// # Panics
/// Both windows and panes must remain live until their notification point.
fn notify_swapped_panes(ctx: &CmdCtx<'_, '_>, targets: &SwapTargets) {
    let command = ctx.command_borrow();
    let (source_window, destination_window) = (targets.source_window, targets.destination_window);
    let (source_pane, destination_pane) = (targets.source_pane, targets.destination_pane);
    let (source_index, destination_index) = (targets.source_index, targets.destination_index);
    if source_window != destination_window {
        let notification = pane_moved_notification(
            command.mux(),
            source_pane,
            source_window,
            source_index,
            destination_window,
            destination_index,
        );
        event_dispatch::fire(command.server(), notification);
        let notification = pane_moved_notification(
            command.mux(),
            destination_pane,
            destination_window,
            destination_index,
            source_window,
            source_index,
        );
        event_dispatch::fire(command.server(), notification);
    }
    event_dispatch::fire(
        command.server(),
        Notification::WindowLayoutChanged(NotificationData::for_window(command.mux(), source_window)),
    );
    if source_window != destination_window {
        event_dispatch::fire(
            command.server(),
            Notification::WindowLayoutChanged(NotificationData::for_window(command.mux(), destination_window)),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn floating_direction_refusals_restore_only_requested_zoom() {
        use soma_command::{parser, queue};
        use soma_mux::window;
        use soma_queue::queue_item_batch;
        use soma_server::{session_links, window_zoom};
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, _, floating) = root::split_window(&core, 81, 24);
            mux.with_registry_mut(|registry| {
                let cell = registry
                    .pane(floating)
                    .unwrap()
                    .layout_cell()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .layout_mut()
                    .set_floating(cell, true);
            });
            let session = clients::session(&core, b"swap-error");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
            for (flags, zoomed, message) in [
                ("-DZ", true, b"cannot swap down on floating pane".as_slice()),
                ("-UZ", true, b"cannot swap up on floating pane".as_slice()),
                ("-D", false, b"cannot swap down on floating pane".as_slice()),
            ] {
                window_zoom::zoom(core.server_borrow(), floating);
                let command = format!("swap-pane -s swap-error:0.0 -t swap-error:0.1 {flags}");
                let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(None, queue_item_batch::cmdq_get_command(list, None));
                assert_eq!(queue::queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                mux.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(window::flags::WindowFlags::ZOOMED),
                        zoomed
                    );
                    assert_eq!(
                        registry
                            .pane(floating)
                            .unwrap()
                            .flags()
                            .contains(window::flags::PaneFlags::ZOOMED),
                        zoomed
                    );
                });
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    [b"message: ".as_slice(), message].concat()
                );
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
