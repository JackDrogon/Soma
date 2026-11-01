use soma_command::command_borrow::CommandBorrow;
use soma_config::options::option_owner::OptionOwner;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_state::DueDeadline;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_ui::mode::copy::copy_mode_state::CopyModeState;
use soma_ui::mode::copy::copy_render_state::window_copy_write_mode_line_ctx;
use soma_ui::mode::copy::interaction::CopyRecentreState;
use soma_ui::mode::copy::mode::window_copy_common_init;
use soma_ui::mode::descriptor::ModeInitArgs;
use soma_ui::mode::id::ModeId;
use soma_ui::mode::mode_ctx::ModeCtx;
use soma_ui::mode::modes::Modes;
use tokio::time::Instant;

use super::commands::{WINDOW_COPY_DRAG_REPEAT_TIME, WINDOW_COPY_REFRESH_INTERVAL};
use super::copy_selection::window_copy_handle_drag_deadline;
use super::scroll::window_copy_handle_refresh_deadline;

/// Arms an instance's independently ordered drag or refresh deadline.
pub(super) fn window_copy_arm_deadline_ctx(context: &mut ModeCtx<'_>, kind: DeadlineKind) {
    let state = context.state::<CopyModeState>();
    let (order, interval) = {
        let data = state.borrow();
        match kind {
            DeadlineKind::CopyDrag => (
                data.drag_deadline_order()
                    .expect("copy mode has no drag deadline order"),
                WINDOW_COPY_DRAG_REPEAT_TIME,
            ),
            DeadlineKind::CopyRefresh => (
                data.refresh_deadline_order()
                    .expect("copy mode has no refresh deadline order"),
                WINDOW_COPY_REFRESH_INTERVAL,
            ),
            _ => return,
        }
    };
    let ui = context.ui();
    let owner = context
        .id()
        .deadline_owner();
    ui.mux()
        .deadlines()
        .arm(owner, kind, order, Instant::now() + interval);
}

/// Synchronizes a same-pane copy backing without committing the refresh counters.
pub(super) fn window_copy_sync_backing_ctx(context: &mut ModeCtx<'_>) -> bool {
    let source = context.source_pane_key();
    let pane = context.pane_key();
    let state = context.state::<CopyModeState>();
    let mut data = state.borrow_mut();
    if data.is_view_mode() || source != Some(pane) {
        return false;
    }
    let mux = context
        .ui()
        .mux();
    mux.screens()
        .with_pane(context.pane_key(), |pane| data.sync_backing(pane.base()))
        .expect("copy source screens are registered")
}

/// Routes a due copy deadline only to its owning live mode instance.
pub fn window_copy_handle_deadline(command: CommandBorrow<'_>, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() {
        return;
    }
    Modes::new(command.ui()).with_mode(id, |context| match due.kind {
        DeadlineKind::CopyDrag => window_copy_handle_drag_deadline(command, context),
        DeadlineKind::CopyRefresh => window_copy_handle_refresh_deadline(context),
        _ => {}
    });
}

/// Clones the source backing and interprets copy-mode flags before drawing the initial display.
pub(crate) fn window_copy_init(
    command: CommandBorrow<'_>,
    context: &mut ModeCtx<'_>,
    arguments: ModeInitArgs<'_>,
) -> bool {
    // Step 1: install state before source cloning and any reentrant row rendering.
    let ui = command.ui();
    let formats = command.formats();
    let state = window_copy_common_init(context, false);
    let source = context
        .source_pane_key()
        .expect("copy mode has a source pane");
    let arguments = arguments
        .arguments
        .expect("copy mode requires command arguments");
    let trim = source != context.pane_key();
    let (backing, backing_cursor, source_window) = command
        .mux()
        .with_registry_and_screens(|registry, screens| {
            let source = registry
                .pane(source)
                .expect("copy source pane is registered");
            let base = screens
                .get(source.model_key())
                .expect("copy source screens are registered")
                .base();
            let mut data = state.borrow_mut();
            let (backing, cursor) = data.clone_backing(ui.screen_resources(), base, trim, true);
            data.sync_snapshot(base.grid());
            data.screen_mut()
                .set_hyperlinks(
                    base.hyperlinks()
                        .cloned(),
                );
            (
                backing,
                cursor,
                source
                    .window_key()
                    .expect("copy source has a window"),
            )
        });
    // Step 2: map the source cursor before committing the backing and command flags.
    let (cursor_x, cursor_y, screen_height) = {
        let mut data = state.borrow_mut();
        let cursor_x = data.cursor_offset(
            backing.grid(),
            formats.options(OptionOwner::Window(source_window)),
            backing_cursor.0,
            data.screen()
                .grid()
                .width(),
        );
        data.initialize_copy_cursor(backing.grid(), backing_cursor, cursor_x);
        data.replace_backing(backing);
        data.set_scroll_exit(arguments.flag_count(b'e') != 0);
        data.set_hide_position(arguments.flag_count(b'H') != 0);
        (
            cursor_x,
            data.position()
                .y,
            data.screen()
                .grid()
                .height(),
        )
    };
    // Step 3: release the screen borrow around each row, then restore the display cursor.
    let mut writer_state = {
        let mut data = state.borrow_mut();
        ui.with_writer(|borrow| ScreenWriter::start(borrow, data.screen_mut()).into_state())
    };
    for row in 0..screen_height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    let mut data = state.borrow_mut();
    ui.with_writer(|borrow| {
        let mut writer = ScreenWriter::resume(borrow, data.screen_mut(), writer_state);
        writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
        writer.finish();
    });
    data.set_recentre(CopyRecentreState::Middle, 0);
    true
}

#[cfg(test)]
mod tests {
    use soma_kernel::colour::colour::{AnsiColour, Colour};
    use soma_ui::mode::copy::mode::{WINDOW_VIEW_MODE, window_copy_add, window_copy_with_current_mode};

    use super::*;
    use crate::test_fixtures::root::PaneFixture;

    mod deadlines {
        use super::*;

        #[test]
        fn initialization_registers_independent_timers_and_reset_cancels_them() {
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;

            use crate::mode::entry::ModeEntry;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_VIEW_MODE,
                None,
                None,
                None
            ));
            let owner = window_copy_with_current_mode(core.ui_borrow(), pane, |context| {
                let state = context.state::<CopyModeState>();
                {
                    let data = state.borrow();
                    let drag = data
                        .drag_deadline_order()
                        .expect("drag rank not allocated");
                    let refresh = data
                        .refresh_deadline_order()
                        .expect("refresh rank not allocated");
                    assert_ne!(drag, refresh, "copy timers share a rank");
                }
                window_copy_arm_deadline_ctx(context, DeadlineKind::CopyDrag);
                window_copy_arm_deadline_ctx(context, DeadlineKind::CopyRefresh);
                context
                    .id()
                    .deadline_owner()
            })
            .expect("copy mode remains live");
            assert!(
                core.mux_borrow()
                    .deadlines()
                    .is_armed(owner, DeadlineKind::CopyDrag),
                "drag timer not registered"
            );
            assert!(
                core.mux_borrow()
                    .deadlines()
                    .is_armed(owner, DeadlineKind::CopyRefresh),
                "refresh timer not registered"
            );
            pane_mode::reset_pane(core.server_borrow(), pane);
            assert!(
                !core
                    .mux_borrow()
                    .deadlines()
                    .is_armed(owner, DeadlineKind::CopyDrag),
                "drag timer survived reset"
            );
            assert!(
                !core
                    .mux_borrow()
                    .deadlines()
                    .is_armed(owner, DeadlineKind::CopyRefresh),
                "refresh timer survived reset"
            );
        }
    }

    mod view_add {
        use super::*;

        #[test]
        fn literal_output_stops_at_the_first_nul() {
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_VIEW_MODE,
                None,
                None,
                None
            ));
            window_copy_add(core.ui_borrow(), pane, false, |out| out.bytes(b"word\0ignored"));
            let presentation = core
                .format_borrow()
                .presentation();
            assert_eq!(
                presentation
                    .copy_line(pane, 0)
                    .unwrap()
                    .as_slice(),
                b"word"
            );
            let mode = window_copy_with_current_mode(core.ui_borrow(), pane, |context| context.id()).unwrap();
            assert_eq!(
                Modes::new(core.ui_borrow()).with_mode(mode, |context| {
                    let state = context.state::<CopyModeState>();
                    state
                        .borrow()
                        .current_offset()
                }),
                Some((0, 0))
            );
            pane_mode::reset_pane(core.server_borrow(), pane);
        }

        #[test]
        fn parses_escapes_into_backing() {
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(crate::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_VIEW_MODE,
                None,
                None,
                None
            ));
            for _ in 0..2 {
                window_copy_add(core.ui_borrow(), pane, true, |out| out.bytes(b"\x1b[31mred"));
            }
            window_copy_with_current_mode(core.ui_borrow(), pane, |context| {
                let state = context.state::<CopyModeState>();
                let data = state.borrow();
                let grid = data
                    .backing()
                    .grid();
                for row in 0..2 {
                    for (column, byte) in b"red"
                        .iter()
                        .copied()
                        .enumerate()
                    {
                        let cell = grid.cell(column as u32, row);
                        assert_eq!(
                            cell.character
                                .as_bytes(),
                            &[byte],
                            "backing cell {column},{row}"
                        );
                        assert_eq!(
                            cell.foreground,
                            Colour::Basic(AnsiColour::Red),
                            "backing colour {column},{row}"
                        );
                    }
                }
            })
            .expect("view mode remains live");
            pane_mode::reset_pane(core.server_borrow(), pane);
        }
    }
}
