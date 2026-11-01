use std::ptr;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_interaction::mode::copy::copy_render_state::window_copy_set_line_numbers;
use soma_interaction::mode::copy::copy_selection::window_copy_start_drag;
use soma_interaction::mode::copy::scroll::{window_copy_pagedown, window_copy_pageup, window_copy_scroll};
use soma_interaction::mode::entry::ModeEntry;
use soma_kernel::model_key::PaneKey;
use soma_kernel::mouse::MouseEvent;
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_language::catalogue::mode::CMD_CLOCK_MODE_ENTRY;
use soma_language::command::Command;
use soma_server::pane_mode;
use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;
use soma_ui::mode::copy::mode::WINDOW_COPY_MODE;
use soma_ui::mode::descriptor::WindowModeDescriptor;

const _: [&WindowModeDescriptor; 2] = [&WINDOW_CLOCK_MODE, &WINDOW_COPY_MODE];

pub(crate) const CMD_COPY_MODE_EXEC: CmdExec = cmd_copy_mode_exec;
/// Executes `copy-mode` and `clock-mode`, port of `cmd_copy_mode_exec()` in `cmd-copy-mode.c`.
/// Resets with `-q`, or starts the selected mode in `-t`/mouse (`-M`) context with optional `-s` source.
/// Passes mode flags to initialization, then handles `-u`/`-d` paging and `-S` scrollbar drag with `-e`
/// exit-on-bottom. Mouse targets outside the invoking client's session are ignored.
/// # Panics
/// Panics if a resolved pane or invoking scrollbar client is absent.
/// # Errors
/// This handler returns no command errors; ignored mouse targets complete normally.
fn cmd_copy_mode_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let command_pack = ctx.command_borrow();
    let arguments = command.args();
    let mut target = *ctx.target();
    // Step 1: handle reset and mouse target guards before installing either mode.
    if arguments.flag_count(b'q') != 0 {
        pane_mode::reset_all(
            command_pack.server(),
            target
                .pane_key()
                .expect("copy target has a pane"),
        );
        return Ok(QueueFlow::Normal);
    }
    let (key, mut mouse) = ctx.input_event();
    if arguments.flag_count(b'M') != 0 {
        if !command_pack
            .mux()
            .with_registry(|registry| target.fill_from_mouse(registry, &mouse, FindFlags::empty()))
        {
            return Ok(QueueFlow::Normal);
        }
        let client_session = command_pack
            .clients()
            .with_clients(|clients| {
                clients
                    .client(ctx.client_key()?)
                    .and_then(|client| client.session_key())
            });
        if client_session != target.session_key() {
            return Ok(QueueFlow::Normal);
        }
    }
    let pane = target
        .pane_key()
        .expect("copy target has a pane");
    if ptr::eq(command.entry(), &CMD_CLOCK_MODE_ENTRY) {
        ModeEntry::new(command_pack).set_pane(pane, None, &WINDOW_CLOCK_MODE, Some(ctx.item_id()), None, None);
        return Ok(QueueFlow::Normal);
    }
    let source = if arguments.flag_count(b's') != 0 {
        ctx.source()
            .pane_key()
    } else {
        Some(pane)
    };
    let line_numbers = !key.is_mouse();
    // Step 2: initialize copy mode before starting selection drag or moving its viewport.
    // Mode initialization gets its own mutable arguments, never an alias to the queued command.
    let mut mode_arguments = arguments.copy_with_template(
        command_pack
            .clients()
            .queue()
            .list_groups(),
        command_pack
            .mux()
            .widths(),
        &[],
    );
    let started = ModeEntry::new(command_pack).set_pane(
        pane,
        source,
        &WINDOW_COPY_MODE,
        Some(ctx.item_id()),
        None,
        Some(&mut mode_arguments),
    );
    window_copy_set_line_numbers(command_pack, pane, line_numbers);
    if started && arguments.flag_count(b'M') != 0 {
        window_copy_start_drag(command_pack, ctx.client_key(), &mut mouse);
        ctx.set_mouse_event(mouse);
    }
    if arguments.flag_count(b'u') != 0 {
        window_copy_pageup(command_pack, pane, 0);
    }
    if arguments.flag_count(b'd') != 0 {
        window_copy_pagedown(command_pack, pane, 0, arguments.flag_count(b'e') as i32);
    }
    if arguments.flag_count(b'S') != 0 {
        // Step 3: scrollbar movement uses the viewport after paging and any mouse drag update.
        scroll_copy_mode(command, ctx, pane, &mouse);
    }
    Ok(QueueFlow::Normal)
}

/// Applies the scrollbar branch of `cmd_copy_mode_exec()` after mode initialization and paging.
/// Clientless commands are a no-op; the client borrow ends before copy mode is mutated.
/// # Panics
/// Panics if the invoking client key no longer names a live client.
fn scroll_copy_mode(command: &Command, ctx: &CmdCtx<'_, '_>, pane: PaneKey, mouse: &MouseEvent) {
    let command_pack = ctx.command_borrow();
    let arguments = command.args();
    let Some(client_key) = ctx.client_key() else {
        return;
    };
    let (slider, offset_y) = command_pack
        .clients()
        .with_clients(|clients| {
            let client = clients
                .client(client_key)
                .expect("scrollbar client is live");
            (
                client
                    .tty()
                    .slider_grab(),
                client
                    .tty()
                    .viewport()
                    .area
                    .origin
                    .y,
            )
        });
    window_copy_scroll(command_pack, pane, slider, mouse.y, offset_y, arguments.flag_count(b'e') != 0);
}
