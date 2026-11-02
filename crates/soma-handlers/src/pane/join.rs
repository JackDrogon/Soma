use std::{mem, ptr};

use bstr::BString;
use soma_cell::border::PaneBorderLines;
use soma_cell::geometry::Size;
use soma_command::args;
use soma_command::args::args::CommandLayoutArguments;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::FindState;
use soma_config::options::option_owner::OptionOwner;
use soma_config::palette::{PANE_COLOURS, update_palette};
use soma_error::error;
use soma_error::error::{CommandError, Error, MuxError, NumberArgument, NumberRefusal};
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_events::payload::window_notifications::pane_moved_notification;
use soma_id::model_key::{LayoutNodeKey, PaneKey, WindowKey};
use soma_id::queue_item::QueueFlow;
use soma_interaction::drag::cmd_join_pane_mouse_move;
use soma_language::args::Args;
use soma_language::catalogue::pane::CMD_MOVE_PANE_ENTRY;
use soma_language::command::Command;
use soma_language::number::parse_number;
use soma_language::target::FindFlags;
use soma_mux::layout::layout_tree::{allocate_tiled_split, layout_insert_tile, parse_tiled_split};
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::flags::WindowFlags;
use soma_mux::window::layout_types::LayoutGeometry;
use soma_mux::window::panes::Panes;
use soma_mux::window::window_registry_mut::WindowRegistryMut;
use soma_mux::window::windows::Windows;
use soma_server::layout_fix::{self, fix_panes};
use soma_server::server_actions::ServerActions;
use soma_server::window_resizes::WindowResizes;
use soma_server::{event_dispatch, pane_selection, session_links, window_zoom};
use soma_tty::client_tty::tty::DragAction;

pub(crate) const CMD_JOIN_PANE_EXEC: CmdExec = cmd_join_pane_exec;
/// Ports `cmd_join_pane_place()` from `cmd-join-pane.c`.
/// Places an existing floating target at a named window-relative position or z-order position,
/// then invalidates the scene, notifies, and redraws. Unknown position names are reported as errors.
/// # Panics
/// The resolved floating pane, its window and layout cell must remain live.
/// # Errors
/// Reports an unknown position without changing geometry or emitting layout events.
fn cmd_join_pane_place(ctx: &CmdCtx<'_, '_>, position: &[u8]) -> CmdResult {
    // Step 1: snapshot geometry before resolving a position that may change stacking.
    let command = ctx.command_borrow();
    let mux = command.mux();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("floating target window key");
    let pane_key = target
        .pane_key()
        .expect("floating target pane key");
    let (cell, geometry, width, height) = mux.with_registry(|registry| {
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
    // Step 2: resolve named placement, including z-order changes, before committing offsets.
    let (xoff, yoff) = floating_position(ctx, position, pane_key, geometry, width, height)?;
    if xoff != geometry.xoff || yoff != geometry.yoff {
        mux.with_registry_mut(|registry| {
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
        fix_panes(command.server(), window_key, None);
    }
    // Step 3: even unchanged placements invalidate and notify, matching the C command.
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("floating target window disappeared")
            .bump_redraw_scene_generation();
    });
    cmd_join_pane_notify_layout(ctx, target);
    ServerActions::new(command.server()).redraw_window(window_key);
    Ok(QueueFlow::Normal)
}

/// Resolves the named-position phase of `cmd_join_pane_place()`; no geometry is committed here.
/// Port of its C position dispatch, using a match instead of string comparisons.
/// Z-order names mutate stacking immediately and retain the snapshotted offsets.
/// # Panics
/// The floating pane and its z-order neighbors must remain registered.
/// # Errors
/// Reports unrecognized position bytes exactly once.
fn floating_position(
    ctx: &CmdCtx<'_, '_>,
    position: &[u8],
    pane_key: PaneKey,
    geometry: LayoutGeometry,
    width: i32,
    height: i32,
) -> error::Result<(i32, i32)> {
    let command = ctx.command_borrow();
    let pane_width = geometry.sx as i32;
    let pane_height = geometry.sy as i32;
    let border =
        i32::from(Panes::new(command.mux()).pane_border_lines(pane_key) != PaneBorderLines::PANE_LINES_NONE);
    Ok(match position {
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
    })
}

/// Emits a layout-change payload using the target window's current resolved state.
/// Requires a live target window; the event is fired after the layout mutation is complete.
fn cmd_join_pane_notify_layout(ctx: &CmdCtx<'_, '_>, target: &FindState) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let window = target
        .window_key()
        .expect("layout target window key");
    let mut event_target = FindState::default();
    mux.with_registry(|registry| event_target.fill_from_window(registry, window, FindFlags::empty()));
    let mut payload = NotificationData::new();
    payload.set_target_keys(mux, event_target.snapshot());
    payload.set_window_key(mux, b"window", window);
    event_dispatch::fire(command.server(), Notification::WindowLayoutChanged(payload));
}
/// Applies named front/back/neighbor z-order movement to a floating target without crossing tiled panes.
/// Returns `false` only for an unrecognized name; recognized boundary moves may leave order unchanged.
fn cmd_join_pane_position_z_order(ctx: &CmdCtx<'_, '_>, position: &[u8]) -> bool {
    let forward = match position {
        b"front" | b"back" => None,
        b"forward" | b"forward-loop" => Some(false),
        b"backward" | b"backward-loop" => Some(true),
        _ => return false,
    };
    let command = ctx.command_borrow();
    let mux = command.mux();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("floating target window key");
    let pane_key = target
        .pane_key()
        .expect("floating target pane key");
    let index = mux.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("floating target window disappeared");
        let forward = forward?;
        let order = window.z_order();
        let start = order
            .iter()
            .position(|&key| key == pane_key)
            .expect("target z entry missing");
        let visible = |&index: &usize| {
            registry
                .pane(order[index])
                .expect("z-order neighbor disappeared")
                .layout_cell()
                .is_some()
        };
        let index = if forward {
            (start + 1..order.len()).find(visible)
        } else {
            (0..start)
                .rev()
                .find(visible)
        }?;
        let neighbor = order[index];
        let pane = registry
            .pane(neighbor)
            .expect("z-order neighbor disappeared");
        if forward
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
        Some(index)
    });
    mux.with_registry_mut(|registry| {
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
/// Ports `cmd_join_pane_move()` from `cmd-join-pane.c` for an already-floating target.
/// Resolves `-X`/`-Y` positions, then applies `-U`/`-D`/`-L`/`-R` offsets; reports numeric failures.
/// Changed coordinates trigger pane fixes, a layout notification, and redraw.
/// # Panics
/// The resolved pane, window and floating layout cell must remain live.
/// # Errors
/// Reports invalid positions before offsets, and offsets in U/D/L/R order.
fn cmd_join_pane_move(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    // Step 1: snapshot the floating cell so argument expansion holds no registry borrow.
    let command = ctx.command_borrow();
    let mux = command.mux();
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("move target pane key");
    let window_key = ctx
        .target()
        .window_key()
        .expect("move target window key");
    let (cell, geometry, size) = mux.with_registry(|registry| {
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
    // Step 2: finish all argument validation before applying either coordinate.
    let (xoff, yoff) = floating_move_offsets(ctx, arguments, pane_key, geometry, size)?;
    // Step 3: unchanged offsets are silent; changed offsets are fixed before notification.
    if xoff != geometry.xoff || yoff != geometry.yoff {
        mux.with_registry_mut(|registry| {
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
        fix_panes(command.server(), window_key, None);
        event_dispatch::fire(
            command.server(),
            Notification::WindowLayoutChanged(NotificationData::for_window(mux, window_key)),
        );
        ServerActions::new(command.server()).redraw_window(window_key);
    }
    Ok(QueueFlow::Normal)
}

/// Computes `cmd_join_pane_move()` coordinates without mutating the floating cell.
/// Port of its C argument phase: absolute X/Y precede U/D/L/R adjustments.
/// # Panics
/// The pane's inherited border option must remain accessible during expansion.
/// # Errors
/// Reports the first numeric position or offset refusal, leaving both coordinates unchanged.
fn floating_move_offsets(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    pane_key: PaneKey,
    geometry: LayoutGeometry,
    size: Size,
) -> error::Result<(i32, i32)> {
    let command = ctx.command_borrow();
    let mut xoff = geometry.xoff;
    let mut yoff = geometry.yoff;
    // This path is entered only for a floating pane, whose own border option applies.
    let options = command
        .formats()
        .options(OptionOwner::Pane(pane_key));
    let lines = PaneBorderLines::from_option(options.number(b"pane-border-lines"));
    let position_error = |refusal: NumberRefusal| {
        let error = Error::from(CommandError::ArgumentsNumber {
            argument: NumberArgument::Position,
            refusal,
        });
        ctx.report(&error);
        error
    };
    if arguments.flag_count(b'X') != 0 {
        xoff = args::args::percentage_and_expand(
            arguments,
            command,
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
        yoff = args::args::percentage_and_expand(
            arguments,
            command,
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
    Ok((xoff, yoff))
}
/// Ports `cmd_join_pane_mouse_update()` from `cmd-join-pane.c`.
/// Starts drag updates for a floating mouse target in the invoking client's session, selects it,
/// and applies the first movement; absent clients, targets, or qualifying floating panes do nothing.
fn cmd_join_pane_mouse_update(ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let command = ctx.command_borrow();
    let mouse = ctx
        .state()
        .mouse_event();
    let Some(client) = ctx.client_key() else {
        return Ok(QueueFlow::Normal);
    };
    let target = command
        .mux()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_pane_target(&mouse)
        });
    let Some((pane, session, winlink)) = target else {
        return Ok(QueueFlow::Normal);
    };
    let window = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients.client(client)?;
            if client.session_key() != Some(session) {
                return None;
            }
            let window_key = models
                .winlink(winlink)?
                .window_key()?;
            let window = models.window(window_key)?;
            models
                .pane(pane)?
                .is_floating(window.layout())
                .then_some(window_key)
        });
    let Some(window) = window else {
        return Ok(QueueFlow::Normal);
    };
    Windows::new(command.mux()).redraw_active_switch(window, pane);
    pane_selection::set_active_pane(command.server(), window, pane, true);
    command
        .clients()
        .with_clients_mut(|clients| {
            clients
                .client_mut(client)
                .expect("drag client is live")
                .tty_mut()
                .set_drag_update(Some(DragAction::JoinMove));
        });
    cmd_join_pane_mouse_move(command, client, &mouse);
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_join_pane_zindex()` from `cmd-join-pane.c`.
/// Validates a nonnegative z index, clamps placement to the floating prefix, then notifies/redraws.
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
    let command = ctx.command_borrow();
    let mux = command.mux();
    let window_key = ctx
        .target()
        .window_key()
        .expect("floating target window key");
    let pane_key = ctx
        .target()
        .pane_key()
        .expect("floating target pane key");
    let index = mux.with_registry(|registry| {
        let window = registry
            .window(window_key)
            .expect("floating target window disappeared");
        let mut index = 0;
        let mut visible_index = 0;
        for key in window.z_order_keys() {
            if key == pane_key {
                continue;
            }
            let pane = registry
                .pane(key)
                .expect("z-order pane disappeared");
            if !window.pane_is_floating_with_hidden(pane) {
                break;
            }
            if pane
                .layout_cell()
                .is_some()
            {
                if visible_index >= z {
                    break;
                }
                visible_index += 1;
            }
            index += 1;
        }
        index
    });
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("floating target window disappeared")
            .move_pane_in_z_order(pane_key, index)
    });
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window_key)
            .expect("floating target window disappeared")
            .bump_redraw_scene_generation();
    });
    cmd_join_pane_notify_layout(ctx, ctx.target());
    ServerActions::new(command.server()).redraw_window(window_key);
    Ok(QueueFlow::Normal)
}
/// Ports `cmd_join_pane_tile()` from `cmd-join-pane.c`.
/// Saves floating geometry before reinserting a tile, moving it behind floating panes, and notifying.
/// Reports non-floating, zoomed, or no-space targets; `-d` leaves the active pane selection unchanged.
/// # Panics
/// The resolved pane, window, layout cell and z-order entry must remain live.
/// # Errors
/// Reports invalid tile candidates or lack of space; saved floating geometry survives a space refusal.
fn cmd_join_pane_tile(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    // Step 1: reject invalid candidates before saving geometry or attempting insertion.
    let command = ctx.command_borrow();
    let mux = command.mux();
    let target = ctx.target();
    let window_key = target
        .window_key()
        .expect("tile window key");
    let pane_key = target
        .pane_key()
        .expect("tile pane key");
    let (cell, geometry) = tile_candidate(ctx)?;
    // Step 2: save the floating rectangle before insertion, including the no-space error path.
    mux.with_registry_mut(|registry| {
        registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared")
            .layout_mut()
            .set_floating_geometry(cell, geometry);
    });
    if !layout_insert_tile(mux, window_key, cell) {
        let error = Error::from(MuxError::LayoutNoSpace);
        ctx.report(&error);
        return Err(error);
    }
    mux.with_registry_mut(|registry| {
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
    // Step 3: select before fixing offsets, then invalidate and publish the tiled layout.
    if arguments.flag_count(b'd') == 0 {
        pane_selection::set_active_pane(command.server(), window_key, pane_key, true);
    }
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        window.fix_layout_offsets();
    });
    fix_panes(command.server(), window_key, None);
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(window_key)
            .expect("tile window disappeared");
        window.bump_redraw_scene_generation();
    });
    event_dispatch::fire(
        command.server(),
        Notification::WindowLayoutChanged(NotificationData::for_window(mux, window_key)),
    );
    ServerActions::new(command.server()).redraw_window(window_key);
    Ok(QueueFlow::Normal)
}

/// Snapshots and validates the retiling candidate from `cmd_join_pane_tile()` without mutations.
/// Port of its C guards; the floating refusal takes precedence over the zoom refusal.
/// # Panics
/// The resolved target and its cell must remain live.
/// # Errors
/// Reports a nonfloating or zoomed candidate once.
fn tile_candidate(ctx: &CmdCtx<'_, '_>) -> error::Result<(LayoutNodeKey, LayoutGeometry)> {
    let command = ctx.command_borrow();
    let (cell, floating, zoomed, geometry) = command
        .mux()
        .with_registry(|registry| {
            let target = ctx.target();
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
    Ok((cell, geometry))
}
/// Executes `join-pane` and `move-pane`, port of `cmd_join_pane_exec()` in `cmd-join-pane.c`.
/// Moves `-s` into a `-t` split using `-b`/`-h`/`-f` and size flags, selecting unless `-d`; move-pane
/// also handles `-M` dragging, floating `-P`/`-z`/position/offset flags, and self-target retiling.
/// Reports modal/same/non-floating/layout failures and fires pane-moved before source-window cleanup
/// and final layout notifications.
/// # Panics
/// Resolved source/destination identities and their pane/screen records must remain live.
/// # Errors
/// Reports the first command refusal in C order; destination layout failure leaves the source attached.
fn cmd_join_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: handle floating-only commands and reject invalid source/target relationships.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mut current = ctx.current_target();
    let target = *ctx.target();
    let source = *ctx.source();
    let destination_index = command_pack
        .mux()
        .with_registry(|registry| {
            target
                .winlink_in(registry)
                .expect("destination winlink disappeared")
                .index()
        });
    if ptr::eq(command.entry(), &CMD_MOVE_PANE_ENTRY)
        && let Some(result) = dispatch_floating_move(ctx, arguments)
    {
        return result;
    }
    if let Some(result) = prepare_join_sources(ctx, arguments, &source, &target) {
        return result;
    }

    // Step 2: reserve the split before detaching, assigning and recolouring the source.
    transfer_joined_pane(ctx, arguments, &source, &target)?;

    // Step 3: selection and pane-moved precede source reclamation and layout notifications.
    finish_joined_pane(ctx, arguments, &source, &target, &mut current, destination_index);
    Ok(QueueFlow::Normal)
}

/// Dispatches the floating-only branches of C `cmd_join_pane_exec()` before modal or zoom effects.
/// `None` continues the ordinary join path; `Some` is the completed command result.
/// # Panics
/// The resolved target pane and window must remain live.
fn dispatch_floating_move(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> Option<CmdResult> {
    let command = ctx.command_borrow();
    let target = ctx.target();
    if arguments.flag_count(b'M') != 0 {
        return Some(cmd_join_pane_mouse_update(ctx));
    }
    if !b"PzXYUDLR"
        .iter()
        .any(|&flag| arguments.flag_count(flag) != 0)
    {
        return None;
    }
    let floating = command
        .mux()
        .with_registry(|registry| {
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
        return Some(Err(error));
    }
    if let Some(position) = arguments.get(b'P') {
        return Some(cmd_join_pane_place(ctx, position));
    }
    if let Some(index) = arguments.get(b'z') {
        return Some(cmd_join_pane_zindex(ctx, index));
    }
    Some(cmd_join_pane_move(ctx, arguments))
}

/// Validates join relationships and unzooms destination then source, as in C `cmd_join_pane_exec()`.
/// `None` admits transfer; a same-pane target instead completes retiling or reports its refusal.
/// # Panics
/// Both resolved windows and panes must remain live across unzoom callbacks.
fn prepare_join_sources(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    source: &FindState,
    target: &FindState,
) -> Option<CmdResult> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let destination_window = target
        .window_key()
        .expect("destination window key");
    let destination_pane = target
        .pane_key()
        .expect("destination pane key");
    let source_window = source
        .window_key()
        .expect("source window key");
    let source_pane = source
        .pane_key()
        .expect("source pane key");
    let modal = mux.with_registry(|registry| {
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
        return Some(Err(error));
    }
    let actions = ServerActions::new(command.server());
    actions.unzoom_window(destination_window);
    actions.unzoom_window(source_window);
    if source_pane == destination_pane {
        let floating = mux.with_registry(|registry| {
            let pane = source
                .pane_in(registry)
                .expect("source pane disappeared");
            let window = source
                .window_in(registry)
                .expect("source window disappeared");
            pane.is_floating(window.layout())
        });
        if floating {
            return Some(cmd_join_pane_tile(ctx, arguments));
        }
        let error = Error::from(MuxError::PaneSameTarget);
        ctx.report(&error);
        return Some(Err(error));
    }
    None
}

/// Reserves the destination split from C `cmd_join_pane_exec()` before source removal is allowed.
/// # Errors
/// Reports size/position failures once, preserving the original error prefix.
fn reserve_join_cell(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    destination_window: WindowKey,
    destination_pane: PaneKey,
) -> error::Result<(LayoutNodeKey, SpawnFlags)> {
    let command = ctx.command_borrow();
    let mux = command.mux();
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
    let layout_arguments = CommandLayoutArguments::new(arguments, command, ctx.item_id());
    // Step 1: expand geometry before changing zoom; space is tested only after zoom policy.
    let selected_cell = parse_tiled_split(mux, &layout_arguments, destination_window, destination_pane, flags)
        .and_then(|split| {
            // Step 2: expose the layout before allocating, as in layout_get_tiled_cell().
            window_zoom::push_zoom_for_split(
                command.server(),
                destination_window,
                false,
                flags.contains(SpawnFlags::ZOOM),
            );
            allocate_tiled_split(mux, destination_window, destination_pane, split)
        });
    // Step 3: preserve the command's size/position error prefix for either failure.
    let layout_cell = match selected_cell {
        Ok(cell) => cell,
        Err(cause) => {
            let error = Error::from(CommandError::ArgumentsSizeOrPosition {
                cause: Box::new(cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    };
    Ok((layout_cell, flags))
}

/// Commits the transfer phase of C `cmd_join_pane_exec()` after relationship/zoom admission.
/// Source removal, lost-pane handling, membership, layout and palette effects retain C order.
/// # Panics
/// Both targets and the source screen record must remain live across callbacks.
/// # Errors
/// Propagates a reported destination reservation refusal before any source removal.
fn transfer_joined_pane(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    source: &FindState,
    target: &FindState,
) -> error::Result<()> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let source_window = source
        .window_key()
        .expect("source window key");
    let source_pane = source
        .pane_key()
        .expect("source pane key");
    let destination_window = target
        .window_key()
        .expect("destination window key");
    let destination_pane = target
        .pane_key()
        .expect("destination pane key");
    let (layout_cell, flags) = reserve_join_cell(ctx, arguments, destination_window, destination_pane)?;
    layout_fix::close_pane(command.server(), source_pane);
    let source_id = mux.with_registry(|registry| {
        source
            .pane_in(registry)
            .expect("source pane disappeared")
            .id()
    });
    ServerActions::new(command.server()).remove_pane(source_id);
    if source_window != destination_window {
        let (previous_key, next_key) = mux.with_registry(|registry| {
            let window = source
                .window_in(registry)
                .expect("source window disappeared");
            (
                window.ordered_pane_neighbor(window.panes(), source_pane, false),
                window.ordered_pane_neighbor(window.panes(), source_pane, true),
            )
        });
        pane_selection::lose_pane(command.server(), source_window, source_pane, previous_key, next_key);
    }

    transfer_pane_order(command, source_window, source_pane, destination_window, destination_pane, flags);
    layout_fix::assign_pane(command.server(), destination_window, layout_cell, source_pane, false);

    // The option read has no callbacks; keep application overrides while reloading inherited pane colours.
    let mut palette = mux
        .screens()
        .with_pane_mut(source_pane, |pane| mem::take(pane.colour_palette_mut()))
        .expect("source pane screens disappeared");
    command
        .formats()
        .options(OptionOwner::Pane(source_pane))
        .with_entry(PANE_COLOURS, |entry| update_palette(&mut palette, entry));
    mux.screens()
        .with_pane_mut(source_pane, |screens| *screens.colour_palette_mut() = palette)
        .expect("source pane screens disappeared");
    Ok(())
}

/// Publishes a completed C `cmd_join_pane_exec()` transfer without holding model borrows over events.
/// Recalculates and selects before pane-moved; only then may the empty source window be killed.
/// # Panics
/// Resolved targets must remain live until their original cleanup point.
fn finish_joined_pane(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    source: &FindState,
    target: &FindState,
    current: &mut FindState,
    destination_index: i32,
) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let actions = ServerActions::new(command.server());
    let source_window = source
        .window_key()
        .expect("source window key");
    let source_pane = source
        .pane_key()
        .expect("source pane key");
    let destination_window = target
        .window_key()
        .expect("destination window key");
    WindowResizes::new(command.server()).recalculate_all(false);
    actions.redraw_window(source_window);
    actions.redraw_window(destination_window);
    let destination_session = target
        .session_key()
        .expect("destination session key");
    if arguments.flag_count(b'd') == 0 {
        pane_selection::set_active_pane(command.server(), destination_window, source_pane, true);
        session_links::select(command.server(), destination_session, destination_index);
        mux.with_registry(|registry| {
            current.fill_from_session(registry, destination_session, FindFlags::empty())
        });
        ctx.set_current_target(*current);
        actions.redraw_session(destination_session);
    } else {
        actions.status_session(destination_session);
    }
    let source_index = mux.with_registry(|registry| {
        source
            .winlink_in(registry)
            .expect("source winlink disappeared")
            .index()
    });
    let notification = pane_moved_notification(
        mux,
        source_pane,
        source_window,
        source_index,
        destination_window,
        destination_index,
    );
    event_dispatch::fire(command.server(), notification);
    let source_empty = mux.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("source window disappeared");
        window.count_panes(registry, true) == 0
    });
    if source_empty {
        actions.kill_window(source_window, true);
    } else {
        event_dispatch::fire(
            command.server(),
            Notification::WindowLayoutChanged(NotificationData::for_window(mux, source_window)),
        );
    }
    event_dispatch::fire(
        command.server(),
        Notification::WindowLayoutChanged(NotificationData::for_window(mux, destination_window)),
    );
}

/// Commits pane membership and stacking from `cmd_join_pane_exec()` without emitting callbacks.
/// Remove first so a same-window move finds its target in the remaining order.
/// # Panics
/// Both windows, the source pane and destination order entries must remain live.
fn transfer_pane_order(
    command: CommandBorrow<'_>,
    source_window: WindowKey,
    source_pane: PaneKey,
    destination_window: WindowKey,
    destination_pane: PaneKey,
    flags: SpawnFlags,
) {
    let mux = command.mux();
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_storage_mut(source_window)
            .expect("source window disappeared");
        window.remove_pane_order(source_pane);
        let pane = registry
            .pane_mut(source_pane)
            .expect("source pane disappeared");
        pane.move_to_window(destination_window);
        mux.screens()
            .mark_style_changed(source_pane, true);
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
    Panes::new(mux).refresh_emulator_settings(source_pane);
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_config::options::option_owner::OptionOwner;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_server::event_dispatch::{self, SinkExecutor};
    use soma_server::server_borrow::ServerBorrow;

    use crate::table;
    use crate::test_fixtures::CommandFixture;

    static SINKS: SinkExecutor = SinkExecutor::new(
        event_dispatch::control,
        observe_event,
        event_dispatch::hook_monitor,
        event_dispatch::wait_for,
    );

    /// Records synchronous delivery in the fixture's option store, without retaining a registry borrow.
    fn observe_event(server: ServerBorrow<'_>, notification: &Notification) {
        let mut trace = server
            .formats()
            .options(OptionOwner::Global)
            .string(b"@join-events");
        trace.extend_from_slice(notification.name());
        trace.push(b'\n');
        server
            .mux()
            .globals()
            .global_options()
            .borrow_mut()
            .set_string(b"@join-events", &trace, false);
    }

    /// Installs independent event observation and the real command handlers for each scene.
    fn observed_core() -> Rc<CommandFixture> {
        let core = Rc::new(CommandFixture::with_tables(&table::EXECUTOR, &SINKS));
        core.mux_borrow()
            .globals()
            .global_options()
            .borrow_mut()
            .set_string(b"@join-events", b"", false);
        core
    }

    /// Given linked panes, ordinary move, swap, break, float/tile and empty split retain queue-visible state.
    #[test]
    fn pane_command_roundtrip_preserves_membership_and_split_event_order() {
        use soma_command::{parser, queue};
        use soma_queue::queue_item_batch;
        use soma_server::session_links;
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = observed_core();
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, left, right) = root::split_window(&core, 81, 24);
            // Layout fixtures do not spawn processes; break-pane's default naming still requires a shell.
            for pane in [left, right] {
                mux.with_pane_process_mut(pane, |record| {
                    record
                        .process_mut()
                        .set_shell(b"/bin/sh".into())
                })
                .unwrap();
            }
            let session = clients::session(&core, b"roundtrip");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
            for name in [b"pane-title-changed".as_slice(), b"after-split-window"] {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(name, SinkKind::HookEvent);
            }
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
            for command in [
                "swap-pane -d -s roundtrip:0.0 -t roundtrip:0.1",
                "break-pane -d -s roundtrip:0.0 -t roundtrip:1",
                "move-pane -d -h -s roundtrip:1.0 -t roundtrip:0.0",
                "break-pane -W -d -s roundtrip:0.1 -x 20 -y 6",
                "move-pane -d -s roundtrip:0.1 -t roundtrip:0.1",
            ] {
                let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                core.client_borrow()
                    .admission()
                    .append(None, queue_item_batch::cmdq_get_command(list, None));
                assert_eq!(queue::queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert!(
                    !messages[0]
                        .text
                        .starts_with(b"message: "),
                    "{command}"
                );
            }
            mux.with_registry(|registry| {
                let owner = registry
                    .window(window)
                    .unwrap();
                assert_eq!(owner.panes(), &[left, right]);
                assert!(
                    !registry
                        .pane(right)
                        .unwrap()
                        .is_floating(owner.layout())
                );
                assert!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(1)
                        .is_none()
                );
            });
            let list = parser::entry::parse(
                core.command_borrow(),
                b"split-window -d -E -h -T title -t roundtrip:0.0",
                None,
            )
            .unwrap();
            core.client_borrow()
                .admission()
                .append(None, queue_item_batch::cmdq_get_command(list, None));
            assert_eq!(queue::queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@join-events"),
                b"pane-title-changed\nafter-split-window\n"
            );
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .panes()
                        .len(),
                    3
                )
            });
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn z_order_moves_skip_hidden_floats_without_unzooming() {
        use soma_command::{parser, queue};
        use soma_mux::window;
        use soma_queue::queue_item_batch;
        use soma_server::{custom_layout, pane_create, session_links, window_zoom};
        use soma_test_harness::local_runtime;

        use crate::test_fixtures;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients;
        local_runtime::run_local(|| async {
            let owner = observed_core();
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let (window, base, other) = root::split_window(&core, 81, 24);
        let back = pane_create::add_pane(core.server_borrow(), window, Some(other), 0, Default::default());
        let hidden = pane_create::add_pane(core.server_borrow(), window, Some(back), 0, Default::default());
        let front = pane_create::add_pane(core.server_borrow(), window, Some(hidden), 0, Default::default());
            let session = clients::session(&core, b"ordering");
        let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            mux.with_registry_mut(|registry| registry.session_mut(session).unwrap().set_current_key(Some(link)));
            let layout = br#"{"V":2,"L":{"t":"h","w":81,"h":24,"x":0,"y":0,"c":[{"t":"p","w":40,"h":24,"x":0,"y":0,"a":true,"i":0},{"t":"p","w":40,"h":24,"x":41,"y":0,"i":1},{"t":"p","w":20,"h":6,"x":2,"y":3,"i":2,"z":2},{"t":"p","w":20,"h":6,"x":4,"y":5,"i":3,"z":1},{"t":"p","w":20,"h":6,"x":6,"y":7,"i":4,"z":0}]}}"#;
        custom_layout::apply_custom_layout(core.server_borrow(), window, layout).unwrap();
            mux.with_registry_mut(|registry| {
                for key in [back, front] {
                    registry.pane_mut(key).unwrap().insert_flags(window::flags::PaneFlags::FLOATOVERZOOM);
                }
            });
        assert!(window_zoom::zoom(core.server_borrow(), base));
            Events::new(core.events_borrow().dispatch()).add_sink(b"window-unzoomed", SinkKind::HookEvent);
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
            for (arguments, expected) in [
                ("-P backward", [back, front]),
                ("-P forward", [front, back]),
                ("-P back", [back, front]),
                ("-P front", [front, back]),
                ("-P forward-loop", [back, front]),
                ("-P backward-loop", [front, back]),
                ("-z 1", [back, front]),
                ("-z 0", [front, back]),
                ("-z 99", [back, front]),
                ("-D invalid", [back, front]),
            ] {
                let command = format!("move-pane -t ordering:0.4 {arguments}");
        let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                core.client_borrow().admission().append(None, queue_item_batch::cmdq_get_command(list, None));
                assert_eq!(queue::queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                mux.with_registry(|registry| {
                    let owner = registry.window(window).unwrap();
                    assert!(owner.flags().contains(window::flags::WindowFlags::ZOOMED), "{command}");
                    assert!(owner.pane_is_floating_with_hidden(registry.pane(hidden).unwrap()));
                    assert!(!owner.pane_is_floating(registry.pane(hidden).unwrap()));
                    let visible = owner.z_order_keys().filter(|&key| owner.pane_is_floating(registry.pane(key).unwrap())).collect::<Vec<_>>();
                    assert_eq!(visible, expected, "{command}");
                });
            }
            assert!(core.options(OptionOwner::Global).string(b"@join-events").is_empty());
        assert!(window_zoom::unzoom(core.server_borrow(), window, false));
            mux.with_registry(|registry| {
                let owner = registry.window(window).unwrap();
                assert!(owner.z_order()[..3].iter().all(|&key| owner.pane_is_floating(registry.pane(key).unwrap())));
            });
            driver.shutdown().await.unwrap();
        }).unwrap();
    }

    #[test]
    fn same_window_joins_preserve_the_modal_return_target_with_or_without_detaching() {
        use std::rc::Rc;

        use soma_command::{parser, queue};
        use soma_mux::{layout, window};
        use soma_queue::queue_item_batch;
        use soma_server::{layout_fix, pane_create, session_links};
        use soma_test_harness::local_runtime;

        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::{CommandFixture, root};
        use crate::{table, test_fixtures};
        local_runtime::run_local(|| async {
            let owner = Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
            test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
            for detached in ["", "-d"] {
                let (window, left, right) = root::split_window(&core, 81, 24);
                let modal =
                    pane_create::add_pane(core.server_borrow(), window, Some(right), 0, Default::default());
                let cell = mux.with_registry_mut(|registry| {
                    let owner = registry
                        .window_mut(window)
                        .unwrap();
                    let cell = layout::layout_tree::layout_floating_pane(
                        owner,
                        None,
                        window::layout_types::LayoutGeometry {
                            sx: 20,
                            sy: 6,
                            xoff: 4,
                            yoff: 2,
                        },
                    );
                    owner.set_active(Some(right));
                    owner.begin_modal(modal);
                    owner.set_active(Some(modal));
                    cell
                });
                layout_fix::assign_pane(core.server_borrow(), window, cell, modal, false);
                let name = format!("modal{}", detached.len());
                let session = clients::session(&core, name.as_bytes());
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link))
                });
                for command in [
                    format!("join-pane {detached} -h -s {name}:0.1 -t {name}:0.0"),
                    format!("kill-pane -t {name}:0.2"),
                ] {
                    let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, queue_item_batch::cmdq_get_command(list, None));
                    assert_eq!(
                        queue::queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1
                    );
                }
                mux.with_registry(|registry| {
                    let owner = registry
                        .window(window)
                        .unwrap();
                    assert_eq!(owner.active_key(), Some(right));
                    assert!(owner.has_pane(left));
                    assert!(owner.has_pane(right));
                });
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod command_errors {
        use std::rc;

        use soma_cell::geometry::Size;
        use soma_command::queue::queues::cmdq_next;
        use soma_id::model_key::{PaneKey, WindowKey};
        use soma_language::arg_value::ArgValue;
        use soma_language::catalogue::registration;
        use soma_language::cmd_list::CmdList;
        use soma_language::cmd_parse_flags::CmdParseFlags;
        use soma_mux::spawn::flags::SpawnFlags;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_server::{layout_fix, pane_create, window_lifecycle};
        use soma_test_harness::local_runtime::run_local as run_role;

        use crate::test_fixtures::root::clients as test_fixtures;
        use crate::test_fixtures::{CommandFixture, IoFixture, finish_loading};
        use crate::{table, test_fixtures as command_test_support};

        type Report<'a> = (&'a [&'a [u8]], Option<&'a [u8]>);

        /// A linked single-pane window; argv keeps invalid UTF-8 intact through the real command queue.
        fn check_reports(cases: &[Report<'_>], prepare: impl FnOnce(&CommandFixture, WindowKey, PaneKey)) {
            run_role(|| async {
                let owner = rc::Rc::new(CommandFixture::with_executor(&table::EXECUTOR));
                let core = owner.shared_state();
                let mut driver = IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = command_test_support::window(
                    core.server_borrow(),
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, SpawnFlags::empty());
                layout_fix::init(core.server_borrow(), window, pane);
                let session = test_fixtures::session(&core, b"panes");
                let link = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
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
                window_lifecycle::set_link_window(core.server_borrow(), link, window);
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
                    let mut list = CmdList::new(
                        core.client_borrow()
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    );
                    registration::append_parsed(&mut list, &mut values, None, 0, CmdParseFlags::empty())
                        .unwrap_or_else(|_| panic!("invalid command fixture: {words:?}"));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(rc::Rc::new(list), None));
                    let ui = core.ui_borrow();
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();

                    // When
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context());

                    // Then
                    let messages = ui
                        .message_log()
                        .newest_first();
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
                core.mux_borrow()
                    .with_registry_mut(|registry| {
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
                core.mux_borrow()
                    .with_registry_mut(|registry| {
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
                core.mux_borrow()
                    .with_registry_and_pane_process_mut(|registry, processes| {
                        let process = processes
                            .processes_mut()
                            .get_mut(pane)
                            .unwrap();
                        let owner = registry
                            .pane_mut(pane)
                            .unwrap();
                        process.record_exit_status(0);
                        owner.mark_exit_status_ready();
                    });
            });
        }
    }
}
