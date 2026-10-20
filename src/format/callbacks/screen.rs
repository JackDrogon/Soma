use crate::emulator::grid::{HISTORY_CELL_BYTES, HISTORY_EXTENDED_CELL_BYTES, HISTORY_LINE_BYTES};
use crate::emulator::screen::{CursorStyle, ProgressBarState, Screen, ScreenMode};
use crate::format::FormatTree;
use crate::format::value::{
    append_decimal, bounded_value, composed_value, literal_value, nonempty_value, number_value,
};
use crate::kernel::cell::CellFlags;
use crate::kernel::colour::Colour;
use bstr::{BString, ByteSlice};

/// Reads the target pane's visible mode/base screen without allowing registry or mode re-entry.
/// Returns `None` without a target pane; the closure must perform no effects while the screen is borrowed.
fn with_screen<R>(tree: &FormatTree, read: impl FnOnce(&Screen) -> R) -> Option<R> {
    let mut read = Some(read);
    let mut result = None;
    let borrow = tree.borrow();
    borrow
        .presentation()
        .visit_visible_pane_screen(
            borrow
                .mux()
                .mux(),
            borrow.pane_screens(),
            tree.pane_key()?,
            &mut |screen| {
                result = Some(read
                    .take()
                    .expect("screen reader runs once")(screen));
            },
        );
    result
}

/// Reads a base-screen mode bit as decimal `0` or `1`; returns `None` without a target pane.
fn base_mode_flag(tree: &FormatTree, mode: ScreenMode) -> Option<BString> {
    number_value(tree.with_base_screen(|screen| {
        screen
            .mode()
            .contains(mode)
    })? as u8)
}

/// Port of `format_cb_pane_private_modes()`; produces `#{pane_private_modes}` as comma-separated DECSET numbers.
/// Reports blinking only when explicitly set by the application; no modes produces an empty value.
/// Returns `None` without a target pane.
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
    let mode = ft.with_base_screen(Screen::mode)?;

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
/// Port of `format_cb_pane_key_mode()`; produces `#{pane_key_mode}` as `Ext 1`, `Ext 2` or `VT10x`.
/// Reads the visible screen's key-reporting mode; returns `None` without a target pane.
pub(super) fn format_cb_pane_key_mode(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| match screen.mode() & ScreenMode::EXTENDED_KEY_MODES {
        ScreenMode::EXTENDED_KEYS => Some(literal_value(b"Ext 1")),
        ScreenMode::EXTENDED_KEYS_2 => Some(literal_value(b"Ext 2")),
        _ => Some(literal_value(b"VT10x")),
    })?
}

/// Port of `format_cb_pane_path()`; produces `#{pane_path}` as the application-supplied base-screen path.
/// Returns `None` without a target pane, or an empty value when no path is set; bytes are not shell-escaped.
pub(super) fn format_cb_pane_path(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        let path = screen
            .path()
            .map_or(b"".as_slice(), |path| path.as_bytes());
        Some(literal_value(path))
    })?
}

/// Port of `format_cb_history_bytes()`; produces `#{history_bytes}` as baseline C grid-storage bytes.
/// Includes history and visible rows, not Rust allocation sizes; returns `None` without a target pane.
pub(super) fn format_cb_history_bytes(ft: &mut FormatTree) -> Option<BString> {
    let bytes = ft.with_base_screen(|screen| {
        let grid = screen.grid();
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
/// Port of `format_cb_history_all_bytes()`; produces `#{history_all_bytes}` as six comma-separated numbers.
/// Pairs counts with baseline C byte sizes for lines, stored cells and extended cells, including visible rows.
/// Returns `None` without a target pane.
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
/// Counts base-grid lines, stored cells and extended cells across history and visible rows.
/// Returns `None` without a target pane; counts allocated cell storage rather than displayed characters.
fn history_counts(tree: &FormatTree) -> Option<(u32, u32, u32)> {
    tree.with_base_screen(|screen| {
        let grid = screen.grid();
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

/// Port of `format_cb_pane_tabs()`; produces `#{pane_tabs}` as ascending, comma-separated tab-stop columns.
/// Returns `None` without a target pane or when its base screen has no tab stops within the grid width.
pub(super) fn format_cb_pane_tabs(ft: &mut FormatTree) -> Option<BString> {
    let mut buffer = Vec::new();
    ft.with_base_screen(|screen| {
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
/// Port of `format_cb_cursor_character()`; produces `#{cursor_character}` as bytes at the base-screen cursor.
/// Stops at the first NUL; returns `None` without a target pane or when the cursor cell is wide-character padding.
pub(super) fn format_cb_cursor_character(ft: &mut FormatTree) -> Option<BString> {
    let gc = ft.with_base_screen(|screen| {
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
/// Port of `format_cb_cursor_colour()`; produces `#{cursor_colour}` from the visible screen's cursor colour.
/// Falls back to its default cursor colour when unset; returns `None` without a target pane.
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
/// Port of `format_cb_alternate_on()`; produces `#{alternate_on}` as `1` when the base screen has a saved grid.
/// Otherwise produces `0`; returns `None` without a target pane.
pub(super) fn format_cb_alternate_on(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        if screen
            .saved_grid()
            .is_some()
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

/// Port of `format_cb_alternate_saved_x()`; produces `#{alternate_saved_x}` as the saved, zero-based cursor column.
/// Reads the base screen even when alternate mode is off; returns `None` without a target pane.
pub(super) fn format_cb_alternate_saved_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        number_value(
            screen
                .saved_cursor()
                .x,
        )
    })?
}

/// Port of `format_cb_alternate_saved_y()`; produces `#{alternate_saved_y}` as the saved, zero-based cursor row.
/// Reads the base screen even when alternate mode is off; returns `None` without a target pane.
pub(super) fn format_cb_alternate_saved_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        number_value(
            screen
                .saved_cursor()
                .y,
        )
    })?
}

/// Port of `format_cb_bracket_paste_flag()`; produces `#{bracket_paste_flag}` as `1` for bracketed paste, else `0`.
/// Reads the visible screen's mode; returns `None` without a target pane.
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

/// Port of `format_cb_cursor_flag()`; produces `#{cursor_flag}` as `1` for a visible base-screen cursor, else `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_cursor_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::CURSOR)
}

/// Port of `format_cb_cursor_shape()`; produces `#{cursor_shape}` as `block`, `underline`, `bar` or `default`.
/// Reads the visible screen's cursor style; returns `None` without a target pane.
pub(super) fn format_cb_cursor_shape(tree: &mut FormatTree) -> Option<BString> {
    with_screen(tree, |screen| match screen.cursor_style() {
        CursorStyle::Block => Some(literal_value(b"block")),
        CursorStyle::Underline => Some(literal_value(b"underline")),
        CursorStyle::Bar => Some(literal_value(b"bar")),
        CursorStyle::Default => Some(literal_value(b"default")),
    })?
}

/// Port of `format_cb_cursor_very_visible()`; produces `#{cursor_very_visible}` as `1` for that mode, else `0`.
/// Reads the visible screen's mode; returns `None` without a target pane.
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

/// Port of `format_cb_cursor_x()`; produces `#{cursor_x}` as the zero-based base-screen cursor column.
/// Returns `None` without a target pane.
pub(super) fn format_cb_cursor_x(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| number_value(screen.cursor_x()))?
}

/// Port of `format_cb_cursor_y()`; produces `#{cursor_y}` as the zero-based base-screen cursor row.
/// Returns `None` without a target pane.
pub(super) fn format_cb_cursor_y(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| number_value(screen.cursor_y()))?
}

/// Port of `format_cb_cursor_blinking()`; produces `#{cursor_blinking}` as `1` for a blinking cursor, else `0`.
/// Reads the visible screen's mode; returns `None` without a target pane.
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

/// Port of `format_cb_history_added()`; produces `#{history_added}` as lines scrolled into base-grid history.
/// Returns `None` without a target pane.
pub(super) fn format_cb_history_added(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        let grid = screen.grid();
        number_value(grid.scroll_added())
    })?
}

/// Port of `format_cb_history_collected()`; produces `#{history_collected}` as oldest lines discarded at the limit.
/// Returns `None` without a target pane.
pub(super) fn format_cb_history_collected(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_base_screen(|screen| {
        screen
            .grid()
            .scroll_collected()
    })?)
}
/// Port of `format_cb_history_generation()`; produces `#{history_generation}` as the clear/reflow generation.
/// Returns `None` without a target pane.
pub(super) fn format_cb_history_generation(ft: &mut FormatTree) -> Option<BString> {
    number_value(ft.with_base_screen(|screen| {
        screen
            .grid()
            .scroll_generation()
    })?)
}
/// Port of `format_cb_history_limit()`; produces `#{history_limit}` as the maximum base-grid history rows.
/// Returns `None` without a target pane.
pub(super) fn format_cb_history_limit(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        let grid = screen.grid();
        number_value(grid.history_limit())
    })?
}

/// Port of `format_cb_history_size()`; produces `#{history_size}` as stored history rows, excluding visible rows.
/// Returns `None` without a target pane.
pub(super) fn format_cb_history_size(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        let grid = screen.grid();
        number_value(grid.history_size())
    })?
}

/// Port of `format_cb_insert_flag()`; produces `#{insert_flag}` as `1` for base-screen insert mode, else `0`.
/// Returns `None` without a target pane.
pub(super) fn format_cb_insert_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::INSERT)
}

/// Port of `format_cb_keypad_cursor_flag()`; produces `#{keypad_cursor_flag}` as the application cursor-key bit.
/// Produces `0` or `1` from the base screen; returns `None` without a target pane.
pub(super) fn format_cb_keypad_cursor_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::CURSOR_KEYS)
}

/// Port of `format_cb_keypad_flag()`; produces `#{keypad_flag}` as the base-screen application keypad bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_keypad_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::KEYPAD)
}

/// Port of `format_cb_mouse_all_flag()`; produces `#{mouse_all_flag}` as the base-screen all-motion tracking bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_mouse_all_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_ALL)
}

/// Port of `format_cb_mouse_any_flag()`; produces `#{mouse_any_flag}` as `1` for any base-screen mouse mode.
/// Otherwise produces `0`; returns `None` without a target pane.
pub(super) fn format_cb_mouse_any_flag(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        if screen
            .mode()
            .intersects(ScreenMode::ALL_MOUSE_MODES)
        {
            return Some(literal_value(b"1"));
        }
        Some(literal_value(b"0"))
    })?
}

/// Port of `format_cb_mouse_button_flag()`; produces `#{mouse_button_flag}` as the base-screen button tracking bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_mouse_button_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_BUTTON)
}

/// Port of `format_cb_mouse_sgr_flag()`; produces `#{mouse_sgr_flag}` as the base-screen SGR mouse encoding bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_mouse_sgr_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_SGR)
}

/// Port of `format_cb_mouse_standard_flag()`; produces `#{mouse_standard_flag}` as the normal mouse tracking bit.
/// Produces `0` or `1` from the base screen; returns `None` without a target pane.
pub(super) fn format_cb_mouse_standard_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_STANDARD)
}

/// Port of `format_cb_mouse_utf8_flag()`; produces `#{mouse_utf8_flag}` as the base-screen UTF-8 mouse encoding bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_mouse_utf8_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::MOUSE_UTF8)
}

/// Port of `format_cb_origin_flag()`; produces `#{origin_flag}` as the base-screen origin-mode bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_origin_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::ORIGIN)
}

/// Port of `format_cb_synchronized_output_flag()`; produces `#{synchronized_output_flag}` as the SYNC mode bit.
/// Produces `0` or `1` from the base screen; returns `None` without a target pane.
pub(super) fn format_cb_synchronized_output_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::SYNC)
}

/// Port of `format_cb_pane_pb_progress()`; produces `#{pane_pb_progress}` as the application's progress percentage.
/// Reads the base screen; returns `None` without a target pane.
pub(super) fn format_cb_pane_pb_progress(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        number_value(
            screen
                .progress_bar()
                .progress,
        )
    })?
}

/// Port of `format_cb_pane_pb_state()`; produces `#{pane_pb_state}` from the application's base-screen progress bar.
/// Values are `hidden`, `normal`, `error`, `indeterminate` or `paused`; returns `None` without a pane or known state.
pub(super) fn format_cb_pane_pb_state(tree: &mut FormatTree) -> Option<BString> {
    match tree.with_base_screen(|screen| {
        screen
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
/// Port of `format_cb_pane_title()`; produces `#{pane_title}` as the application's base-screen title bytes.
/// Returns `None` without a target pane; bytes are not shell-escaped and may be empty.
pub(super) fn format_cb_pane_title(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| Some(literal_value(screen.title())))?
}

/// Port of `format_cb_scroll_region_lower()`; produces `#{scroll_region_lower}` as the inclusive bottom row.
/// Uses zero-based base-screen coordinates; returns `None` without a target pane.
pub(super) fn format_cb_scroll_region_lower(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        number_value(
            screen
                .scroll_region()
                .1,
        )
    })?
}

/// Port of `format_cb_scroll_region_upper()`; produces `#{scroll_region_upper}` as the inclusive top row.
/// Uses zero-based base-screen coordinates; returns `None` without a target pane.
pub(super) fn format_cb_scroll_region_upper(tree: &mut FormatTree) -> Option<BString> {
    tree.with_base_screen(|screen| {
        number_value(
            screen
                .scroll_region()
                .0,
        )
    })?
}

/// Port of `format_cb_wrap_flag()`; produces `#{wrap_flag}` as the base-screen automatic-wrap bit.
/// Produces `0` or `1`; returns `None` without a target pane.
pub(super) fn format_cb_wrap_flag(tree: &mut FormatTree) -> Option<BString> {
    base_mode_flag(tree, ScreenMode::WRAP)
}

#[cfg(test)]
mod tests {

    mod terminal_state {
        use super::super::{
            format_cb_alternate_on, format_cb_alternate_saved_x, format_cb_alternate_saved_y,
            format_cb_bracket_paste_flag, format_cb_cursor_character, format_cb_cursor_colour,
            format_cb_cursor_shape, format_cb_cursor_x, format_cb_cursor_y, format_cb_mouse_sgr_flag,
            format_cb_pane_path, format_cb_pane_pb_progress, format_cb_pane_pb_state, format_cb_pane_tabs,
            format_cb_pane_title, format_cb_scroll_region_lower, format_cb_scroll_region_upper, history_counts,
        };
        use crate::emulator::test_support::input::PaneFixture;
        use crate::format::callbacks::format_table::BuiltinStringCallback;
        use crate::format::test_support::tree;

        /// Builtins read the visible screen at expansion time, not when the tree is assembled.
        #[test]
        fn key_mode_follows_visible_screen_after_tree_creation() {
            use crate::emulator::screen::{Screen, ScreenMode};
            use crate::mux::window::test_support::install_mode_screen;

            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mut tree = tree(core);
            core.mux_borrow()
                .with_registry(|registry| tree.set_pane(registry.pane(pane)));
            assert_eq!(tree.expand(b"#{pane_key_mode}"), b"VT10x");

            let mut screen = Screen::default();
            screen.insert_mode(ScreenMode::EXTENDED_KEYS_2);
            install_mode_screen(core, pane, screen);
            assert_eq!(tree.expand(b"#{pane_key_mode}"), b"Ext 2");

            crate::server::pane_mode::reset_all(core.server_borrow(), pane);
            assert_eq!(tree.expand(b"#{pane_key_mode}"), b"VT10x");
        }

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
            core.mux_borrow()
                .with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));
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
            core.mux_borrow()
                .with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));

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
