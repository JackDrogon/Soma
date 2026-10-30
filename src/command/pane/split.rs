use crate::command::CommandBorrow;
use crate::command::args::CommandLayoutArguments;
use crate::command::pane::PaneInputRequest;
use crate::command::queue::CmdCtx;
use crate::command::target::{FindFlags, FindState};
use crate::kernel::mouse::MouseEvent;
use crate::language::{ArgValue, Args};
use crate::server::ServerActions;
use crate::tty::DragAction;
use std::ptr;

use crate::command::spawn::{SpawnContext, spawn_pane};
use crate::command::table::{CmdExec, CmdResult};
use crate::config::options::{OptionDef, OptionOwner};
use crate::format::{FormatTree, format_single_from_target};
use crate::kernel::border::PaneBorderLines;
use crate::kernel::error::{CommandError, Error, MuxError, UiError};
use crate::kernel::model_key::{ClientKey, LayoutNodeKey, PaneKey};
use crate::kernel::pane_id::PaneId;
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::pane::CMD_NEW_PANE_ENTRY;
use crate::mux::layout::{
    allocate_floating_split, allocate_tiled_split, parse_floating_split, parse_tiled_split,
};
use crate::mux::spawn::SpawnFlags;
use crate::mux::window::{LayoutGeometry, MIN_PANE_SIZE, Pane, WindowFlags, Windows};
use crate::server::layout_fix::{self, fix_panes};
use crate::server::{pane_selection, window_zoom};

use crate::events::{Notification, NotificationData};

pub const SPLIT_WINDOW_TEMPLATE: &str = "#{session_name}:#{window_index}.#{pane_index}";

pub(crate) const CMD_SPLIT_WINDOW_EXEC: CmdExec = cmd_split_window_exec;
/// Executes `split-window` and `new-pane`, port of `cmd_split_window_exec()` in `cmd-split-window.c`.
/// Creates a tiled/floating pane at `-t`, applying split/geometry, modal/zoom, cwd/environment, border,
/// style/title, and remain-on-exit flags. `-d` avoids selection, `-P`/`-F` print the new target, `-M`
/// starts mouse resize, and `-I` input or `-W` pane lifetime may wait. Reports validation/spawn/input
/// failures, rolls back newly created panes on failure, and inserts after-split-window on success.
/// # Panics
/// Resolved targets and each newly created pane's model/process/screen records must remain live.
/// # Errors
/// Reports validation, spawn or input refusals at their original C points and preserves rollback order.
fn cmd_split_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: resolve placement, zoom and command policies before reserving the layout cell.
    let arguments = command.args();
    let mut current = ctx.current_target();
    let mut new_target = FindState::default();
    let event = ctx.key_event();
    let Some((mut flags, restore_zoom)) = split_placement(command, ctx, &event.m)? else {
        return Ok(QueueFlow::Normal);
    };
    let mut input = arguments.flag_count(b'I') != 0;
    split_empty_command(ctx, arguments, input, &mut flags)?;
    let lines = split_border_lines(ctx, arguments)?;
    let layout_cell = reserve_split_cell(ctx, arguments, lines, flags, restore_zoom)?;

    // Step 2: keep spawn inputs alive through success or rollback, as in the C fail boundary.
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let mut spawn = split_spawn_context(ctx, arguments, layout_cell, flags);
    let mut new_pane_key = None;
    let error = '_fail: {
        let pane_key = match spawn_pane(command_pack, &mut spawn, Some(ctx.item_id()), ctx.target_client_key()) {
            Err(cause) => {
                let error = Error::from(MuxError::PaneCreate {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                break '_fail error;
            }
            Ok(pane_key) => pane_key,
        };
        new_pane_key = Some(pane_key);
        mux.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("new split pane is live");
            configure_spawned_pane(pane, mux.screens(), arguments, lines);
        });
        set_split_title(ctx, arguments, pane_key, &mut new_target);
        if input {
            match PaneInputRequest::start(command_pack, pane_key, ctx.item_id()) {
                Err(cause) => {
                    ctx.report(&cause);
                    break '_fail cause;
                }
                Ok(false) => input = false,
                Ok(true) => {}
            }
        }

        // Step 3: selection/redraw precede drag, output and hooks, only after input admission.
        publish_split_selection(ctx, arguments, pane_key, flags, restore_zoom, &mut current);
        if arguments.flag_count(b'M') != 0 && flags.contains(SpawnFlags::FLOATING) {
            start_split_mouse_resize(ctx, pane_key, &event.m);
        }
        print_split_target(ctx, arguments, pane_key);
        return finish_split_queue(ctx, arguments, pane_key, input, &mut new_target);
    };
    rollback_split(ctx, new_pane_key, flags, restore_zoom);
    Err(error)
}

/// Resolves the layout/zoom section of C `cmd_split_window_exec()` before parsing geometry.
/// Returns `None` for a floating mouse request without a usable event/client; no pane is created.
/// # Panics
/// The resolved pane and window must remain live across unzoom.
/// # Errors
/// Reports modal placement refusals before mouse admission.
fn split_placement(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    mouse: &MouseEvent,
) -> crate::kernel::error::Result<Option<(SpawnFlags, bool)>> {
    let command_pack = ctx.command_borrow();
    let arguments = command.args();
    let target = ctx.target();
    let target_window_key = target
        .window_key()
        .expect("split window key");
    let (is_visible, mut is_floating, mut modal, mut window_flags, mut restore_zoom) = command_pack
        .mux()
        .with_registry(|registry| {
            let window = target
                .window_in(registry)
                .expect("split window is live");
            let pane = target
                .pane_in(registry)
                .expect("split pane is live");
            (
                pane.is_visible(window),
                pane.is_floating(window.layout()),
                window.modal_key(),
                window.flags(),
                window.active_pane_is_over_zoom(registry),
            )
        });
    let mut flags = SpawnFlags::empty();
    if ptr::eq(command.entry(), &CMD_NEW_PANE_ENTRY) {
        is_floating = arguments.flag_count(b'L') == 0;
    } else {
        if !is_visible {
            restore_zoom = false;
        }
        if !restore_zoom && window_zoom::unzoom(command_pack.server(), target_window_key, true) {
            // Unzoom restores pane cells, so placement must read the restored layout.
            (is_floating, modal, window_flags) = command_pack
                .mux()
                .with_registry(|registry| {
                    let window = target
                        .window_in(registry)
                        .expect("split window is live");
                    let pane = target
                        .pane_in(registry)
                        .expect("split pane is live");
                    (pane.is_floating(window.layout()), window.modal_key(), window.flags())
                });
        }
        flags.insert(SpawnFlags::SPLIT);
    }
    let Some(flags) = split_spawn_flags(ctx, arguments, mouse, is_floating, modal, flags)? else {
        return Ok(None);
    };
    if window_flags.contains(WindowFlags::ZOOMED) && flags.contains(SpawnFlags::FLOATOVERZOOM) {
        restore_zoom = true;
    }
    Ok(Some((flags, restore_zoom)))
}

/// Applies modal/mouse admission and spawn policies from C `cmd_split_window_exec()` after unzoom.
/// Returns no flags for an unusable floating mouse request, before empty-command validation.
/// # Errors
/// Reports nonfloating or occupied modal requests without reserving a cell.
fn split_spawn_flags(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    mouse: &MouseEvent,
    is_floating: bool,
    modal: Option<PaneKey>,
    mut flags: SpawnFlags,
) -> crate::kernel::error::Result<Option<SpawnFlags>> {
    if arguments.flag_count(b'O') != 0 {
        if !is_floating {
            let error = Error::from(MuxError::PaneModalNotFloating);
            ctx.report(&error);
            return Err(error);
        }
        if modal.is_some() {
            let error = Error::from(MuxError::WindowModalOccupied);
            ctx.report(&error);
            return Err(error);
        }
    }
    if arguments.flag_count(b'M') != 0
        && is_floating
        && (!mouse.valid
            || ctx
                .target_client_key()
                .is_none())
    {
        return Ok(None);
    }
    if is_floating {
        flags.insert(SpawnFlags::FLOATING);
    }
    if arguments.flag_count(b'h') != 0 {
        flags.insert(SpawnFlags::HORIZONTAL);
    }
    if arguments.flag_count(b'b') != 0 {
        flags.insert(SpawnFlags::BEFORE);
    }
    if arguments.flag_count(b'f') != 0 {
        flags.insert(SpawnFlags::FULLSIZE);
    }
    if arguments.flag_count(b'd') != 0 {
        flags.insert(SpawnFlags::DETACHED);
    }
    if arguments.flag_count(b'Z') != 0 {
        flags.insert(SpawnFlags::ZOOM);
    }
    if arguments.flag_count(b'O') != 0 {
        flags.insert(SpawnFlags::MODAL | SpawnFlags::FLOATOVERZOOM);
    }
    if is_floating && arguments.flag_count(b'A') != 0 {
        flags.insert(SpawnFlags::FLOATOVERZOOM);
    }
    Ok(Some(flags))
}

/// Validates empty-pane command policy from C `cmd_split_window_exec()` before border/layout parsing.
/// Only the request flags change; process arguments retain their original ownership.
/// # Errors
/// Reports a nonempty command combined with empty/input mode once.
fn split_empty_command(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    input: bool,
    flags: &mut SpawnFlags,
) -> crate::kernel::error::Result<()> {
    let count = arguments.count();
    let has_empty_command = matches!(arguments.string(0), Some(value) if value.is_empty());
    let empty = input || count == 1 && has_empty_command || arguments.flag_count(b'E') != 0;
    if empty && count != 0 && (count != 1 || !has_empty_command) {
        let error = Error::from(CommandError::ArgumentsEmptyPaneCommand);
        ctx.report(&error);
        return Err(error);
    }
    if empty {
        flags.insert(SpawnFlags::EMPTY);
    }
    Ok(())
}

/// Resolves the border choice from C `cmd_split_window_exec()` before a layout cell is reserved.
/// # Panics
/// The fixed border schema and resolved target window must exist.
/// # Errors
/// Reports an unrecognized explicit border value using its original bytes.
fn split_border_lines(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> crate::kernel::error::Result<PaneBorderLines> {
    let command = ctx.command_borrow();
    let clients = command.clients();
    let target_window_key = ctx
        .target()
        .window_key()
        .expect("split window key");
    Ok(if let Some(border_lines) = arguments.get(b'B') {
        let definition = OptionDef::find(b"pane-border-lines").expect("pane-border-lines is in the schema");
        match definition.choice_index(border_lines) {
            Ok(choice) => PaneBorderLines::from_option(choice as i64),
            Err(_) => {
                let error = Error::from(UiError::PaneBorderLinesUnknown {
                    value: border_lines.into(),
                });
                ctx.report(&error);
                return Err(error);
            }
        }
    } else {
        PaneBorderLines::from_option(
            clients
                .options()
                .at(OptionOwner::Window(target_window_key))
                .number(b"pane-border-lines"),
        )
    })
}

/// Reserves the tiled/floating cell from C `cmd_split_window_exec()` after all command policies pass.
/// # Panics
/// The target window and pane must remain registered.
/// # Errors
/// Reports the layout refusal and restores zoom only when the original placement requested it.
fn reserve_split_cell(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    lines: PaneBorderLines,
    flags: SpawnFlags,
    restore_zoom: bool,
) -> crate::kernel::error::Result<LayoutNodeKey> {
    let target_window_key = ctx
        .target()
        .window_key()
        .expect("split window key");
    let target_pane_key = ctx
        .target()
        .pane_key()
        .expect("split pane key");
    let layout_arguments = CommandLayoutArguments::new(arguments, ctx.command_borrow(), ctx.item_id());
    // Step 1: parse against pre-zoom geometry, preserving refusals before zoom policy.
    let command = ctx.command_borrow();
    let input = command.mux();
    let selected_cell = if flags.contains(SpawnFlags::FLOATING) {
        parse_floating_split(input, &layout_arguments, lines, target_window_key, target_pane_key, flags).map(
            |geometry| {
                // Step 2: preserve floating overlays regardless of the command's zoom flag.
                window_zoom::push_zoom_for_split(
                    command.server(),
                    target_window_key,
                    flags.contains(SpawnFlags::FLOATOVERZOOM),
                    flags.contains(SpawnFlags::ZOOM),
                );
                allocate_floating_split(input, target_window_key, target_pane_key, geometry)
            },
        )
    } else {
        parse_tiled_split(input, &layout_arguments, target_window_key, target_pane_key, flags).and_then(
            |split| {
                // Step 2: only a parsed request reaches zoom policy and the final space check.
                window_zoom::push_zoom_for_split(
                    command.server(),
                    target_window_key,
                    false,
                    flags.contains(SpawnFlags::ZOOM),
                );
                allocate_tiled_split(input, target_window_key, target_pane_key, split)
            },
        )
    };
    // Step 3: report either refusal at the original rollback boundary.
    match selected_cell {
        Ok(cell) => Ok(cell),
        Err(error) => {
            ctx.report(&error);
            if restore_zoom {
                window_zoom::pop_zoom(command.server(), target_window_key);
            }
            Err(error)
        }
    }
}

/// Builds owned process inputs for C `cmd_split_window_exec()` after cell reservation.
/// The caller retains this context through publication or rollback, preserving release order.
/// # Panics
/// Resolved targets and parsed environment strings must remain available.
fn split_spawn_context(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    layout_cell: LayoutNodeKey,
    flags: SpawnFlags,
) -> SpawnContext {
    let command = ctx.command_borrow();
    let target = ctx.target();
    let mut spawn = command
        .mux()
        .with_registry(|registry| {
            let mut spawn = SpawnContext::new(target.session_in(registry));
            spawn.set_winlink(target.winlink_in(registry));
            spawn.set_pane(target.pane_in(registry));
            spawn
        });
    spawn.set_layout_cell(Some(layout_cell));
    spawn.set_arguments(
        arguments.count(),
        arguments
            .values()
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                if matches!(value, ArgValue::None) {
                    return None;
                }
                arguments
                    .string(index)
                    .map(AsRef::as_ref)
            }),
    );
    spawn.add_environment(
        arguments
            .flag_values(b'e')
            .iter()
            .map(|value| {
                value
                    .string()
                    .expect("environment flag values are strings")
                    .as_ref()
            }),
    );
    spawn.set_index(None);
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(|cwd| cwd.to_owned()),
    );
    spawn.set_flags(flags);
    spawn
}

/// Expands, commits and announces the optional title from C `cmd_split_window_exec()` before input admission.
/// Title bytes are released after the event; model/screen borrows never cross notification callbacks.
/// # Panics
/// The newly spawned pane, its screen record and window must remain live.
fn set_split_title(ctx: &CmdCtx<'_, '_>, arguments: &Args, pane_key: PaneKey, new_target: &mut FindState) {
    if let Some(title_format) = arguments.get(b'T') {
        let command = ctx.command_borrow();
        let title = format_single_from_target(command.formats(), ctx.item_id(), title_format);
        let window_key = commit_split_title(command, pane_key, &title);
        let mut event = NotificationData::new();
        command
            .mux()
            .with_registry(|registry| new_target.fill_from_pane(registry, pane_key, FindFlags::empty()));
        event.set_target_keys(command.mux(), new_target.snapshot());
        event.set_pane_key(command.mux(), b"pane", pane_key);
        event.set_window_key(command.mux(), b"window", window_key);
        event.set(b"new_title", &title);
        crate::server::event_dispatch::fire(command.server(), Notification::PaneTitleChanged(event));
    }
}

/// Publishes selection and redraw from C `cmd_split_window_exec()` after input admission succeeds.
/// Restores zoom before session redraw and leaves drag/output/hook effects to the caller.
/// # Panics
/// The original target and newly spawned pane must remain live.
fn publish_split_selection(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    pane_key: PaneKey,
    flags: SpawnFlags,
    restore_zoom: bool,
    current: &mut FindState,
) {
    let command = ctx.command_borrow();
    let target = ctx.target();
    let target_window_key = target
        .window_key()
        .expect("split window key");
    if !flags.contains(SpawnFlags::DETACHED) {
        command
            .mux()
            .with_registry(|registry| {
                current.fill_from_winlink_pane(
                    registry,
                    target
                        .winlink_key()
                        .expect("split link key"),
                    pane_key,
                    FindFlags::empty(),
                )
            });
        ctx.set_current_target(*current);
    }
    if restore_zoom || !flags.contains(SpawnFlags::FLOATING) && arguments.flag_count(b'O') == 0 {
        let pane_window_key = command
            .mux()
            .with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("split pane is live");
                pane.window_key()
                    .expect("split window key")
            });
        window_zoom::pop_zoom(command.server(), pane_window_key);
        ServerActions::new(command.server()).redraw_window(target_window_key);
    }
    ServerActions::new(command.server()).redraw_session(
        target
            .session_key()
            .expect("target session key"),
    );
}

/// Installs the floating drag callback from C `cmd_split_window_exec()` after selection/redraw.
/// Applies the first resize before committing the unchanged mouse report to queue state.
/// # Panics
/// Mouse admission must have established a live target client; the new pane must remain registered.
fn start_split_mouse_resize(ctx: &CmdCtx<'_, '_>, pane_key: PaneKey, mouse: &MouseEvent) {
    let command = ctx.command_borrow();
    command
        .clients()
        .with_registry_and_clients_mut(|models, clients| {
            let pane_id = models
                .pane(pane_key)
                .expect("new split pane is live")
                .id()
                .get();
            let client = clients
                .client_mut(
                    ctx.target_client_key()
                        .expect("drag client key"),
                )
                .expect("drag client is live");
            client
                .tty_mut()
                .set_last_mouse_pane(pane_id);
            client
                .tty_mut()
                .set_drag_update(Some(DragAction::SplitResize));
        });
    cmd_split_window_mouse_resize(
        command,
        ctx.target_client_key()
            .expect("drag client key"),
        mouse,
    );
    ctx.set_mouse_event(*mouse);
}

/// Expands the optional result of C `cmd_split_window_exec()` after mouse effects and before its hook.
/// Expansion runs without registry borrows and preserves raw format bytes.
fn print_split_target(ctx: &CmdCtx<'_, '_>, arguments: &Args, pane_key: PaneKey) {
    let target = ctx.target();
    if arguments.flag_count(b'P') != 0 {
        let command = ctx.command_borrow();
        let template = arguments
            .get(b'F')
            .map_or(SPLIT_WINDOW_TEMPLATE.as_bytes(), AsRef::as_ref);
        let expanded = FormatTree::expand_single(
            command.formats(),
            ctx.item_id(),
            template,
            ctx.target_client_key(),
            target.session_key(),
            target.winlink_key(),
            Some(pane_key),
        );
        ctx.print_data(&expanded);
    }
}

/// Inserts the C `cmd_split_window_exec()` hook before choosing input-wait, exit-wait or normal completion.
/// Input waiting takes precedence over `-W`; no new pane resources are owned here.
/// # Panics
/// The new pane, its process and the original target link must remain registered.
/// # Errors
/// This success-only phase does not return an error.
fn finish_split_queue(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    pane_key: PaneKey,
    input: bool,
    new_target: &mut FindState,
) -> CmdResult {
    let command = ctx.command_borrow();
    let target = ctx.target();
    command
        .mux()
        .with_registry(|registry| {
            new_target.fill_from_winlink_pane(
                registry,
                target
                    .winlink_key()
                    .expect("split link key"),
                pane_key,
                FindFlags::empty(),
            )
        });
    ctx.insert_hook(Some(new_target), |name| name.bytes(b"after-split-window"));
    if input {
        return Ok(QueueFlow::Wait);
    }
    if arguments.flag_count(b'W') != 0 {
        command
            .mux()
            .with_pane_process_mut(pane_key, |record| {
                record
                    .process_mut()
                    .set_wait_item(Some(ctx.item_id()))
            })
            .expect("new split pane process is live");
        return Ok(QueueFlow::Wait);
    }
    Ok(QueueFlow::Normal)
}

/// Performs the fail section of C `cmd_split_window_exec()` while spawn inputs remain owned by the caller.
/// Removes only a successfully created pane, closes tiled cells, removes membership, then restores zoom.
/// # Panics
/// Any successfully spawned pane and the original target must remain live until their removal points.
fn rollback_split(ctx: &CmdCtx<'_, '_>, new_pane_key: Option<PaneKey>, flags: SpawnFlags, restore_zoom: bool) {
    let command = ctx.command_borrow();
    let target = ctx.target();
    // Failed spawn/input admission tears down only this command's new pane before restoring zoom.
    if let Some(pane_key) = new_pane_key {
        let pane_id = command
            .mux()
            .with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .expect("new split pane is live")
                    .id()
            });
        ServerActions::new(command.server()).remove_pane(pane_id);
        if !flags.contains(SpawnFlags::FLOATING) {
            layout_fix::close_pane(command.server(), pane_key);
        }
        let pane_window_key = command
            .mux()
            .with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("split pane is live");
                pane.window_key()
                    .expect("split window key")
            });
        pane_selection::remove_pane(command.server(), pane_window_key, pane_key);
    }
    if restore_zoom || !flags.contains(SpawnFlags::FLOATING) {
        let pane_window_key = command
            .mux()
            .with_registry(|registry| {
                let pane = target
                    .pane_in(registry)
                    .expect("split pane is live");
                pane.window_key()
                    .expect("split window key")
            });
        window_zoom::pop_zoom(command.server(), pane_window_key);
    }
}

/// Applies pane-local flags and appearance from `cmd_split_window_exec()` after successful spawn.
/// Runs inside the existing exclusive borrow, before title events and input admission; performs no callbacks.
fn configure_spawned_pane(
    pane: &mut Pane,
    screens: &crate::emulator::PaneScreenStore,
    arguments: &Args,
    lines: PaneBorderLines,
) {
    if arguments.flag_count(b'K') != 0 && arguments.flag_count(b'O') != 0 {
        pane.insert_flags(crate::mux::window::PaneFlags::CAPTUREALLKEYS);
    }
    if arguments.flag_count(b'C') != 0 && arguments.flag_count(b'O') != 0 {
        pane.insert_flags(crate::mux::window::PaneFlags::CLOSEONCLICK);
    }
    if arguments.flag_count(b'D') != 0 && arguments.flag_count(b'O') != 0 {
        pane.insert_flags(crate::mux::window::PaneFlags::CLOSEONCANCEL);
    }
    if let Some(style) = arguments.get(b's') {
        let options = pane.options_mut();
        options.set_string(b"window-style", style, false);
        options.set_string(b"window-active-style", style, false);
        screens.mark_style_changed(pane.model_key(), true);
        screens.mark_redraw(pane.model_key());
    }
    if let Some(style) = arguments.get(b'S') {
        let options = pane.options_mut();
        options.set_string(b"pane-active-border-style", style, false);
    }
    if let Some(style) = arguments.get(b'R') {
        let options = pane.options_mut();
        options.set_string(b"pane-border-style", style, false);
    }
    if arguments.flag_count(b'B') != 0 {
        let options = pane.options_mut();
        options.set_number(b"pane-border-lines", lines.choice());
    }
    if arguments.flag_count(b'k') != 0 || arguments.flag_count(b'm') != 0 {
        let options = pane.options_mut();
        options.set_number(b"remain-on-exit", 3);
        if let Some(format) = arguments.get(b'm') {
            options.set_string(b"remain-on-exit-format", format, false);
        }
    }
}

/// Ports `cmd_split_window_mouse_resize()` from `cmd-split-window.c`.
/// Resizes the client's last floating pane from drag origin to viewport/status-adjusted mouse position,
/// preserving border/minimum size constraints, then fixes/redraws. A lost/non-floating pane ends dragging.
/// # Panics
/// The drag client must remain registered; a surviving floating pane must have a live window/cell.
pub(crate) fn cmd_split_window_mouse_resize(command: CommandBorrow<'_>, client: ClientKey, mouse: &MouseEvent) {
    use crate::kernel::geometry::Rect;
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
    let mut fx = crate::mux::MuxEffects::new();
    Windows::new(mux).redraw_floating_pane(pane_key, old, &mut fx);
    crate::server::mux_effects::flush(command.server(), &mut fx);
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

/// Commits the split pane's base title and snapshots its window before notification.
/// The caller expands the title before entering this non-reentrant joint borrow.
///
/// # Panics
/// The new pane, its screen record and its parent identity must remain live.
fn commit_split_title(
    command: CommandBorrow<'_>,
    key: crate::kernel::model_key::PaneKey,
    title: &[u8],
) -> crate::kernel::model_key::WindowKey {
    command
        .mux()
        .with_registry_and_screens_mut(|models, screens| {
            let pane = models
                .pane(key)
                .expect("new split pane is live");
            let screens = screens
                .get_mut(key)
                .expect("new split pane screens are live");
            screens
                .base_mut()
                .set_title(title, false);
            pane.window_key()
                .expect("event window key")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    mod spawn_targets {
        use super::*;
        use crate::command::test_support::root::clients as test_support;
        use crate::kernel::target::ResolvedTarget;

        /// Given registered targets, when preparing a spawn, then their keys survive the borrow and empty targets clear them.
        #[test]
        fn registry_targets_preserve_and_clear_spawn_keys() {
            // Given
            let core = crate::command::test_support::test_core();
            let mux = core.mux_borrow();
            let (window, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let session = test_support::session(&core, b"split");
            let winlink = mux.with_registry_mut(|registry| {
                crate::mux::test_support::win_links_mut::new(registry)
                    .add_winlink(session, 0)
                    .unwrap()
            });
            let mut target = FindState::default();
            let mut spawn = SpawnContext::default();

            // When
            mux.with_registry(|registry| {
                target.import_target(ResolvedTarget {
                    session: Some(session),
                    winlink: Some(winlink),
                    window: Some(window),
                    pane: Some(pane),
                    ..ResolvedTarget::ZEROED
                });
                spawn.set_session(target.session_in(registry));
                spawn.set_winlink(target.winlink_in(registry));
                spawn.set_pane(target.pane_in(registry));
            });

            // Then
            assert_eq!(spawn.session_key(), Some(session), "spawn lost its session");
            assert_eq!(spawn.winlink_key(), Some(winlink), "spawn lost its winlink");
            assert_eq!(spawn.pane_key(), Some(pane), "spawn lost its placement pane");

            // When
            mux.with_registry(|registry| {
                spawn.set_session(FindState::EMPTY.session_in(registry));
                spawn.set_winlink(FindState::EMPTY.winlink_in(registry));
                spawn.set_pane(FindState::EMPTY.pane_in(registry));
            });

            // Then
            assert_eq!(spawn.session_key(), None, "empty target kept a session");
            assert_eq!(spawn.winlink_key(), None, "empty target kept a winlink");
            assert_eq!(spawn.pane_key(), None, "empty target kept a pane");
        }
    }

    mod mouse_targets {
        use super::*;
        use crate::command::test_support::root::clients::register_test_client;

        /// Given no drag pane, when a split drag continues, then the installed handler is left unchanged.
        #[test]
        fn an_unset_pane_keeps_the_drag_handler() {
            // Given
            let core = crate::command::test_support::test_core();
            let client = register_test_client(&core, b"split");
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .set_drag_update(Some(DragAction::SplitResize));
                });

            // When
            cmd_split_window_mouse_resize(core.command_borrow(), client, &MouseEvent::default());

            // Then
            core.client_borrow()
                .with_clients(|clients| {
                    let tty = clients
                        .client(client)
                        .unwrap()
                        .tty();
                    assert_eq!(tty.last_mouse_pane(), None, "unset drag pane acquired an ID");
                    assert_eq!(
                        tty.drag_update(),
                        Some(DragAction::SplitResize),
                        "unset pane cleared the drag handler"
                    );
                });
        }

        /// Given a tiled pane, when a floating split drag reaches it, then the callback stops without resizing it.
        #[test]
        fn tiled_panes_stop_floating_drags_without_changing_geometry() {
            // Given
            let core = crate::command::test_support::test_core();
            let (_, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let client = register_test_client(&core, b"split");
            let (id, size, position) = core
                .mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    (
                        pane.id()
                            .get(),
                        pane.size(),
                        pane.position(),
                    )
                });
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let _ = crate::mux::test_support::model_registry::index_pane(models, pane);
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.set_last_mouse_pane(id);
                    tty.set_drag_update(Some(DragAction::SplitResize));
                });

            // When
            cmd_split_window_mouse_resize(core.command_borrow(), client, &MouseEvent::default());

            // Then
            core.client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let pane = models
                        .pane(pane)
                        .unwrap();
                    assert_eq!((pane.size(), pane.position()), (size, position), "tiled pane was resized");
                    assert!(
                        clients
                            .client(client)
                            .unwrap()
                            .tty()
                            .drag_update()
                            .is_none(),
                        "tiled drag stayed active"
                    );
                });
        }

        /// Given a deleted drag pane, when the drag continues, then the callback is cleared.
        #[test]
        fn missing_panes_stop_floating_drags() {
            // Given
            let core = crate::command::test_support::test_core();
            let client = register_test_client(&core, b"split");
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.set_last_mouse_pane(42);
                    tty.set_drag_update(Some(DragAction::SplitResize));
                });
            let mouse = MouseEvent::default();
            // When
            cmd_split_window_mouse_resize(core.command_borrow(), client, &mouse);
            // Then
            assert!(
                core.client_borrow()
                    .with_clients(|clients| clients
                        .client(client)
                        .unwrap()
                        .tty()
                        .drag_update()
                        .is_none()),
                "missing pane kept a drag callback"
            );
        }
    }
}
