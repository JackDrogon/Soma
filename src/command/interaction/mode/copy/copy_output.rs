use super::commands::CopyCommandAction;
use super::copy_command_context::CopyCommandContext;
use super::copy_ctx::CopyCtx;
use super::copy_cursor::window_copy_scroll_to_ctx;
use super::copy_selection::window_copy_start_selection_ctx;
use crate::command::spawn::open_editor;
use crate::emulator::GridReader;
use crate::kernel::option_choices::ModeKeys;
use crate::ui::mode::ModeCtx;
use crate::ui::mode::copy::copy_selection::window_copy_clear_selection_ctx;
use crate::ui::mode::copy::grid_text::GridText;
use crate::ui::mode::copy::interaction::{CopyLineSelection, CopySelectionUnit};
use bstr::ByteSlice;

/// Append selection bytes when a session exists, then clear selection and request repaint.
/// Port of `window_copy_cmd_append_selection()`.
pub(super) fn window_copy_cmd_append_selection(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    if !command_state
        .session()
        .is_none()
    {
        CopyCtx::new(command_state.command(), context).copy_append_selection();
    }
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
/// Append selection bytes when a session exists, then clear selection and request mode cancellation.
/// Port of `window_copy_cmd_append_selection_and_cancel()`.
pub(super) fn window_copy_cmd_append_selection_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    if !command_state
        .session()
        .is_none()
    {
        CopyCtx::new(command_state.command(), context).copy_append_selection();
    }
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
/// Copy the repeated line suffix, clearing the temporary selection and restoring cursor/view for repaint.
/// Port of `window_copy_cmd_copy_end_of_line()`.
pub(super) fn window_copy_cmd_copy_end_of_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, false, false, false)
}
/// Copy the repeated line suffix and cancel when session-backed output is available; otherwise repaint.
/// Port of `window_copy_cmd_copy_end_of_line_and_cancel()`.
pub(super) fn window_copy_cmd_copy_end_of_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, false, false, true)
}
/// Pipe and copy the repeated line suffix, restoring cursor/view after clearing the temporary selection.
/// Port of `window_copy_cmd_copy_pipe_end_of_line()`.
pub(super) fn window_copy_cmd_copy_pipe_end_of_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, false, true, false)
}
/// Pipe and copy the repeated line suffix, requesting cancellation for session-backed output.
/// Port of `window_copy_cmd_copy_pipe_end_of_line_and_cancel()`.
pub(super) fn window_copy_cmd_copy_pipe_end_of_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, false, true, true)
}
/// Copy repeated whole lines, clearing temporary selection and restoring cursor/view for repaint.
/// Port of `window_copy_cmd_copy_line()`.
pub(super) fn window_copy_cmd_copy_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, true, false, false)
}
/// Copy repeated whole lines and cancel for session-backed output; otherwise clear, restore and repaint.
/// Port of `window_copy_cmd_copy_line_and_cancel()`.
pub(super) fn window_copy_cmd_copy_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, true, false, true)
}
/// Pipe and copy repeated whole lines, clearing temporary selection and restoring cursor/view for repaint.
/// Port of `window_copy_cmd_copy_pipe_line()`.
pub(super) fn window_copy_cmd_copy_pipe_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, true, true, false)
}
/// Pipe and copy repeated whole lines, requesting cancellation for session-backed output.
/// Port of `window_copy_cmd_copy_pipe_line_and_cancel()`.
pub(super) fn window_copy_cmd_copy_pipe_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(command_state.command(), context).copy_line_output(command_state, true, true, true)
}
/// Expand output options and copy present selection bytes only when a session exists, retaining selection.
/// Output may reenter the mode; no dispatcher repaint is requested. Port of `window_copy_cmd_copy_selection_no_clear()`.
pub(super) fn window_copy_cmd_copy_selection_no_clear(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let output = command_state.expanded_output(context, false);
    if output
        .session()
        .is_some()
    {
        let (paste, clipboard) = output.destinations();
        CopyCtx::new(command_state.command(), context).copy_selection(output.prefix(), paste, clipboard);
    }
    CopyCommandAction::Nothing
}
/// Copy using the no-clear handler, then clear selection and request repaint even if no bytes were copied.
/// Port of `window_copy_cmd_copy_selection()`.
pub(super) fn window_copy_cmd_copy_selection(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_selection_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
/// Copy using the no-clear handler, then clear selection and request cancellation even without output.
/// Port of `window_copy_cmd_copy_selection_and_cancel()`.
pub(super) fn window_copy_cmd_copy_selection_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_selection_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
/// Expand pipe/output options, queue the selection and deliver present bytes while retaining selection.
/// An absent selection does not start a pipe job; no repaint is requested.
/// Port of `window_copy_cmd_copy_pipe_no_clear()`.
pub(super) fn window_copy_cmd_copy_pipe_no_clear(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let output = command_state.expanded_output(context, true);
    let (paste, clipboard) = output.destinations();
    CopyCtx::new(command_state.command(), context).copy_pipe(
        output.session(),
        output.prefix(),
        output.command(),
        paste,
        clipboard,
    );
    CopyCommandAction::Nothing
}
/// Pipe/copy using the no-clear handler, then clear selection and request repaint.
/// Port of `window_copy_cmd_copy_pipe()`.
pub(super) fn window_copy_cmd_copy_pipe(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
/// Pipe/copy using the no-clear handler, then clear selection and request cancellation.
/// Port of `window_copy_cmd_copy_pipe_and_cancel()`.
pub(super) fn window_copy_cmd_copy_pipe_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
/// Queue selection bytes to the expanded/default pipe command without paste/clipboard output or selection clearing.
/// An absent selection starts no job. Request the dispatcher's position-line redraw.
/// Port of `window_copy_cmd_pipe_no_clear()`.
pub(super) fn window_copy_cmd_pipe_no_clear(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let output = command_state.expanded_output(context, true);
    let _ = CopyCtx::new(command_state.command(), context).copy_pipe_bytes(output.session(), output.command());
    CopyCommandAction::Move
}
/// Queue pipe-only output, then clear selection and request repaint.
/// Port of `window_copy_cmd_pipe()`.
pub(super) fn window_copy_cmd_pipe(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
/// Queue pipe-only output, then clear selection and request cancellation.
/// Port of `window_copy_cmd_pipe_and_cancel()`.
pub(super) fn window_copy_cmd_pipe_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}

/// Select shell output around the cursor, or the entire backing grid with `-a`.
/// Empty ranges leave selection unchanged; Vi converts the exclusive range end to an inclusive cell.
/// Clears the previous selection before moving either endpoint. Port of `window_copy_cmd_select_output()`.
pub(super) fn window_copy_cmd_select_output(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let all = command
        .wargs()
        .flag_count(b'a')
        != 0;
    let range = {
        let data = command
            .state()
            .borrow();
        let Some((start, mut end)) = data.output_range(all) else {
            return CopyCommandAction::Nothing;
        };
        let grid = data
            .backing()
            .grid();
        let text = GridText::new(grid);
        if text
            .range_bytes(start, end)
            .is_none()
        {
            return CopyCommandAction::Nothing;
        }
        // Vi's inclusive selection ends on the final cell, or on the preceding unwrapped row's newline.
        if data.mode_keys() == ModeKeys::Vi {
            end.x = end
                .x
                .min(
                    text.copy_line_length(end.y)
                        .0,
                );
            if end.x == 0 && end.y > 0 {
                end.y -= 1;
                let (length, wrapped) = text.copy_line_length(end.y);
                end.x = if wrapped && length > 0 { length - 1 } else { length };
            } else {
                let mut reader = GridReader::new(grid, end.x, end.y);
                reader.cursor_left(true);
                (end.x, end.y) = reader.cursor();
            }
        }
        (start, end)
    };
    let (start, end) = range;
    window_copy_clear_selection_ctx(context);
    {
        let mut data = command
            .state()
            .borrow_mut();
        let mode = data
            .selection_mut()
            .mode_mut();
        mode.line = CopyLineSelection::None;
        mode.rectangle = false;
        mode.unit = CopySelectionUnit::Char;
    }
    window_copy_scroll_to_ctx(command.command(), context, start.x, start.y, 1);
    window_copy_start_selection_ctx(context);
    window_copy_scroll_to_ctx(command.command(), context, end.x, end.y, 1);
    CopyCommandAction::Redraw
}

/// Expand destinations before extracting shell-output bytes, then pipe and/or copy them in that order.
/// Missing sessions or ranges skip delivery, but still clear selection and request a repaint.
/// Shared output phase of `window_copy_cmd_copy_output()` and its pipe variants; bytes outlive state borrows.
fn send_output(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext,
    pipe: bool,
    copy: bool,
) -> CopyCommandAction {
    let output = command.expanded_output(context, pipe);
    if output
        .session()
        .is_some()
    {
        let bytes = command
            .state()
            .borrow()
            .output_bytes(
                command
                    .wargs()
                    .flag_count(b'a')
                    != 0,
            );
        if let Some(bytes) = bytes {
            let mut context = CopyCtx::new(command.command(), context);
            if pipe {
                context.pipe_buffer(output.session(), output.command(), &bytes);
            }
            if copy {
                let (paste, clipboard) = output.destinations();
                context.copy_buffer(output.prefix(), bytes, paste, clipboard);
            }
        }
    }
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}

/// Copy the current shell-output range (all backing text with `-a`), then clear selection and repaint.
/// No session or extractable range skips delivery. Port of `window_copy_cmd_copy_output()`.
pub(super) fn window_copy_cmd_copy_output(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    send_output(context, command, false, true)
}

/// Pipe shell-output bytes before paste/clipboard delivery, then clear selection and repaint.
/// `-a` includes the entire backing grid; no session/range skips delivery. Port of `window_copy_cmd_copy_pipe_output()`.
pub(super) fn window_copy_cmd_copy_pipe_output(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    send_output(context, command, true, true)
}

/// Queue shell-output bytes for the expanded/default command without paste or clipboard delivery.
/// Clears selection and repaints even without a session/range. Port of `window_copy_cmd_pipe_output()`.
pub(super) fn window_copy_cmd_pipe_output(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    send_output(context, command, true, false)
}

/// Expand the optional editor command and hand copied bytes to the editor's owned input lifecycle.
/// Called without a copy-state borrow because expansion and editor setup may reenter mode dispatch.
///
/// # Panics
/// Panics if the caller has not established an issuing client.
fn open_buffer(context: &ModeCtx<'_>, command: &CopyCommandContext, bytes: &[u8]) {
    let editor = command
        .wargs()
        .string(0)
        .filter(|value| !value.is_empty())
        .map(|value| command.expand_format(context, value));
    open_editor(
        command.command(),
        command
            .client()
            .expect("open command has a client"),
        bytes,
        editor
            .as_ref()
            .map(|editor| editor.as_bstr()),
        crate::ui::pane::EditorContinuation::Discard,
    );
}

/// Open an active character/line selection in the issuing client's editor without clearing it.
/// Missing clients or selection bytes are no-ops; extraction finishes before editor callbacks.
/// Port of `window_copy_cmd_open_selection()`.
pub(super) fn window_copy_cmd_open_selection(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    if command
        .client()
        .is_none()
    {
        return CopyCommandAction::Nothing;
    }
    let selected = {
        let data = command
            .state()
            .borrow();
        data.screen()
            .selection()
            .is_some()
            || data
                .selection()
                .mode()
                .line
                != CopyLineSelection::None
    };
    if selected && let Some(bytes) = CopyCtx::new(command.command(), context).copy_selection_bytes() {
        open_buffer(context, command, &bytes);
    }
    CopyCommandAction::Nothing
}

/// Open shell output around the cursor (the entire backing grid with `-a`) without changing selection.
/// Missing clients or output ranges are no-ops; owned bytes cross editor setup without a state borrow.
/// Port of `window_copy_cmd_open_output()`.
pub(super) fn window_copy_cmd_open_output(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    if command
        .client()
        .is_none()
    {
        return CopyCommandAction::Nothing;
    }
    let bytes = command
        .state()
        .borrow()
        .output_bytes(
            command
                .wargs()
                .flag_count(b'a')
                != 0,
        );
    if let Some(bytes) = bytes {
        open_buffer(context, command, &bytes);
    }
    CopyCommandAction::Nothing
}
#[cfg(test)]
mod tests {
    use super::super::interaction::{CopyCursorDrag, CopyLineSelection};
    use crate::emulator::grid::LineFlags;
    use crate::emulator::test_support::grid::{set_cell, standalone_grid};
    use crate::kernel::attributes::CellAttributes;
    use crate::kernel::cell::{Cell, CellFlags};
    use crate::kernel::geometry::Point;
    use crate::kernel::option_choices::ModeKeys;
    use crate::text::utf8::Utf8Char;
    use crate::ui::mode::copy::grid_text::GridText;
    use crate::ui::mode::copy::test_support;
    use crate::ui::test_support as U;
    use bstr::ByteSlice;

    #[test]
    fn output_ranges_preserve_wrapped_spaces_and_exclude_prompt_text() {
        let mut grid = test_support::text_grid(4, b"ab  cd  ");
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        let text = GridText::new(&grid);
        assert_eq!(
            text.range_bytes(
                Point {
                    x: 1,
                    y: 0
                },
                Point {
                    x: 2,
                    y: 1
                }
            ),
            Some(b"b  cd".to_vec())
        );
        assert_eq!(
            text.range_bytes(
                Point {
                    x: 0,
                    y: 0
                },
                Point {
                    x: 4,
                    y: 0
                }
            ),
            Some(b"ab  ".to_vec())
        );
        assert_eq!(
            text.range_bytes(
                Point {
                    x: 1,
                    y: 1
                },
                Point {
                    x: 1,
                    y: 1
                }
            ),
            None
        );
    }

    mod line_boundaries {
        use super::*;

        /// Given a wrapped row with trailing spaces, when copying a subrange, then only the full row omits its newline.
        #[test]
        fn bounds_preserve_wrapped_spaces_and_partial_newlines() {
            // Given
            let mut grid = test_support::text_grid(4, b"ab  ");
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            for (start, end, expected) in
                [(0, 4, b"ab  ".as_slice()), (1, 3, b"b \n"), (4, 4, b""), (4, 2, b""), (0, 8, b"ab  ")]
            {
                let mut bytes = Vec::new();
                // When
                U::copy_mode::append_selected_line(&GridText::new(&grid), &mut bytes, 0, start, end);
                // Then
                assert_eq!(bytes, expected, "range {start}..{end}");
            }
        }
    }

    #[test]
    fn reversed_selection_keeps_spaces_on_wrapped_rows() {
        let (_core, mut state) = test_support::copy_state(4, 2);
        let mut grid = standalone_grid(4, 2, 0);
        for (column, byte) in b"ab  "
            .iter()
            .copied()
            .enumerate()
        {
            set_cell(
                &mut grid,
                column as u32,
                0,
                &Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                },
            );
        }
        set_cell(
            &mut grid,
            0,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'c'),
                ..Cell::default()
            },
        );
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 0,
                    y: 1,
                },
                Point {
                    x: 1,
                    y: 0,
                },
            );
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::RightLeft;
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Emacs), Some(b"b  ".to_vec()));
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Vi), Some(b"b  c".to_vec()));
    }

    #[test]
    fn empty_selection_remains_present_after_emacs_strips_the_newline() {
        let (_core, mut state) = test_support::copy_state(4, 1);
        let grid = standalone_grid(4, 1, 0);
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Emacs), None);
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Emacs), Some(Vec::new()));
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Vi), Some(b"\n".to_vec()));
    }

    #[test]
    fn owned_selection_handoff_preserves_bytes_and_c_prefix_truncation() {
        let (core, mut state) = crate::command::test_support::root::copy_state(4, 1);
        {
            // The test root starts without the schema defaults; create the entry before assigning it.
            let global_options = core
                .mux_borrow()
                .globals()
                .global_options();
            let mut global_options = global_options.borrow_mut();
            let definition =
                crate::config::options::OptionDef::find(b"buffer-limit").expect("buffer-limit is in the schema");
            global_options.set_default(definition, None);
            global_options.set_number(b"buffer-limit", 10);
        }
        let mut grid = standalone_grid(4, 1, 0);
        for (column, byte) in [b'a', 0xff, b'b']
            .into_iter()
            .enumerate()
        {
            set_cell(
                &mut grid,
                column as u32,
                0,
                &Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                },
            );
        }
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        state
            .selection_mut()
            .restore_endpoints(
                Point::default(),
                Point {
                    x: 2,
                    y: 0,
                },
            );
        let bytes = state
            .selection_bytes(&grid, ModeKeys::Vi)
            .unwrap();
        let buffers = core
            .format_borrow()
            .buffers();
        let mutation = buffers.prepare_add(1, Some(b"copy\0ignored"), bytes);
        buffers
            .commit(mutation)
            .unwrap();
        let top = buffers
            .get_top()
            .unwrap();
        assert_eq!(top.name(), b"copy0".as_bstr());
        assert_eq!(top.data(), b"a\xffb");
        let mutation = buffers.prepare_add(1, None, Vec::new());
        buffers
            .commit(mutation)
            .unwrap();
        assert_eq!(
            buffers
                .get_top()
                .unwrap()
                .name(),
            top.name()
        );
    }

    #[test]
    fn selection_text_preserves_wrapping_and_inclusive_vi_endpoint() {
        let (_core, mut state) = test_support::copy_state(4, 2);
        let mut grid = standalone_grid(4, 2, 0);
        for (row, text) in [(0, b"abcd"), (1, b"efgh")] {
            for (column, &byte) in text
                .iter()
                .enumerate()
            {
                set_cell(
                    &mut grid,
                    column as u32,
                    row,
                    &Cell {
                        character: Utf8Char::from_byte(byte),
                        ..Cell::default()
                    },
                );
            }
        }
        state
            .selection_mut()
            .restore_endpoints(
                Point {
                    x: 1,
                    y: 0,
                },
                Point {
                    x: 2,
                    y: 1,
                },
            );
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Emacs), Some(b"bcd\nef".to_vec()));
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Vi), Some(b"bcd\nefg".to_vec()));
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Vi), Some(b"bcdefg".to_vec()));
        state
            .selection_mut()
            .mode_mut()
            .rectangle = true;
        state
            .selection_mut()
            .mode_mut()
            .dragging = CopyCursorDrag::EndSelection;
        state
            .cursor_mut()
            .position_mut()
            .x = 2;
        assert_eq!(state.selection_bytes(&grid, ModeKeys::Vi), Some(b"bc\nfg".to_vec()));
    }

    #[test]
    fn copy_line_keeps_tabs_acs_and_raw_character_bytes() {
        let mut grid = standalone_grid(5, 1, 0);
        for (column, cell) in [
            Cell {
                character: Utf8Char::from_byte(b' '),
                flags: CellFlags::TAB,
                ..Cell::default()
            },
            Cell {
                character: Utf8Char::from_byte(b' '),
                flags: CellFlags::PADDING,
                ..Cell::default()
            },
            Cell {
                character: Utf8Char::from_byte(b'q'),
                attributes: CellAttributes::CHARSET,
                ..Cell::default()
            },
            Cell {
                character: Utf8Char::from_parts(&[0xff], 1),
                ..Cell::default()
            },
        ]
        .iter()
        .enumerate()
        {
            set_cell(&mut grid, column as u32, 0, cell);
        }
        let mut bytes = Vec::new();
        U::copy_mode::append_selected_line(&GridText::new(&grid), &mut bytes, 0, 0, 4);
        assert_eq!(bytes, b"\t\xe2\x94\x80\xff\n");
    }
}
