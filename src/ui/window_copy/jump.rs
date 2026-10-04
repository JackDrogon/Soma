use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyJump {
    Forward,
    Backward,
    ToForward,
    ToBackward,
}

impl CopyJump {
    fn reversed(self) -> Self {
        match self {
            Self::Forward => Self::Backward,
            Self::Backward => Self::Forward,
            Self::ToForward => Self::ToBackward,
            Self::ToBackward => Self::ToForward,
        }
    }

    pub(super) fn character(utf8: &crate::terminal::utf8::Utf8State, text: &BStr) -> Option<Utf8Char> {
        use crate::terminal::utf8::Utf8DecodeStatus;

        let text = text
            .split(|&byte| byte == 0)
            .next()
            .expect("a byte slice has a first segment");
        let (&first, remaining) = text.split_first()?;
        let mut character = Utf8Char::EMPTY;
        if character.open(first) == Utf8DecodeStatus::UTF8_MORE {
            for &byte in remaining {
                let status = character.append(utf8, byte);
                if status == Utf8DecodeStatus::UTF8_DONE {
                    return Some(character);
                }
                if status != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
            }
        }
        Some(Utf8Char::from_byte(first))
    }
}

impl From<CopyJump> for CopySearchOrJump {
    fn from(jump: CopyJump) -> Self {
        match jump {
            CopyJump::Forward => Self::JumpForward,
            CopyJump::Backward => Self::JumpBackward,
            CopyJump::ToForward => Self::JumpToForward,
            CopyJump::ToBackward => Self::JumpToBackward,
        }
    }
}

/// The saved character jump and the exchangeable absolute mark.
#[derive(Default)]
pub(super) struct CopyJumpState {
    kind: CopySearchOrJump,
    target: Option<Box<Utf8Char>>,
    mark: Point,
    show_mark: bool,
}

impl CopyJumpState {
    pub(super) fn set_target(&mut self, character: Utf8Char) {
        // Repeated jumps overwrite the same owned slot.
        match &mut self.target {
            Some(target) => **target = character,
            None => self.target = Some(Box::new(character)),
        }
    }

    pub(super) fn start(&mut self, jump: CopyJump, character: Utf8Char) {
        self.kind = jump.into();
        self.set_target(character);
    }

    pub(super) fn target(&self) -> &Utf8Char {
        self.target
            .as_deref()
            .expect("saved jump has a target")
    }

    pub(super) fn clear_target(&mut self) {
        self.target = None;
    }

    pub(super) fn initialize_mark(&mut self, position: Point) {
        self.mark = position;
        self.show_mark = false;
    }

    pub(super) fn set_mark(&mut self, position: Point) {
        self.mark = position;
        self.show_mark = true;
    }

    pub(super) fn exchange_mark(&mut self, position: Point) -> Point {
        self.show_mark = true;
        std::mem::replace(&mut self.mark, position)
    }

    pub(super) fn mark(&self) -> Point {
        self.mark
    }

    pub(super) fn mark_visible(&self) -> bool {
        self.show_mark
    }

    pub(super) fn repeat(&self, reverse: bool) -> Option<CopyJump> {
        let jump = match self.kind {
            CopySearchOrJump::JumpForward => CopyJump::Forward,
            CopySearchOrJump::JumpBackward => CopyJump::Backward,
            CopySearchOrJump::JumpToForward => CopyJump::ToForward,
            CopySearchOrJump::JumpToBackward => CopyJump::ToBackward,
            CopySearchOrJump::Off | CopySearchOrJump::SearchUp | CopySearchOrJump::SearchDown => return None,
        };
        Some(if reverse { jump.reversed() } else { jump })
    }

    pub(super) fn position(
        &self,
        grid: &Grid,
        cursor: Point,
        target: &Utf8Char,
        jump: CopyJump,
        one_more: bool,
    ) -> Option<(u32, u32)> {
        let row = cursor.y;
        let mut reader = GridReader::new(grid, cursor.x, row);
        let found = match jump {
            CopyJump::Forward | CopyJump::ToForward => {
                let offset = if jump == CopyJump::ToForward { 2 } else { 1 };
                reader = GridReader::new(grid, cursor.x + offset, row);
                reader.cursor_jump(target)
            }
            CopyJump::Backward | CopyJump::ToBackward => {
                reader.cursor_left(false);
                if jump == CopyJump::ToBackward {
                    reader.cursor_left(false);
                }
                reader.cursor_jump_back(target)
            }
        };
        if !found {
            return None;
        }
        match jump {
            CopyJump::ToForward => reader.cursor_left(true),
            CopyJump::ToBackward => reader.cursor_right(true, false, one_more),
            CopyJump::Forward | CopyJump::Backward => {}
        }
        Some(reader.cursor())
    }
}

pub(super) fn window_copy_cmd_jump_again(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_repeat_jump(command, false);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_jump_reverse(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_repeat_jump(command, true);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_set_mark(
    _context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = command
        .state
        .borrow_mut();
    state.set_mark();
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_jump_backward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_start_jump(command, CopyJump::Backward);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_jump_forward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_start_jump(command, CopyJump::Forward);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_jump_to_backward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_start_jump(command, CopyJump::ToBackward);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_jump_to_forward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_start_jump(command, CopyJump::ToForward);
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_jump_to_mark(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    CopyCtx::new(context).copy_jump_to_mark();
    CopyCommandAction::Move
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    mod saved_target {
        use super::*;

        /// Given a saved target, when a jump is repeated in reverse, then neither target nor direction changes.
        #[test]
        fn reverse_repeat_preserves_the_target() {
            // Given
            let mut state = CopyModeState::default();
            state
                .jump_mut()
                .start(CopyJump::Forward, Utf8Char::from_byte(0xff));

            // When
            let repeated = state
                .jump()
                .repeat(true);

            // Then
            assert_eq!(repeated, Some(CopyJump::Backward), "{repeated:?}");
            assert_eq!(
                state
                    .jump()
                    .kind,
                CopySearchOrJump::JumpForward
            );
            assert_eq!(
                state
                    .jump()
                    .target()
                    .as_bytes(),
                &[0xff]
            );
        }

        /// Given a mark in history, when exchanged twice, then the absolute cursor is restored in the live view.
        #[test]
        fn exchanging_a_mark_twice_canonicalizes_the_view() {
            // Given
            let mut grid = standalone_grid(8, 7, 0);
            grid.set_history_size(4);
            grid.set_height(3);
            let (_core, mut state) = state::test_support::backed_state(&grid);
            state
                .cursor_mut()
                .restore_view(
                    Point {
                        x: 3,
                        y: 2,
                    },
                    1,
                );
            state
                .jump_mut()
                .initialize_mark(Point {
                    x: 6,
                    y: 1,
                });

            // When
            state.jump_to_mark();
            state.jump_to_mark();

            // Then
            assert_eq!(
                (
                    state
                        .cursor()
                        .position()
                        .x,
                    state
                        .cursor()
                        .position()
                        .y,
                    state
                        .cursor()
                        .history_offset()
                ),
                (3, 1, 0)
            );
            assert_eq!(
                state
                    .jump()
                    .mark(),
                Point {
                    x: 6,
                    y: 1
                }
            );
            assert!(
                state
                    .jump()
                    .mark_visible()
            );
        }
    }

    #[test]
    fn repeated_and_reverse_jumps_leave_the_saved_direction_unchanged() {
        let mut state = CopyModeState::default();
        assert_eq!(
            state
                .jump()
                .repeat(false),
            None
        );
        for jump in [CopyJump::Forward, CopyJump::Backward, CopyJump::ToForward, CopyJump::ToBackward] {
            state
                .jump_mut()
                .start(jump, Utf8Char::from_byte(b'x'));
            assert_eq!(
                state
                    .jump()
                    .repeat(false),
                Some(jump)
            );
            assert_eq!(
                state
                    .jump()
                    .repeat(true),
                Some(jump.reversed())
            );
            assert_eq!(
                state
                    .jump()
                    .kind,
                CopySearchOrJump::from(jump)
            );
        }
        state
            .jump_mut()
            .kind = CopySearchOrJump::SearchUp;
        assert_eq!(
            state
                .jump()
                .repeat(true),
            None
        );
    }

    #[test]
    fn jump_target_keeps_a_four_byte_character() {
        let _ctype = crate::terminal::utf8::tests::utf8_fixture();
        let character = CopyJump::character(
            _ctype.utf8(),
            "😀x"
                .as_bytes()
                .as_bstr(),
        )
        .expect("nonempty jump target");
        assert_eq!(character.as_bytes(), "😀".as_bytes());
        assert_eq!(character.width(), 2);
    }

    #[test]
    fn jump_target_decodes_only_the_first_c_string_character() {
        let ctype = crate::terminal::utf8::tests::utf8_fixture();
        for text in [
            b"xyz".as_slice(),
            "éx".as_bytes(),
            "世x".as_bytes(),
            b"\xc2",
            b"\xe4A",
            b"\xffx",
            b"x\0y",
            b"\xe4\0\xb8\xad",
        ] {
            let expected = ctype
                .utf8()
                .characters(text)[0];
            let actual = CopyJump::character(ctype.utf8(), text.as_bstr()).expect("nonempty jump target");
            assert_eq!(actual.as_bytes(), expected.as_bytes());
            assert_eq!(actual.width(), expected.width());
            assert_eq!(actual.decoded_len(), expected.decoded_len());
        }
        assert!(CopyJump::character(ctype.utf8(), b"".as_bstr()).is_none());
        assert!(CopyJump::character(ctype.utf8(), b"\0x".as_bstr()).is_none());
    }

    #[test]
    fn changing_jump_target_reuses_the_mode_allocation() {
        let mut state = CopyModeState::default();
        state
            .jump_mut()
            .set_target(Utf8Char::from_byte(b'x'));
        let allocation = ptr::from_ref(
            state
                .jump()
                .target(),
        );
        let replacement = Utf8Char::from_parts("世".as_bytes(), 2);
        state
            .jump_mut()
            .set_target(replacement);
        assert_eq!(
            ptr::from_ref(
                state
                    .jump()
                    .target()
            ),
            allocation
        );
        let target = state
            .jump()
            .target();
        assert_eq!(target.as_bytes(), replacement.as_bytes());
        assert_eq!(target.width(), replacement.width());
    }

    #[test]
    fn marks_exchange_history_and_visible_positions() {
        let mut grid = standalone_grid(8, 7, 0);
        grid.set_history_size(4);
        grid.set_height(3);
        let (_core, mut state) = state::test_support::backed_state(&grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 2,
                    y: 1,
                },
                3,
            );
        state.set_mark();
        assert_eq!(
            state
                .jump()
                .mark(),
            Point {
                x: 2,
                y: 2
            }
        );
        assert!(
            state
                .jump()
                .mark_visible()
        );
        state
            .cursor_mut()
            .position_mut()
            .x = 6;
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        state.scroll_to_offset(0);
        state.jump_to_mark();
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset(),
                state
                    .jump()
                    .mark()
            ),
            (
                2,
                0,
                2,
                Point {
                    x: 6,
                    y: 6
                }
            )
        );
        state.jump_to_mark();
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset(),
                state
                    .jump()
                    .mark()
            ),
            (
                6,
                2,
                0,
                Point {
                    x: 2,
                    y: 2
                }
            )
        );
    }

    #[test]
    fn jump_movement_crosses_a_wrapped_history_boundary_without_moving_on_failure() {
        let mut grid = standalone_grid(4, 3, 0);
        grid.set_history_size(1);
        grid.set_height(2);
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        grid.set_cell(
            1,
            0,
            &Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            },
        );
        let state = CopyModeState::default();
        let movement = state
            .jump_movement(&grid, &Utf8Char::from_byte(b'x'), CopyJump::Backward, false)
            .unwrap();
        assert_eq!(movement, state.acquire_cursor(&grid, 1, 0, true));
        assert_eq!(state.jump_movement(&grid, &Utf8Char::from_byte(b'z'), CopyJump::Backward, false), None);
        assert_eq!(
            (
                state
                    .cursor()
                    .position()
                    .x,
                state
                    .cursor()
                    .position()
                    .y,
                state
                    .cursor()
                    .history_offset()
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn jump_and_jump_to_preserve_wrapped_line_offsets() {
        let mut grid = standalone_grid(4, 2, 0);
        for (row, bytes) in [(0, b"abxa"), (1, b"bcxd")] {
            for (column, &byte) in bytes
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
        grid.line_mut(0)
            .insert_flags(LineFlags::WRAPPED);
        let target = Utf8Char::from_byte(b'x');
        let mut state = CopyModeState::default();
        assert_eq!(state.jump_position(&grid, &target, CopyJump::Forward, false), Some((2, 0)));
        assert_eq!(state.jump_position(&grid, &target, CopyJump::ToForward, false), Some((1, 0)));
        state
            .cursor_mut()
            .position_mut()
            .x = 2;
        assert_eq!(state.jump_position(&grid, &target, CopyJump::Forward, false), Some((2, 1)));
        state
            .cursor_mut()
            .position_mut()
            .y = 1;
        state
            .cursor_mut()
            .position_mut()
            .x = 0;
        assert_eq!(state.jump_position(&grid, &target, CopyJump::Backward, false), Some((2, 0)));
        assert_eq!(state.jump_position(&grid, &target, CopyJump::ToBackward, false), Some((3, 0)));
        grid.line_mut(0)
            .remove_flags(LineFlags::WRAPPED);
        assert_eq!(state.jump_position(&grid, &target, CopyJump::Backward, false), None);
    }
}
