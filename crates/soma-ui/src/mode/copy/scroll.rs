use std::cell::RefCell;

use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_kernel::colour::colour::Colour;

use super::copy_mode_state::CopyModeState;
use super::copy_render_state::{window_copy_write_line_ctx, window_copy_write_mode_line_ctx};
use super::copy_view::write_pane;
use crate::mode::mode_ctx::ModeCtx;

/// Scrolls buffered display rows, repairs exposed/selection rows, then restores the display cursor.
pub fn scroll_copy_mode_screen(
    context: &mut ModeCtx<'_>,
    state: &RefCell<CopyModeState>,
    delete_lines: bool,
    count: u32,
    screen_height: u32,
    selection_active: bool,
    cursor: (u32, u32),
) {
    // Step 1: shift the resident screen before rendering newly exposed rows.
    let ui = context.ui();
    let mut writer_state = {
        let mut data = state.borrow_mut();
        ui.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, data.screen_mut());
            writer.cursor_move(Some(0), Some(0), false);
            if delete_lines {
                writer.delete_line(count, Colour::Default);
            } else {
                writer.insert_line(count, Colour::Default);
            }
            writer.into_state()
        })
    };
    // Step 2: repair rows in upstream order, releasing screen borrows around formats.
    if delete_lines {
        // An oversized repeat skips C's wrapped exposed range but still repairs its header.
        if count <= screen_height {
            for row in screen_height - count..screen_height {
                writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
            }
        }
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, 0);
        if screen_height > 1 {
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, 1);
        }
        if screen_height > 3 {
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, screen_height - 2);
        }
        if selection_active && screen_height > count {
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, screen_height - count - 1);
        }
    } else {
        for row in 0..count {
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
        }
        if selection_active && screen_height > count {
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, count);
        } else if count == 1 {
            writer_state = window_copy_write_mode_line_ctx(context, writer_state, 1);
        }
    }
    // Step 3: finish the resident display before publishing redraw flags.
    let mut data = state.borrow_mut();
    ui.with_writer(|borrow| {
        let mut writer = ScreenWriter::resume(borrow, data.screen_mut(), writer_state);
        writer.cursor_move(Some(cursor.0), Some(cursor.1), false);
        writer.finish();
    });
    drop(data);
    use soma_emulator::pane_screens::ScreenFlags;
    ui.mux()
        .screens()
        .insert_flags(context.pane_key(), ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
}

/// Scrolls direct pane output and repairs exposed rows before restoring the saved cursor and scrollbar.
pub fn scroll_copy_pane(
    context: &mut ModeCtx<'_>,
    delete_lines: bool,
    count: u32,
    screen_height: u32,
    selection_active: bool,
    cursor: (u32, u32),
) {
    let ui = context.ui();
    write_pane(context, |context, writer| {
        writer.cursor_move(Some(0), Some(0), false);
        if delete_lines {
            writer.delete_line(count, Colour::Default);
            if count <= screen_height {
                for row in screen_height - count..screen_height {
                    window_copy_write_line_ctx(context, writer, row);
                }
            }
            window_copy_write_line_ctx(context, writer, 0);
            if screen_height > 1 {
                window_copy_write_line_ctx(context, writer, 1);
            }
            if screen_height > 3 {
                window_copy_write_line_ctx(context, writer, screen_height - 2);
            }
            if selection_active && screen_height > count {
                window_copy_write_line_ctx(context, writer, screen_height - count - 1);
            }
        } else {
            writer.insert_line(count, Colour::Default);
            for row in 0..count {
                window_copy_write_line_ctx(context, writer, row);
            }
            if selection_active && screen_height > count {
                window_copy_write_line_ctx(context, writer, count);
            } else if count == 1 {
                window_copy_write_line_ctx(context, writer, 1);
            }
        }
        writer.cursor_move(Some(cursor.0), Some(cursor.1), false);
    });
    soma_mux::window::panes::Panes::new(ui.mux()).redraw_scrollbar(context.pane_key());
}
