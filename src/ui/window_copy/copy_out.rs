use super::*;

#[derive(Debug)]
pub(super) struct CopyOutput {
    prefix: Option<BString>,
    command: Option<BString>,
    session: Option<SessionKey>,
    set_paste: bool,
    set_clipboard: bool,
}

impl CopyOutput {
    pub(super) fn new(
        prefix: Option<BString>,
        command: Option<BString>,
        session: Option<SessionKey>,
        set_paste: bool,
        set_clipboard: bool,
    ) -> Self {
        Self {
            prefix,
            command,
            session,
            set_paste,
            set_clipboard,
        }
    }

    pub(super) fn prefix(&self) -> Option<&BStr> {
        self.prefix
            .as_deref()
            .map(|value| value.as_bstr())
    }

    pub(super) fn command(&self) -> Option<&BStr> {
        self.command
            .as_deref()
            .map(|value| value.as_bstr())
    }

    pub(super) fn session(&self) -> Option<SessionKey> {
        self.session
    }

    pub(super) fn destinations(&self) -> (bool, bool) {
        (self.set_paste, self.set_clipboard)
    }
}

pub(super) fn window_copy_cmd_append_selection(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    if !command_state
        .session
        .is_none()
    {
        CopyCtx::new(context).copy_append_selection();
    }
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_append_selection_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    if !command_state
        .session
        .is_none()
    {
        CopyCtx::new(context).copy_append_selection();
    }
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
pub(super) fn window_copy_cmd_copy_end_of_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, false, false, false)
}
pub(super) fn window_copy_cmd_copy_end_of_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, false, false, true)
}
pub(super) fn window_copy_cmd_copy_pipe_end_of_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, false, true, false)
}
pub(super) fn window_copy_cmd_copy_pipe_end_of_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, false, true, true)
}
pub(super) fn window_copy_cmd_copy_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, true, false, false)
}
pub(super) fn window_copy_cmd_copy_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, true, false, true)
}
pub(super) fn window_copy_cmd_copy_pipe_line(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, true, true, false)
}
pub(super) fn window_copy_cmd_copy_pipe_line_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_line_output(command_state, true, true, true)
}
pub(super) fn window_copy_cmd_copy_selection_no_clear(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let output = command_state.expanded_output(context, false);
    if output
        .session
        .is_some()
    {
        CopyCtx::new(context).copy_selection(
            output
                .prefix
                .as_ref()
                .map(|value| value.as_bstr()),
            output.set_paste,
            output.set_clipboard,
        );
    }
    CopyCommandAction::Nothing
}
pub(super) fn window_copy_cmd_copy_selection(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_selection_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_copy_selection_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_selection_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
pub(super) fn window_copy_cmd_copy_pipe_no_clear(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let output = command_state.expanded_output(context, true);
    CopyCtx::new(context).copy_pipe(
        output.session,
        output
            .prefix
            .as_ref()
            .map(|value| value.as_bstr()),
        output
            .command
            .as_ref()
            .map(|value| value.as_bstr()),
        output.set_paste,
        output.set_clipboard,
    );
    CopyCommandAction::Nothing
}
pub(super) fn window_copy_cmd_copy_pipe(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_copy_pipe_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_copy_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
pub(super) fn window_copy_cmd_pipe_no_clear(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    let output = command_state.expanded_output(context, true);
    let _ = CopyCtx::new(context).copy_pipe_bytes(
        output.session,
        output
            .command
            .as_ref()
            .map(|value| value.as_bstr()),
    );
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_pipe(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_pipe_and_cancel(
    context: &mut ModeCtx<'_>,
    command_state: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_cmd_pipe_no_clear(context, command_state);
    window_copy_clear_selection_ctx(context);
    CopyCommandAction::Cancel
}
impl CopyModeState {
    pub(super) fn selection_bytes(&self, grid: &Grid, keys: i32) -> Option<Vec<u8>> {
        if self
            .screen
            .sel
            .is_none()
            && self
                .selection()
                .mode()
                .line
                == CopyLineSelection::None
        {
            return self
                .search_match_at_cursor(grid)
                .map(Vec::from);
        }
        let (start_x, start_y, mut end_x, end_y) = if (
            self.selection()
                .end()
                .y,
            self.selection()
                .end()
                .x,
        ) < (
            self.selection()
                .start()
                .y,
            self.selection()
                .start()
                .x,
        ) {
            (
                self.selection()
                    .end()
                    .x,
                self.selection()
                    .end()
                    .y,
                self.selection()
                    .start()
                    .x,
                self.selection()
                    .start()
                    .y,
            )
        } else {
            (
                self.selection()
                    .start()
                    .x,
                self.selection()
                    .start()
                    .y,
                self.selection()
                    .end()
                    .x,
                self.selection()
                    .end()
                    .y,
            )
        };
        let last_line_length = grid.line_length(end_y);
        end_x = end_x.min(last_line_length);
        let (first_start, other_start, last_end, other_end) = if self
            .selection()
            .mode()
            .rectangle
        {
            let fixed_x = if self
                .selection()
                .mode()
                .dragging
                == CopyCursorDrag::EndSelection
            {
                self.selection()
                    .start()
                    .x
            } else {
                self.selection()
                    .end()
                    .x
            };
            if fixed_x
                < self
                    .position()
                    .x
            {
                let end = if keys == MODEKEY_EMACS {
                    self.position()
                        .x
                } else {
                    self.position()
                        .x
                        + 1
                };
                (fixed_x, fixed_x, end, end)
            } else {
                (
                    self.position()
                        .x,
                    self.position()
                        .x,
                    fixed_x + 1,
                    fixed_x + 1,
                )
            }
        } else {
            let end = if keys == MODEKEY_EMACS { end_x } else { end_x + 1 };
            (
                start_x,
                0,
                end,
                self.screen
                    .grid()
                    .width,
            )
        };
        // Reserve the selected cells and line separators; multibyte cells may grow this estimate.
        let columns = if start_y == end_y {
            last_end.saturating_sub(first_start)
        } else {
            other_end - other_start
        };
        let rows = (end_y - start_y + 1) as usize;
        let mut bytes = Vec::with_capacity(rows * (columns as usize + 1));
        for row in start_y..=end_y {
            append_copy_line(
                grid,
                &mut bytes,
                row,
                if row == start_y { first_start } else { other_start },
                if row == end_y { last_end } else { other_end },
            );
        }
        if bytes.is_empty() {
            return None;
        }
        if (keys == MODEKEY_EMACS || last_end <= last_line_length)
            && (!grid
                .line(end_y)
                .flags
                .contains(LineFlags::WRAPPED)
                || last_end != last_line_length)
        {
            bytes.pop();
        }
        // A selection consisting only of the stripped newline is still a present, empty buffer.
        Some(bytes)
    }
}

fn append_copy_line(grid: &Grid, bytes: &mut Vec<u8>, row: u32, start: u32, end: u32) {
    if start > end {
        return;
    }
    let line = grid.line(row);
    let wrapped = line
        .flags
        .contains(LineFlags::WRAPPED)
        && line.stored_cell_count() <= grid.width;
    let length = if wrapped {
        line.stored_cell_count()
    } else {
        grid.line_length(row)
    };
    let end = end.min(length);
    for column in start.min(length)..end {
        let cell = grid.cell(column, row);
        if cell
            .flags
            .contains(CellFlags::PADDING)
        {
            continue;
        }
        let mut character = if cell
            .flags
            .contains(CellFlags::TAB)
        {
            Utf8Char::from_byte(b'\t')
        } else {
            cell.character
        };
        if character.len() == 1
            && cell
                .attributes
                .contains(CellAttributes::CHARSET)
            && let Some(drawn) = tty_acs_get(character.first_byte())
            && drawn
                .as_ref()
                .len()
                <= Utf8Char::CAPACITY
        {
            character.set_bytes(drawn.as_ref());
        }
        bytes.extend_from_slice(character.as_bytes());
    }
    if !wrapped || end != length {
        bytes.push(b'\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversed_selection_keeps_spaces_on_wrapped_rows() {
        let (_core, mut state) = state::test_support::copy_state(4, 2);
        let mut grid = Grid::standalone(4, 2, 0);
        for (column, byte) in b"ab  "
            .iter()
            .copied()
            .enumerate()
        {
            grid.set_cell(
                column as u32,
                0,
                &Cell {
                    character: Utf8Char::from_byte(byte),
                    ..Cell::default()
                },
            );
        }
        grid.set_cell(
            0,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'c'),
                ..Cell::default()
            },
        );
        grid.line_mut(0)
            .flags
            .insert(LineFlags::WRAPPED);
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
        assert_eq!(state.selection_bytes(&grid, MODEKEY_EMACS), Some(b"b  ".to_vec()));
        assert_eq!(state.selection_bytes(&grid, MODEKEY_VI), Some(b"b  c".to_vec()));
    }

    #[test]
    fn empty_selection_remains_present_after_emacs_strips_the_newline() {
        let (_core, mut state) = state::test_support::copy_state(4, 1);
        let grid = Grid::standalone(4, 1, 0);
        assert_eq!(state.selection_bytes(&grid, MODEKEY_EMACS), None);
        state
            .selection_mut()
            .mode_mut()
            .line = CopyLineSelection::LeftRight;
        assert_eq!(state.selection_bytes(&grid, MODEKEY_EMACS), Some(Vec::new()));
        assert_eq!(state.selection_bytes(&grid, MODEKEY_VI), Some(b"\n".to_vec()));
    }

    #[test]
    fn owned_selection_handoff_preserves_bytes_and_c_prefix_truncation() {
        let (core, mut state) = state::test_support::copy_state(4, 1);
        {
            // The test root starts without the schema defaults; create the entry before assigning it.
            let mut global_options = core
                .global_options()
                .borrow_mut();
            let definition =
                crate::config::options::OptionDef::find(b"buffer-limit").expect("buffer-limit is in the schema");
            global_options.set_default(&core, definition);
            global_options.set_number(b"buffer-limit", 10);
        }
        let mut grid = Grid::standalone(4, 1, 0);
        for (column, byte) in [b'a', 0xff, b'b']
            .into_iter()
            .enumerate()
        {
            grid.set_cell(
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
            .selection_bytes(&grid, MODEKEY_VI)
            .unwrap();
        crate::app::paste::paste_add_bytes(&core, Some(b"copy\0ignored"), bytes);
        let top = paste_get_top(&core).unwrap();
        assert_eq!(top.name(), b"copy0".as_bstr());
        assert_eq!(top.data(), b"a\xffb");
        crate::app::paste::paste_add_bytes(&core, None, Vec::new());
        assert_eq!(
            paste_get_top(&core)
                .unwrap()
                .name(),
            top.name()
        );
    }

    #[test]
    fn selection_text_preserves_wrapping_and_inclusive_vi_endpoint() {
        let (_core, mut state) = state::test_support::copy_state(4, 2);
        let mut grid = Grid::standalone(4, 2, 0);
        for (row, text) in [(0, b"abcd"), (1, b"efgh")] {
            for (column, &byte) in text
                .iter()
                .enumerate()
            {
                grid.set_cell(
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
        assert_eq!(state.selection_bytes(&grid, MODEKEY_EMACS), Some(b"bcd\nef".to_vec()));
        assert_eq!(state.selection_bytes(&grid, MODEKEY_VI), Some(b"bcd\nefg".to_vec()));
        grid.line_mut(0)
            .flags
            .insert(LineFlags::WRAPPED);
        assert_eq!(state.selection_bytes(&grid, MODEKEY_VI), Some(b"bcdefg".to_vec()));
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
        assert_eq!(state.selection_bytes(&grid, MODEKEY_VI), Some(b"bc\nfg".to_vec()));
    }

    #[test]
    fn copy_line_keeps_tabs_acs_and_raw_character_bytes() {
        let mut grid = Grid::standalone(5, 1, 0);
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
            grid.set_cell(column as u32, 0, cell);
        }
        let mut bytes = Vec::new();
        append_copy_line(&grid, &mut bytes, 0, 0, 4);
        assert_eq!(bytes, b"\t\xe2\x94\x80\xff\n");
    }
}
