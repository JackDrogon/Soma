use super::copy_mode_state::{CopyBacking, CopyModeState};
use super::copy_render_state::{
    window_copy_redraw_lines_ctx, window_copy_redraw_screen_ctx, window_copy_write_mode_line_ctx,
};
use super::copy_search::{window_copy_clear_marks_ctx, window_copy_search_marks_ctx};
use super::copy_selection::window_copy_clear_selection_ctx;
use super::interaction::{CopyLineNumberOverride, CopySearchOrJump, SearchDirection};
use crate::config::cursor_colour::{CURSOR_COLOUR, CURSOR_STYLE, default_cursor_values};
use crate::config::options::OptionOwner;
use crate::emulator::input::{InputOwner, InputParserHandle};
use crate::emulator::screen::{DefaultCursor, Screen};
use crate::emulator::screen_write::ScreenWriter;
use crate::kernel::error::bytes::{ByteWriter, build_bytes};
use crate::kernel::geometry::Point;
use crate::kernel::model_key::PaneKey;
use crate::kernel::option_choices::ModeKeys;
use crate::platform::bytes::c_string_bytes;
use crate::ui::UiBorrow;
use crate::ui::mode::descriptor::ModeInitArgs;
use crate::ui::mode::panes::WindowPanesFlags;
use crate::ui::mode::{ModeCtx, ModeKind, descriptor::WindowModeDescriptor};
use std::cell::RefCell;
use std::ffi::CStr;
use std::rc::Rc;

/// Copy-mode presentation metadata; its typed kind distinguishes it from command-output view mode.
pub static WINDOW_COPY_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Copy, c"copy-mode", WindowPanesFlags::empty());
/// Command-output view metadata; backing and parser ownership remain in the installed state.
pub static WINDOW_VIEW_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::View, c"view-mode", WindowPanesFlags::empty());

/// Installs the shared copy/view presentation before either initializer prepares its backing.
pub fn window_copy_common_init(context: &ModeCtx<'_>, viewmode: bool) -> Rc<RefCell<CopyModeState>> {
    // Step 1: allocate independent timers and read the destination's remembered search.
    let ui = context.ui();
    let mux = ui.mux();
    let deadlines = mux.deadlines();
    let drag_deadline_order = deadlines.new_deadline_order();
    let refresh_deadline_order = deadlines.new_deadline_order();
    let (width, height) = mux
        .screens()
        .with_pane(context.pane_key(), |pane| {
            let grid = pane
                .base()
                .grid();
            (grid.width(), grid.height())
        })
        .expect("copy pane screens are registered");
    let (searchtype, searchregex, searchstr) = ui
        .with_pane_ui(context.pane_key(), |ui| {
            let (text, regex) = ui.search();
            match text {
                Some(search) => (CopySearchOrJump::SearchUp, regex, Some(search.to_owned())),
                None => (CopySearchOrJump::Off, false, None),
            }
        })
        .unwrap_or((CopySearchOrJump::Off, false, None));
    // Step 2: initialize presentation resources and cursor defaults before publishing state.
    let mut screen = Screen::default();
    screen.init(ui.screen_resources(), width, height, 0);
    let options = ui
        .formats()
        .options(OptionOwner::GlobalWindow);
    let colour = options.string(CURSOR_COLOUR);
    let (colour, style) = default_cursor_values(&colour, options.number(CURSOR_STYLE));
    screen.apply_default_cursor(DefaultCursor::new(colour, style));
    let modekeys = ModeKeys::from(
        ui.formats()
            .options(context.window_owner())
            .number(b"mode-keys"),
    );
    let mut state =
        CopyModeState::new(screen, modekeys, [drag_deadline_order, refresh_deadline_order], viewmode);
    if let Some(search) = searchstr {
        state
            .search_mut()
            .remember_search(search, searchtype, SearchDirection::Backward, searchregex);
    }
    context.install_state(state, true)
}

/// Installs an empty view backing and its paneless parser before initializing the hidden mark.
pub fn window_copy_view_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
    // Step 1: read destination dimensions before shared initialization.
    let ui = context.ui();
    let mux = ui.mux();
    let (width, height) = mux
        .screens()
        .with_pane(context.pane_key(), |pane| {
            let grid = pane
                .base()
                .grid();
            (grid.width(), grid.height())
        })
        .expect("view pane screens are registered");
    let state = window_copy_common_init(context, true);
    let mut backing = CopyBacking::default();
    backing.init(ui.screen_resources(), width, height, u32::MAX);
    let history_size = backing
        .grid()
        .history_size();
    let parser = ui.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
    // Step 2: retain parser ownership in the UI state for explicit VIEW teardown.
    let mut data = state.borrow_mut();
    data.set_line_numbers(CopyLineNumberOverride::Off);
    data.replace_backing(backing);
    data.install_input_parser(parser);
    let position = data.position();
    let mark = Point {
        x: position.x,
        y: history_size + position.y - data.history_offset(),
    };
    data.jump_mut()
        .initialize_mark(mark);
    true
}

/// Appends a NUL-terminated literal or parsed line to the current view mode, then redraws changed rows.
/// The state borrow ends before drawing. Port of `window_copy_vadd()`.
pub fn window_copy_add(ui: UiBorrow<'_>, pane: PaneKey, parse: bool, build: impl FnOnce(&mut ByteWriter)) {
    crate::ui::mode::Modes::new(ui)
        .with_current(pane, |context| {
            // Step 1: prepare the line within the current mode's dispatch.
            let message = build_bytes(build);
            let message = c_string_bytes(&message);
            let state = context.state::<CopyModeState>();
            // Step 2: update backing and history before releasing the state borrow.
            let (old_cursor_y, history_size, cursor_y) = {
                let mut data = state.borrow_mut();
                ui.with_paneless_input(|input| data.append_view_line(input, context.id(), message, parse))
            };
            // Step 3: redraw history and changed rows without retaining the state borrow.
            if history_size != 0 {
                window_copy_redraw_lines_ctx(context, 0, 1);
            }
            // Parsed output can move above the old cursor through an escape sequence.
            window_copy_redraw_lines_ctx(context, old_cursor_y, (cursor_y + 1).wrapping_sub(old_cursor_y));
        })
        .expect("view mode pane has no current mode");
}

/// Invoke a callback on the pane's current mode without retaining the registry borrow across dispatch.
/// Returns `None` if the pane or its current instance is absent; callers using copy state must establish
/// that the selected descriptor is copy/view mode. The callback may reenter mode dispatch or reset the mode.
pub fn window_copy_with_current_mode<T>(
    ui: UiBorrow<'_>,
    pane: PaneKey,
    callback: impl FnOnce(&mut ModeCtx<'_>) -> T,
) -> Option<T> {
    crate::ui::mode::Modes::new(ui).with_current(pane, callback)
}

/// Check that the callback's mode instance is still the pane's current one after a reentrant operation.
/// Returns `false` if the pane was removed or its current mode changed.
pub fn window_copy_mode_is_current(context: &ModeCtx<'_>) -> bool {
    context
        .ui()
        .with_pane_ui(context.pane_key(), |ui| ui.current_mode_id() == Some(context.id()))
        .unwrap_or(false)
}

/// Remove this instance's deadline owner before releasing search, jump, parser and screen resources.
/// Requires installed copy/view state; the state allocation can outlive this callback but is no longer usable.
/// Port of `window_copy_free()`.
pub(in crate::ui::mode) fn window_copy_mode_teardown(context: &mut ModeCtx<'_>) {
    let (_, owner) = context.deadline_owner();
    let mux = context
        .ui()
        .mux();
    mux.deadlines()
        .remove_owner(owner);
    let state = context.state::<CopyModeState>();
    let mut state = state.borrow_mut();
    context
        .ui()
        .with_paneless_input(|input| state.clear_resources(input));
}

/// Rebuild display rows after a backing-size change, clearing selection and stale search marks first.
/// Recomputes marks only for a previously marked, non-timed-out search; if that reenters and replaces the
/// current mode, stops before updating its search origin. Port of `window_copy_size_changed()`.
pub fn window_copy_size_changed_ctx(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let search = state
        .borrow()
        .search()
        .has_marks();
    let search_index = state
        .borrow()
        .search()
        .current_index();
    window_copy_clear_selection_ctx(context);
    window_copy_clear_marks_ctx(context);
    state
        .borrow_mut()
        .search_mut()
        .set_current_index(search_index);
    let height = state
        .borrow()
        .screen()
        .grid()
        .height();
    let mut writer_state = {
        let mut data = state.borrow_mut();
        context
            .ui()
            .with_writer(|borrow| ScreenWriter::start(borrow, data.screen_mut()).into_state())
    };
    for row in 0..height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    {
        let mut data = state.borrow_mut();
        context
            .ui()
            .with_writer(|borrow| {
                let mut writer = ScreenWriter::resume(borrow, data.screen_mut(), writer_state);
                writer.finish();
            });
    }
    let search_regex = {
        let data = state.borrow();
        (search
            && !data
                .search()
                .timed_out())
        .then_some(
            data.search()
                .regex(),
        )
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, None, search_regex, false);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    let mut data = state.borrow_mut();
    let position = data.position();
    let offset = data.history_offset();
    data.search_mut()
        .set_origin(position, offset);
}
/// Reflow copy/view backing, invalidate size-dependent selection/search state, then redraw the screen.
/// Requires installed live state and valid screen dimensions. Port of `window_copy_resize()`.
pub(in crate::ui::mode) fn window_copy_mode_resize(context: &mut ModeCtx<'_>, (width, height): (u32, u32)) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .resize_backing(width, height);
    window_copy_size_changed_ctx(context);
    window_copy_redraw_screen_ctx(context);
}
/// Choose the copy-mode key table from the live window's current `mode-keys` option.
/// Does not mutate state; view mode uses the same tables. Port of `window_copy_key_table()`.
pub(in crate::ui::mode) fn window_copy_mode_key_table(context: &mut ModeCtx<'_>) -> &'static CStr {
    let keys = ModeKeys::from(
        context
            .input()
            .options(context.window_owner())
            .number(b"mode-keys"),
    );
    if keys == ModeKeys::Vi {
        return c"copy-mode-vi";
    }
    c"copy-mode"
}

#[cfg(test)]
mod tests {
    #[test]
    fn trimming_a_blank_source_keeps_a_row_for_reflow() {
        let (core, state) = super::super::test_support::copy_state(4, 1);
        let mut source = crate::emulator::screen::Screen::default();
        source.init(
            core.ui_borrow()
                .screen_resources(),
            8,
            3,
            0,
        );
        source.set_cursor(crate::kernel::geometry::Point {
            x: 7,
            y: 2,
        });
        let (backing, cursor) = state.clone_backing(
            core.ui_borrow()
                .screen_resources(),
            &source,
            true,
            true,
        );
        assert_eq!(
            backing
                .grid()
                .height(),
            1
        );
        assert_eq!(cursor, (0, 0));
    }
    use super::super::test_support;
    use crate::emulator::screen::Screen;
    use crate::emulator::test_support::grid::standalone_grid;
    use crate::kernel::cell::Cell;
    use crate::kernel::geometry::Point;
    use crate::text::utf8::Utf8Char;

    mod backing_clone {
        use super::*;

        /// Given literal non-UTF-8 cells, when cloning without trimming, then cells and cursor survive.
        #[test]
        fn preserves_raw_cells_and_the_source_cursor() {
            // Given
            let (core, state) = test_support::copy_state(4, 3);
            let mut source = Screen::default();
            source.init(
                core.ui_borrow()
                    .screen_resources(),
                4,
                3,
                10,
            );
            source
                .grid_mut()
                .set_cell(
                    1,
                    1,
                    &Cell {
                        character: Utf8Char::from_byte(0xff),
                        ..Cell::default()
                    },
                );
            source.set_cursor(Point {
                x: 3,
                y: 2,
            });
            // When
            let (backing, cursor) = state.clone_backing(
                core.ui_borrow()
                    .screen_resources(),
                &source,
                false,
                false,
            );
            // Then
            assert_eq!(cursor, (3, 2), "source cursor");
            assert_eq!(
                backing
                    .grid()
                    .cell(1, 1)
                    .character
                    .as_bytes(),
                b"\xff",
                "raw cell"
            );
        }
    }

    #[test]
    fn initializing_copy_cursor_preserves_history_and_visible_positions() {
        let (_core, mut state) = test_support::copy_state(8, 4);
        let mut grid = standalone_grid(8, 8, 0);
        grid.set_history_size(4);
        grid.set_height(4);
        state.initialize_copy_cursor(&grid, (2, 1), 6);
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
            (2, 0, 3)
        );
        assert_eq!(
            (
                state
                    .jump()
                    .mark(),
                state
                    .jump()
                    .mark_visible()
            ),
            (
                Point {
                    x: 2,
                    y: 1
                },
                false
            )
        );
        assert_eq!(
            state
                .screen()
                .cursor(),
            Point {
                x: 6,
                y: 0
            }
        );
        state.initialize_copy_cursor(&grid, (3, 6), 7);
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
            (3, 2, 0)
        );
        assert_eq!(
            state
                .jump()
                .mark(),
            Point {
                x: 3,
                y: 6
            }
        );
        assert_eq!(
            state
                .screen()
                .cursor(),
            Point {
                x: 7,
                y: 2
            }
        );
    }

    #[test]
    fn cloning_backing_trims_blank_rows_and_clamps_source_cursor() {
        let (_core, state) = test_support::copy_state(4, 3);
        let ui = _core.ui_borrow();
        let mut source = Screen::default();
        source.init(ui.screen_resources(), 4, 3, 10);
        source
            .grid_mut()
            .set_cell(
                0,
                0,
                &Cell {
                    character: Utf8Char::from_byte(b'x'),
                    ..Cell::default()
                },
            );
        source.set_cursor(Point {
            x: 2,
            y: 2,
        });
        let (backing, cursor) = state.clone_backing(ui.screen_resources(), &source, true, true);
        assert_eq!(cursor, (0, 0));
        let cell = backing
            .grid()
            .cell(0, 0);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"x"
        );
        let (_, cursor) = state.clone_backing(ui.screen_resources(), &source, false, true);
        assert_eq!(cursor, (2, 2));
    }

    #[test]
    fn resizing_backing_reflows_the_copy_cursor() {
        let (_core, mut state) = test_support::copy_state(4, 2);
        let mut source = Screen::default();
        source.init(
            _core
                .ui_borrow()
                .screen_resources(),
            4,
            2,
            10,
        );
        for (column, &byte) in b"abcd"
            .iter()
            .enumerate()
        {
            source
                .grid_mut()
                .set_cell(
                    column as u32,
                    0,
                    &Cell {
                        character: Utf8Char::from_byte(byte),
                        ..Cell::default()
                    },
                );
        }
        state
            .cursor_mut()
            .position_mut()
            .x = 3;
        **state.backing_mut() = source;
        state.resize_backing(2, 2);
        let source = state.backing();
        let row = state.visible_row(
            source.grid(),
            state
                .position()
                .y,
        );
        let cell = source
            .grid()
            .cell(
                state
                    .position()
                    .x,
                row,
            );
        assert_eq!(
            cell.character
                .as_bytes(),
            b"d"
        );
        assert_eq!(
            state
                .screen()
                .grid()
                .width(),
            2
        );
    }
}
