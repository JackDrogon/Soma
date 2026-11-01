use std::mem;

use bstr::BString;
use soma_command::args::args::CommandLayoutArguments;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target;
use soma_config::options::option_owner::OptionOwner;
use soma_config::palette;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_events::payload::window_notifications::pane_moved_notification;
use soma_format::format_tree::FormatTree;
use soma_kernel::border::PaneBorderLines;
use soma_kernel::error::{Error, MuxError, WinLinkIndexFormat};
use soma_kernel::model_key::{LayoutNodeKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::name::check_name;
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_kernel::{colour, error};
use soma_language::args::Args;
use soma_language::command::Command;
use soma_mux::layout::layout_tree::{layout_floating_args_parse, layout_remove_tile};
use soma_mux::window;
use soma_mux::window::flags::WindowFlags;
use soma_mux::window::layout_types::LayoutGeometry;
use soma_mux::window::panes::Panes;
use soma_mux::window::windows::Windows;
use soma_platform::text_diagnostics::clean_name;
use soma_server::layout_fix::{self, fix_panes};
use soma_server::server_actions::ServerActions;
use soma_server::{event_dispatch, pane_selection, session_links, window_lifecycle, window_name};
use soma_ui::redraw::window_border::WindowBorder;

/// Default break-pane print format identifying the destination as session:window.pane.
pub const BREAK_PANE_TEMPLATE: &str = "#{session_name}:#{window_index}.#{pane_index}";
pub(crate) const CMD_BREAK_PANE_EXEC: CmdExec = cmd_break_pane_exec;
/// Ports `cmd_break_pane_float()` from `cmd-break-pane.c`.
/// Converts the resolved source tile to a floating pane using `-x`/`-y`/`-X`/`-Y` geometry, then fixes
/// layout, notifies, and redraws. Reports already-floating, zoomed-layout, and invalid-geometry failures.
/// # Panics
/// The resolved source pane, its window and unzoomed layout cell must remain live.
/// # Errors
/// Reports floating/zoom refusals before parsing geometry; geometry failure leaves the tile attached.
fn cmd_break_pane_float(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> CmdResult {
    // Step 1: validate and expand geometry before removing the source tile.
    let command = ctx.command_borrow();
    let mux = command.mux();
    let source = ctx.source();
    let window_key = source
        .window_key()
        .expect("floating window key");
    let pane_key = source
        .pane_key()
        .expect("floating pane key");
    let lines = PaneBorderLines::from_option(
        command
            .formats()
            .options(OptionOwner::Window(window_key))
            .number(b"pane-border-lines"),
    );
    let (cell, floating_geometry) = break_float_geometry(ctx, arguments, lines, window_key)?;
    // Step 2: save floating geometry before tile removal, then commit placement and front stacking.
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window
            .layout_mut()
            .set_floating_geometry(cell, floating_geometry);
    });
    layout_remove_tile(mux, window_key, cell);
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window
            .layout_mut()
            .set_geometry(cell, floating_geometry);
        window
            .layout_mut()
            .set_floating(cell, true);
        window.move_pane_in_z_order(pane_key, 0);
    });
    // Step 3: selection precedes offset fixes, layout notification and redraw.
    if arguments.flag_count(b'd') == 0 {
        pane_selection::set_active_pane(command.server(), window_key, pane_key, true);
    }
    mux.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("floating window must be live");
        window.fix_layout_offsets();
    });
    fix_panes(command.server(), window_key, None);
    event_dispatch::fire(
        command.server(),
        Notification::WindowLayoutChanged(NotificationData::for_window(mux, window_key)),
    );
    ServerActions::new(command.server()).redraw_window(window_key);
    Ok(QueueFlow::Normal)
}

/// Validates and computes floating geometry from C `cmd_break_pane_float()` without changing the tile.
/// A zoom refusal precedes cell access because zoom may hide the source cell.
/// # Panics
/// The resolved source/window must remain live and an admitted tile must have a cell.
/// # Errors
/// Reports floating/zoom refusals or the prefixed geometry parse error once.
fn break_float_geometry(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    lines: PaneBorderLines,
    window_key: WindowKey,
) -> error::Result<(LayoutNodeKey, LayoutGeometry)> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let source = ctx.source();
    let geometry = mux.with_registry(|registry| {
        let window = source
            .window_in(registry)
            .expect("floating window must be live");
        let pane = source
            .pane_in(registry)
            .expect("floating pane must be live");
        if pane.is_floating(window.layout()) {
            return Err(Error::from(MuxError::PaneAlreadyFloating));
        }
        // A zoom hides every other pane's layout cell, so the cell is only read after this check.
        if window
            .flags()
            .contains(WindowFlags::ZOOMED)
        {
            return Err(Error::from(MuxError::LayoutFloatZoomed));
        }
        let cell = pane
            .layout_cell()
            .expect("pane must have a layout cell");
        Ok((
            cell,
            window
                .layout()
                .floating_geometry(cell),
        ))
    });
    let (cell, floating_geometry) = match geometry {
        Ok(geometry) => geometry,
        Err(error) => {
            ctx.report(&error);
            return Err(error);
        }
    };
    let layout_arguments = CommandLayoutArguments::new(arguments, command, ctx.item_id());
    let floating_geometry =
        match layout_floating_args_parse(mux, &layout_arguments, lines, window_key, floating_geometry) {
            Ok(geometry) => geometry,
            Err(cause) => {
                let error = Error::from(MuxError::LayoutFloat {
                    cause: Box::new(cause),
                });
                ctx.report(&error);
                return Err(error);
            }
        };
    Ok((cell, floating_geometry))
}
/// Executes `break-pane`, port of `cmd_break_pane_exec()` in `cmd-break-pane.c`.
/// Transfers `-s` to a new `-t` window (or moves its lone-pane window), with `-a`/`-b` index placement,
/// `-n` naming, `-d` detached selection, and `-P`/`-F` output; `-W` instead floats the pane with geometry
/// flags. Reports modal/name/index/layout/link failures and preserves pane-moved notification ordering.
/// # Panics
/// Resolved targets and transferred pane/screen records must remain live until their original cleanup points.
/// # Errors
/// Reports modal/name/index/link refusals in C order; missing/shuffle-full links fail silently.
fn cmd_break_pane_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: validate the source and reserve destination placement before changing its window.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let actions = ServerActions::new(command_pack.server());
    let mut current = ctx.current_target();
    let target = ctx.target();
    let source = ctx.source();
    let destination_session = target
        .session_key()
        .expect("destination session key");
    let source_window = source
        .window_key()
        .expect("source window key");
    let pane_key = source
        .pane_key()
        .expect("source pane key");
    let (old_index, modal) = mux.with_registry(|registry| {
        let winlink = source
            .winlink_in(registry)
            .expect("source link must be live");
        let window = source
            .window_in(registry)
            .expect("source window must be live");
        (winlink.index(), window.modal_key() == Some(pane_key))
    });
    if let Some(result) = break_source_admission(ctx, arguments, modal) {
        return result;
    }
    let index = break_destination_index(ctx, arguments)?;
    actions.unzoom_window(source_window);
    let pane_count = mux.with_registry(|registry| {
        let window = registry
            .window_storage(source_window)
            .expect("source window disappeared");
        window.count_panes(registry, true)
    });

    // Step 2: move the existing lone-pane window, or transfer the pane into a newly linked window.
    let destination_link = if pane_count == 1 {
        move_lone_break_window(ctx, arguments, index, old_index)?
    } else {
        break_new_window(ctx, arguments, index, old_index, &mut current)?
    };
    // Step 3: expand output only after move notifications and selection have completed.
    print_broken_target(ctx, arguments, destination_session, destination_link, pane_key);
    Ok(QueueFlow::Normal)
}

/// Handles the modal, float and name branches of C `cmd_break_pane_exec()` before index placement.
/// `None` admits a window transfer; `Some` completes floating or reports the first refusal.
/// # Panics
/// Floating completion requires the resolved source and its unzoomed cell to remain live.
fn break_source_admission(ctx: &CmdCtx<'_, '_>, arguments: &Args, modal: bool) -> Option<CmdResult> {
    if modal {
        let error = Error::from(MuxError::PaneModal);
        ctx.report(&error);
        return Some(Err(error));
    }
    if arguments.flag_count(b'W') != 0 {
        return Some(cmd_break_pane_float(ctx, arguments));
    }
    if let Some(name) = arguments.get(b'n')
        && !check_name(name)
    {
        let error = Error::from(MuxError::WindowNameInvalid {
            name: BString::from(name),
        });
        ctx.report(&error);
        return Some(Err(error));
    }
    None
}

/// Reserves relative destination placement from C `cmd_break_pane_exec()` before source unzoom.
/// # Panics
/// An index-less target must retain its resolved session during current-link lookup.
/// # Errors
/// Missing shuffle anchors or a full index range return silent C-compatible refusals.
fn break_destination_index(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> error::Result<Option<i32>> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let target = ctx.target();
    let destination_session = target
        .session_key()
        .expect("destination session key");
    let mut index = target.index();
    let before = arguments.flag_count(b'b') != 0;
    if arguments.flag_count(b'a') != 0 || before {
        let link = match target.winlink_key() {
            Some(key) => Some(key),
            None => mux.with_registry(|registry| {
                target
                    .session_in(registry)
                    .expect("destination session must be live")
                    .current_key()
            }),
        };
        // tmux fails these two without a message.
        let link = link.ok_or_else(|| Error::from(MuxError::WinLinkMissing))?;
        index = Some(
            mux.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .shuffle_winlinks_up(destination_session, link, before)
            })
            .ok_or_else(|| Error::from(MuxError::WinLinkShuffleFull))?,
        );
    }
    Ok(index)
}

/// Moves the lone-pane window branch of C `cmd_break_pane_exec()` without creating another window.
/// Rename occurs after link success; unlink precedes destination lookup and pane-moved notification.
/// # Panics
/// Resolved source/session/link identities and the resulting destination link must remain live.
/// # Errors
/// Reports link failures; an absent post-unlink destination link fails silently.
fn move_lone_break_window(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    index: Option<i32>,
    old_index: i32,
) -> error::Result<WinLinkKey> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let actions = ServerActions::new(command.server());
    let source = ctx.source();
    let source_session = source
        .session_key()
        .expect("source session key");
    let source_link = source
        .winlink_key()
        .expect("source link key");
    let source_window = source
        .window_key()
        .expect("source window key");
    let pane_key = source
        .pane_key()
        .expect("source pane key");
    let destination_session = ctx
        .target()
        .session_key()
        .expect("destination session key");
    let name = arguments.get(b'n');
    let detached = arguments.flag_count(b'd') != 0;
    if let Err(cause) =
        actions.link_window(source_session, source_link, destination_session, index, false, !detached)
    {
        ctx.report(&cause);
        return Err(cause);
    }
    if let Some(name) = name {
        window_name::set_window_name(command.server(), source_window, name, false);
        mux.with_registry_mut(|registry| {
            let window = registry
                .window_storage_mut(source_window)
                .expect("linked window disappeared");
            window
                .options_mut()
                .set_number(b"automatic-rename", 0);
        });
    }
    actions.unlink_window(source_session, source_link);
    let (link, destination_index) = mux
        .with_registry(|registry| {
            let session = registry
                .session(destination_session)
                .expect("destination session disappeared");
            let link = registry
                .winlinks()
                .winlink_by_window(session.windows(), source_window)?;
            let winlink = registry
                .winlink(link)
                .expect("destination link disappeared");
            Some((link, winlink.index()))
        })
        .ok_or_else(|| Error::from(MuxError::WinLinkMissing))?;
    let notification =
        pane_moved_notification(mux, pane_key, source_window, old_index, source_window, destination_index);
    event_dispatch::fire(command.server(), notification);
    Ok(link)
}

/// Orchestrates the new-window branch of C `cmd_break_pane_exec()` after source unzoom.
/// A temporary window reference uses the original log label and is released before window-created.
/// # Panics
/// Resolved source/destination identities and transferred pane/screen records must remain live.
/// # Errors
/// Reports an occupied explicit destination index before detaching the pane.
fn break_new_window(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    index: Option<i32>,
    old_index: i32,
    current: &mut target::find_state::FindState,
) -> error::Result<WinLinkKey> {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let source_window = ctx
        .source()
        .window_key()
        .expect("source window key");
    let pane_key = ctx
        .source()
        .pane_key()
        .expect("source pane key");
    let destination_session = ctx
        .target()
        .session_key()
        .expect("destination session key");
    // Step 1: an occupied destination must fail before any source membership is removed.
    if let Some(index) = index {
        let index_in_use = mux.with_registry(|registry| {
            let session = registry
                .session(destination_session)
                .expect("destination session disappeared");
            session
                .winlink_at_index(index)
                .is_some()
        });
        if index_in_use {
            let error = Error::from(MuxError::WinLinkIndexInUse {
                index,
                format: WinLinkIndexFormat::Label,
            });
            ctx.report(&error);
            return Err(error);
        }
    }
    // Step 2: detach first, then construct/link the replacement while holding its temporary reference.
    detach_break_source(ctx);
    let window_key = create_break_window(ctx, arguments);
    let link = attach_break_window(ctx, index, window_key, pane_key);
    // Step 3: release precedes window-created, then pane-moved precedes selection and session redraw.
    window_lifecycle::release_window(command.server(), window_key, b"cmd_break_pane_exec");
    event_dispatch::fire(
        command.server(),
        Notification::WindowCreated(NotificationData::for_window(mux, window_key)),
    );
    let destination_index = mux.with_registry(|registry| {
        registry
            .winlink(link)
            .expect("destination link disappeared")
            .index()
    });
    let notification =
        pane_moved_notification(mux, pane_key, source_window, old_index, window_key, destination_index);
    event_dispatch::fire(command.server(), notification);
    select_broken_window(ctx, arguments, link, current);
    Ok(link)
}

/// Removes the source pane from order, clients, active history and layout in C `cmd_break_pane_exec()` order.
/// Model borrows end before each removal/lost-pane callback; the pane itself remains registered.
/// # Panics
/// The source pane and its window must remain live until layout detachment completes.
fn detach_break_source(ctx: &CmdCtx<'_, '_>) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let source_window = ctx
        .source()
        .window_key()
        .expect("source window key");
    let pane_key = ctx
        .source()
        .pane_key()
        .expect("source pane key");
    let (pane_id, previous_key, next_key) = mux.with_registry_mut(|registry| {
        let pane_id = registry
            .pane(pane_key)
            .expect("source pane disappeared")
            .id();
        let window = registry
            .window_storage_mut(source_window)
            .expect("source window disappeared");
        let previous = window.ordered_pane_neighbor(window.panes(), pane_key, false);
        let next = window.ordered_pane_neighbor(window.panes(), pane_key, true);
        window.remove_pane_order(pane_key);
        (pane_id, previous, next)
    });
    ServerActions::new(command.server()).remove_pane(pane_id);
    pane_selection::lose_pane(command.server(), source_window, pane_key, previous_key, next_key);
    layout_fix::close_pane(command.server(), pane_key);
}

/// Constructs the replacement window from C `cmd_break_pane_exec()` after source detachment.
/// Retains it under the original log label through later attachment/palette setup; initializes naming and borders.
/// # Panics
/// The source pane/window must remain live and any explicit name must already have passed validation.
fn create_break_window(ctx: &CmdCtx<'_, '_>, arguments: &Args) -> WindowKey {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let source_window = ctx
        .source()
        .window_key()
        .expect("source window key");
    let pane_key = ctx
        .source()
        .pane_key()
        .expect("source pane key");
    let target_client = ctx.target_client_key();
    let name = arguments.get(b'n');
    let (size, pixels) = mux.with_registry(|registry| {
        let window = registry
            .window_storage(source_window)
            .expect("source window disappeared");
        (window.size(), window.pixels())
    });
    let window_key =
        window_lifecycle::create_window(command.server(), size.width, size.height, pixels.width, pixels.height);
    mux.with_registry_mut(|registry| {
        registry
            .pane_mut(pane_key)
            .expect("source pane disappeared")
            .move_to_window(window_key);
    });
    Panes::new(mux).refresh_emulator_settings(pane_key);
    Windows::new(mux).retain_window(window_key, b"cmd_break_pane_exec");
    mux.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("source pane disappeared");
        mux.screens()
            .mark_style_changed(pane.model_key(), true);
        let window = registry
            .window_mut(window_key)
            .expect("new window disappeared");
        window.insert_pane_at(0, 0, pane_key);
        window.set_active(Some(pane_key));
        window.set_latest_client(target_client);
        if let Some(name) = name {
            window
                .rename(clean_name(mux.widths(), name, false).expect("validated window name must be cleanable"));
            window
                .options_mut()
                .set_number(b"automatic-rename", 0);
        }
    });
    if name.is_none() {
        let default_name = Windows::default_name(mux, window_key);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("new window disappeared")
                .rename(default_name);
        });
    }
    WindowBorder::new(command.ui()).set_fill_cells(window_key);
    window_key
}

/// Attaches and initializes the new window from C `cmd_break_pane_exec()` while its temporary reference is held.
/// Refreshes the moved pane's inherited palette before the caller releases the reference or emits events.
/// # Panics
/// The destination index must already be validated; pane, window and screen companion must remain live.
fn attach_break_window(
    ctx: &CmdCtx<'_, '_>,
    index: Option<i32>,
    window_key: WindowKey,
    pane_key: PaneKey,
) -> WinLinkKey {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let formats = command.formats();
    let destination_session = ctx
        .target()
        .session_key()
        .expect("destination session key");
    let attach_index = match index {
        Some(index) => index,
        None => {
            (-1 - formats
                .options(OptionOwner::Session(destination_session))
                .number(b"base-index")) as i32
        }
    };
    let link = session_links::attach(command.server(), destination_session, window_key, attach_index)
        .expect("validated destination index must accept the new window");
    layout_fix::init(command.server(), window_key, pane_key);

    // Option reads have no callbacks, so the palette can be moved out while preserving application overrides.
    let mut palette = take_moved_palette(ctx, pane_key);
    formats
        .options(OptionOwner::Pane(pane_key))
        .with_entry(palette::PANE_COLOURS, |entry| {
            palette::update_palette(&mut palette, entry);
        });
    mux.screens()
        .with_pane_mut(pane_key, |screens| *screens.colour_palette_mut() = palette)
        .expect("source pane screens disappeared");
    link
}

/// Selects and redraws the new-window branch of C `cmd_break_pane_exec()` after pane-moved notification.
/// Source session redraw/status always precedes destination-session effects, which are skipped when identical.
/// # Panics
/// Both sessions and the newly attached destination link must remain live.
fn select_broken_window(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    link: WinLinkKey,
    current: &mut target::find_state::FindState,
) {
    let command = ctx.command_borrow();
    let mux = command.mux();
    let actions = ServerActions::new(command.server());
    let source_session = ctx
        .source()
        .session_key()
        .expect("source session key");
    let destination_session = ctx
        .target()
        .session_key()
        .expect("destination session key");
    if arguments.flag_count(b'd') == 0 {
        let destination_index = mux.with_registry(|registry| {
            registry
                .winlink(link)
                .expect("destination link disappeared")
                .index()
        });
        session_links::select(command.server(), destination_session, destination_index);
        mux.with_registry(|registry| {
            current.fill_from_session(registry, destination_session, FindFlags::empty())
        });
        ctx.set_current_target(*current);
    }
    actions.redraw_session(source_session);
    if source_session != destination_session {
        actions.redraw_session(destination_session);
    }
    actions.status_session_group(source_session);
    if source_session != destination_session {
        actions.status_session_group(destination_session);
    }
}

/// Marks the moved model changed while detaching its palette for inherited-option refresh.
/// The caller restores the palette before notifications; no borrow crosses option reads.
///
/// # Panics
/// The moved pane and its screen companion must remain registered.
fn take_moved_palette(ctx: &CmdCtx<'_, '_>, key: PaneKey) -> colour::colour_palette::ColourPalette {
    let command = ctx.command_borrow();
    command
        .mux()
        .with_registry_and_screens_mut(|models, screens| {
            models
                .pane_mut(key)
                .expect("source pane disappeared")
                .insert_flags(window::flags::PaneFlags::CHANGED);
            let screens = screens
                .get_mut(key)
                .expect("source pane screens disappeared");
            mem::take(screens.colour_palette_mut())
        })
}

/// Prints the requested `cmd_break_pane_exec()` result using the destination's live format context.
/// Called after the pane has moved; expansion can reenter model queries without a registry borrow.
fn print_broken_target(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    session: SessionKey,
    link: WinLinkKey,
    pane: PaneKey,
) {
    if arguments.flag_count(b'P') == 0 {
        return;
    }
    let command = ctx.command_borrow();
    let template = arguments
        .get(b'F')
        .map_or(BREAK_PANE_TEMPLATE.as_bytes(), AsRef::as_ref);
    let expanded = FormatTree::expand_single(
        command.formats(),
        ctx.item_id(),
        template,
        ctx.target_client_key(),
        Some(session),
        Some(link),
        Some(pane),
    );
    ctx.print_data(&expanded);
}
