use super::*;

fn with_screen<R>(tree: &FormatTree, read: impl FnOnce(&Screen) -> R) -> Option<R> {
    tree.with_pane(|pane| pane.with_screen(read))
}

fn base_mode_flag(tree: &FormatTree, mode: ScreenMode) -> Option<BString> {
    number_value(tree.with_pane(|pane| {
        pane.base()
            .mode()
            .contains(mode)
    })? as u8)
}

pub(super) fn format_cb_pane_private_modes(ft: &mut FormatTree) -> Option<BString> {
    const TABLE: [(ScreenMode, u32); 14] = [
        (ScreenMode::CURSOR_KEYS, 1),
        (ScreenMode::ORIGIN, 6),
        (ScreenMode::WRAP, 7),
        (ScreenMode::CURSOR_BLINKING, 12),
        (ScreenMode::CURSOR, 25),
        (ScreenMode::MOUSE_STANDARD, 1000),
        (ScreenMode::MOUSE_BUTTON, 1002),
        (ScreenMode::MOUSE_ALL, 1003),
        (ScreenMode::FOCUS_EVENTS, 1004),
        (ScreenMode::MOUSE_UTF8, 1005),
        (ScreenMode::MOUSE_SGR, 1006),
        (ScreenMode::BRACKET_PASTE, 2004),
        (ScreenMode::SYNC, 2026),
        (ScreenMode::THEME_UPDATES, 2031),
    ];
    let mode = ft.with_pane(|pane| {
        pane.base()
            .mode()
    })?;

    let mut enabled = Vec::new();
    for (private_mode, number) in TABLE {
        if !mode.contains(private_mode) {
            continue;
        }
        // Blinking is only reported once the pane has actually been told which
        // way round it is; C skipped it otherwise.
        if private_mode == ScreenMode::CURSOR_BLINKING && !mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
            continue;
        }
        if !enabled.is_empty() {
            enabled.push(b',');
        }
        append_decimal(&mut enabled, number);
    }
    // No mode set is still a value: C returned the empty string, not NULL.
    Some(literal_value(&enabled))
}
pub(super) fn format_cb_pane_key_mode(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| match screen.mode() & ScreenMode::EXTENDED_KEY_MODES {
        ScreenMode::EXTENDED_KEYS => Some(literal_value(b"Ext 1")),
        ScreenMode::EXTENDED_KEYS_2 => Some(literal_value(b"Ext 2")),
        _ => Some(literal_value(b"VT10x")),
    })?
}

pub(super) fn format_cb_pane_path(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let path = pane
            .base()
            .path()
            .map_or(b"".as_slice(), |path| path.as_bytes());
        Some(literal_value(path))
    })?
}

pub(super) fn format_cb_history_bytes(ft: &mut FormatTree) -> Option<BString> {
    let bytes = ft.with_pane(|pane| {
        let grid = pane
            .base()
            .grid();
        let lines = grid.history_size() + grid.height();
        let mut bytes = lines as usize * HISTORY_LINE_BYTES;
        for row in 0..lines {
            let line = grid.line(row);
            bytes += line.stored_cell_count() as usize * HISTORY_CELL_BYTES;
            bytes += line.extended_cell_count() as usize * HISTORY_EXTENDED_CELL_BYTES;
        }
        bytes
    })?;
    number_value(bytes)
}
pub(super) fn format_cb_history_all_bytes(ft: &mut FormatTree) -> Option<BString> {
    let (lines, cells, extended_cells) = history_counts(ft)?;
    Some(composed_value(|value| {
        write!(
            value,
            "{},{},{},{},{},{}",
            lines,
            (lines as usize) * HISTORY_LINE_BYTES,
            cells,
            (cells as usize) * HISTORY_CELL_BYTES,
            extended_cells,
            (extended_cells as usize) * HISTORY_EXTENDED_CELL_BYTES,
        )
    }))
}
fn history_counts(tree: &FormatTree) -> Option<(u32, u32, u32)> {
    tree.with_pane(|pane| {
        let grid = pane
            .base()
            .grid();
        let lines = grid.history_size() + grid.height();
        let mut cells = 0;
        let mut extended = 0;
        for row in 0..lines {
            let line = grid.line(row);
            cells += line.stored_cell_count();
            extended += line.extended_cell_count();
        }
        (lines, cells, extended)
    })
}

pub(super) fn format_cb_pane_tabs(ft: &mut FormatTree) -> Option<BString> {
    let mut buffer = Vec::new();
    ft.with_pane(|pane| {
        let screen = pane.base();
        for column in 0..screen
            .grid()
            .width()
        {
            if screen
                .tab_stops()
                .contains(column)
            {
                if !buffer.is_empty() {
                    buffer.push(b',');
                }
                append_decimal(&mut buffer, column);
            }
        }
    })?;
    nonempty_value(&buffer)
}
pub(super) fn format_cb_cursor_character(ft: &mut FormatTree) -> Option<BString> {
    let gc = ft.with_pane(|pane| {
        let screen = pane.base();
        let cursor = screen.cursor();
        screen
            .grid()
            .view_cell(cursor.x, cursor.y)
    })?;
    if gc
        .flags
        .contains(CellFlags::PADDING)
    {
        return None;
    }
    Some(bounded_value(
        gc.character
            .as_bytes(),
        gc.character
            .len(),
    ))
}
pub(super) fn format_cb_cursor_colour(ft: &mut FormatTree) -> Option<BString> {
    let colour = with_screen(ft, |screen| {
        if screen.cursor_colour() != Colour::Unset {
            screen.cursor_colour()
        } else {
            screen.default_cursor_colour()
        }
    })?;
    Some(BString::from(colour.to_string()))
}
pub(super) fn format_cb_alternate_on(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        if pane
            .base()
            .saved_grid()
            .is_some()
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

pub(super) fn format_cb_alternate_saved_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let screen = pane.base();
        number_value(
            screen
                .saved_cursor()
                .x,
        )
    })?
}

pub(super) fn format_cb_alternate_saved_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let screen = pane.base();
        number_value(
            screen
                .saved_cursor()
                .y,
        )
    })?
}

pub(super) fn format_cb_bracket_paste_flag(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| {
        if screen
            .mode()
            .contains(ScreenMode::BRACKET_PASTE)
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

pub(super) fn format_cb_cursor_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::CURSOR)
}

pub(super) fn format_cb_cursor_shape(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| match screen.cursor_style() {
        CursorStyle::Block => Some(literal_value(b"block")),
        CursorStyle::Underline => Some(literal_value(b"underline")),
        CursorStyle::Bar => Some(literal_value(b"bar")),
        CursorStyle::Default => Some(literal_value(b"default")),
    })?
}

pub(super) fn format_cb_cursor_very_visible(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| {
        if screen
            .mode()
            .contains(ScreenMode::CURSOR_VERY_VISIBLE)
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

pub(super) fn format_cb_cursor_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let screen = pane.base();
        number_value(screen.cursor_x())
    })?
}

pub(super) fn format_cb_cursor_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let screen = pane.base();
        number_value(screen.cursor_y())
    })?
}

pub(super) fn format_cb_cursor_blinking(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| {
        if screen
            .mode()
            .contains(ScreenMode::CURSOR_BLINKING)
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

pub(super) fn format_cb_history_added(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let grid = pane
            .base()
            .grid();
        number_value(grid.scroll_added())
    })?
}

pub(super) fn format_cb_history_collected(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| {
        pane.base()
            .grid()
            .scroll_collected()
    })?)
}
pub(super) fn format_cb_history_generation(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_pane(|pane| {
        pane.base()
            .grid()
            .scroll_generation()
    })?)
}
pub(super) fn format_cb_history_limit(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let grid = pane
            .base()
            .grid();
        number_value(grid.history_limit())
    })?
}

pub(super) fn format_cb_history_size(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        let grid = pane
            .base()
            .grid();
        number_value(grid.history_size())
    })?
}

pub(super) fn format_cb_insert_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::INSERT)
}

pub(super) fn format_cb_keypad_cursor_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::CURSOR_KEYS)
}

pub(super) fn format_cb_keypad_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::KEYPAD)
}

pub(super) fn format_cb_mouse_all_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_ALL)
}

pub(super) fn format_cb_mouse_any_flag(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        if pane
            .base()
            .mode()
            .intersects(ScreenMode::ALL_MOUSE_MODES)
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

pub(super) fn format_cb_mouse_button_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_BUTTON)
}

pub(super) fn format_cb_mouse_sgr_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_SGR)
}

pub(super) fn format_cb_mouse_standard_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_STANDARD)
}

pub(super) fn format_cb_mouse_utf8_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_UTF8)
}

pub(super) fn format_cb_origin_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::ORIGIN)
}

pub(super) fn format_cb_synchronized_output_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::SYNC)
}

pub(super) fn format_cb_pane_pb_progress(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.base()
                .progress_bar()
                .progress,
        )
    })?
}

pub(super) fn format_cb_pane_pb_state(tree: &mut FormatTree) -> Option<BString> {
    match tree.with_pane(|pane| {
        pane.base()
            .progress_bar()
            .state
    })? {
        ProgressBarState::PROGRESS_BAR_HIDDEN => {
            return Some(literal_value(b"hidden"));
        }
        ProgressBarState::PROGRESS_BAR_NORMAL => {
            return Some(literal_value(b"normal"));
        }
        ProgressBarState::PROGRESS_BAR_ERROR => {
            return Some(literal_value(b"error"));
        }
        ProgressBarState::PROGRESS_BAR_INDETERMINATE => {
            return Some(literal_value(b"indeterminate"));
        }
        ProgressBarState::PROGRESS_BAR_PAUSED => {
            return Some(literal_value(b"paused"));
        }
        _ => {}
    }
    None
}
pub(super) fn format_cb_pane_title(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        Some(literal_value(
            pane.base()
                .title(),
        ))
    })?
}

pub(super) fn format_cb_scroll_region_lower(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.base()
                .scroll_region()
                .1,
        )
    })?
}

pub(super) fn format_cb_scroll_region_upper(tree: &mut FormatTree) -> Option<BString> {
    tree.with_pane(|pane| {
        number_value(
            pane.base()
                .scroll_region()
                .0,
        )
    })?
}

pub(super) fn format_cb_wrap_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::WRAP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::test_support::tree;
    use crate::terminal::input::test_support::PaneFixture;

    mod terminal_state {
        use super::*;

        /// Given terminal sequences, when screen callbacks expand, then their byte values reflect the live screen.
        #[test]
        fn callbacks_read_cursor_modes_metadata_and_scroll_region() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b]0;format-title\x07\x1b]7;file:///format-path\x07\x1b]9;4;2;42\x07");
            fixture.parse(b"\x1b]12;#123456\x07\x1b[6 q\x1b[2;4r\x1b[?2004h\x1b[?1006h\x1b[3;5HQ\x1b[D");
            let core = fixture.core();
            let mut tree = tree(core);
            core.with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));
            let cases: [(BuiltinStringCallback, &[u8]); 13] = [
                (format_cb_cursor_x, b"4"),
                (format_cb_cursor_y, b"2"),
                (format_cb_cursor_character, b"Q"),
                (format_cb_cursor_shape, b"bar"),
                (format_cb_cursor_colour, b"#123456"),
                (format_cb_bracket_paste_flag, b"1"),
                (format_cb_mouse_sgr_flag, b"1"),
                (format_cb_pane_title, b"format-title"),
                (format_cb_pane_path, b"file:///format-path"),
                (format_cb_pane_pb_state, b"error"),
                (format_cb_pane_pb_progress, b"42"),
                (format_cb_scroll_region_upper, b"1"),
                (format_cb_scroll_region_lower, b"3"),
            ];

            // When / Then
            for (index, (callback, expected)) in cases
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    callback(&mut tree)
                        .unwrap()
                        .as_slice(),
                    expected,
                    "callback {index}"
                );
            }
            assert_eq!(
                format_cb_pane_tabs(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"8,16"
            );
            assert_eq!(history_counts(&tree), Some((5, 10, 0)));
        }

        /// Given a saved main-screen cursor, when the alternate screen is entered, then saved and live positions differ.
        #[test]
        fn alternate_callbacks_keep_the_saved_main_cursor() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b[3;5H\x1b[?1049h\x1b[2;3H");
            let core = fixture.core();
            let mut tree = tree(core);
            core.with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));

            // When / Then
            assert_eq!(
                format_cb_alternate_on(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"1"
            );
            assert_eq!(
                format_cb_alternate_saved_x(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"4"
            );
            assert_eq!(
                format_cb_alternate_saved_y(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"2"
            );
            assert_eq!(
                format_cb_cursor_x(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"2"
            );
            assert_eq!(
                format_cb_cursor_y(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"1"
            );
            fixture.parse(b"\x1b[?1049l");
            assert_eq!(
                format_cb_alternate_on(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"0"
            );
            assert_eq!(
                format_cb_cursor_x(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"4"
            );
            assert_eq!(
                format_cb_cursor_y(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"2"
            );
        }
    }
}
