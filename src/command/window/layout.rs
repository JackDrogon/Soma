use std::ptr;

use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Error, MuxError, Result};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::window::{CMD_NEXT_LAYOUT_ENTRY, CMD_PREVIOUS_LAYOUT_ENTRY};
use crate::server::{ServerActions, layout_fix};

use crate::events::{Notification, NotificationData};
use crate::mux::layout::custom::layout_dump;
use crate::mux::layout::preset_layout_index;
use crate::server::window_resizes::WindowResizes;

pub(in crate::command) const CMD_SELECT_LAYOUT_EXEC: CmdExec = cmd_select_layout_exec;

/// Executes `select-layout`, `next-layout`, and `previous-layout`, port of `cmd_select_layout_exec()`
/// in `cmd-select-layout.c`. Unzooms `-t`, snapshots the old layout, then cycles (`-n`/`-p`), spreads
/// (`-E`), restores (`-o`), or applies a preset/custom layout. Parse failures restore the saved-layout
/// slot and are reported; successful changes recalculate sizes, redraw, and notify in that order.
/// # Panics
/// Panics if the queue-resolved window or requested spread pane is no longer live.
/// # Errors
/// Reports and returns custom-layout parse failure after restoring the prior saved layout.
fn cmd_select_layout_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("layout target window key");
    // Step 1: unzoom and save the current layout before choosing its replacement.
    ServerActions::new(command_pack.server()).unzoom_window(window);
    let next = ptr::eq(command.entry(), &CMD_NEXT_LAYOUT_ENTRY) || arguments.flag_count(b'n') != 0;
    let previous = ptr::eq(command.entry(), &CMD_PREVIOUS_LAYOUT_ENTRY) || arguments.flag_count(b'p') != 0;
    let old_format = command_pack
        .clients()
        .with_clients(|clients| {
            ctx.target_client_key()
                .and_then(|key| clients.client(key))
                .is_some_and(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::CONTROL)
                        && !client
                            .flags()
                            .contains(ClientFlags::CONTROL_NEW_LAYOUTS)
                })
        });
    let old_layout = mux.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .replace_old_layout(None)
    });
    let base_index = command_pack
        .formats()
        .options(crate::config::options::OptionOwner::Window(window))
        .number(b"pane-base-index") as u32;
    let saved_layout = layout_dump(mux.mux(), base_index, window, false, old_format);
    mux.with_registry_mut(|registry| {
        registry
            .window_mut(window)
            .expect("layout window must be live")
            .replace_old_layout(saved_layout);
    });

    // Step 2: apply the requested layout; only parse errors restore the previous saved slot.
    match apply_requested_layout(
        command,
        ctx,
        next,
        previous,
        old_layout
            .as_ref()
            .map(|layout| layout.as_slice()),
    ) {
        Ok(false) => return Ok(QueueFlow::Normal),
        Ok(true) => {}
        Err(error) => {
            ctx.report(&error);
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .expect("layout window must be live")
                    .replace_old_layout(old_layout);
            });
            return Err(error);
        }
    }

    // Step 3: publish changed geometry only after a replacement was actually applied.
    WindowResizes::new(command_pack.server()).recalculate_all(false);
    ServerActions::new(command_pack.server()).redraw_window(window);
    crate::server::event_dispatch::fire(
        command_pack.server(),
        Notification::WindowLayoutChanged(NotificationData::for_window(mux, window)),
    );
    Ok(QueueFlow::Normal)
}

/// Applies the selection section of `cmd_select_layout_exec()` to a saved, unzoomed target.
/// Returns false when no layout was named; leaves rollback and notification to the caller.
/// # Panics
/// Panics if the queue-resolved window or spread target pane is absent.
/// # Errors
/// Returns the custom-layout parse failure without reporting it or restoring the saved slot.
fn apply_requested_layout(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    next: bool,
    previous: bool,
    old_layout: Option<&[u8]>,
) -> Result<bool> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let window = target
        .window_key()
        .expect("layout target window key");
    if next || previous {
        if next {
            layout_fix::set_next(command_pack.server(), window);
        } else {
            layout_fix::set_previous(command_pack.server(), window);
        }
        return Ok(true);
    }
    if arguments.flag_count(b'E') != 0 {
        layout_fix::spread_out(
            command_pack.server(),
            target
                .pane_key()
                .expect("layout target pane key"),
        );
        return Ok(true);
    }
    let layout_name: Option<&[u8]> = if arguments.count() != 0 {
        Some(
            arguments
                .string(0)
                .expect("layout argument must be text")
                .as_ref(),
        )
    } else if arguments.flag_count(b'o') != 0 {
        old_layout
    } else {
        None
    };
    if arguments.flag_count(b'o') == 0 {
        let layout = if let Some(layout_name) = layout_name {
            preset_layout_index(layout_name)
        } else {
            command_pack
                .mux()
                .with_registry(|registry| {
                    registry
                        .window(window)
                        .expect("layout window must be live")
                        .last_layout()
                })
        };
        if let Some(layout) = layout {
            layout_fix::set_select(command_pack.server(), window, layout as u32);
            return Ok(true);
        }
    }
    let Some(layout_name) = layout_name else {
        return Ok(false);
    };
    if let Err(cause) =
        crate::server::custom_layout::apply_custom_layout(command_pack.server(), window, layout_name)
    {
        let error = Error::from(MuxError::LayoutApply {
            layout: layout_name.into(),
            cause: Box::new(cause),
        });
        return Err(error);
    }
    Ok(true)
}
