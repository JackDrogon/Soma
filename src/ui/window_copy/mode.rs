use super::*;

pub(super) fn window_copy_arm_deadline_ctx(context: &mut ModeCtx<'_>, kind: DeadlineKind) {
    let state = context.state::<CopyModeState>();
    let (order, interval) = {
        let data = state.borrow();
        match kind {
            DeadlineKind::CopyDrag => (
                data.drag_deadline_order
                    .expect("copy mode has no drag deadline order"),
                WINDOW_COPY_DRAG_REPEAT_TIME,
            ),
            DeadlineKind::CopyRefresh => (
                data.refresh_deadline_order
                    .expect("copy mode has no refresh deadline order"),
                WINDOW_COPY_REFRESH_INTERVAL,
            ),
            _ => return,
        }
    };
    let core = context.core();
    let owner = context
        .id()
        .deadline_owner();
    if core
        .try_arm(owner, kind, order, Instant::now() + Duration::from_micros(interval as u64))
        .is_err()
    {
        crate::fatalx!("out of memory");
    }
}
impl CopyModeState {
    fn initialize_copy_cursor(&mut self, grid: &Grid, (column, absolute_row): (u32, u32), visible_column: u32) {
        self.cursor_mut()
            .position_mut()
            .x = column;
        if absolute_row < grid.history_size {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(grid.history_size - absolute_row);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = absolute_row - grid.history_size;
            self.scroll_to_offset(0);
        }
        self.screen
            .cursor_x = visible_column;
        self.screen
            .cursor_y = self
            .position()
            .y;
        self.jump_mut()
            .initialize_mark(Point {
                x: column,
                y: absolute_row,
            });
    }

    fn resize_backing(&mut self, width: u32, height: u32) {
        self.screen
            .resize(width, height, false);
        let absolute_row = self
            .backing
            .grid()
            .history_size
            + self
                .position()
                .y;
        self.scroll_to_offset(
            self.history_offset()
                .min(absolute_row),
        );
        let mut cursor = (
            self.position()
                .x,
            absolute_row - self.history_offset(),
        );
        let grid = self
            .backing
            .grid();
        let wrapped = if grid.width != width {
            Some(grid.wrap_position(cursor.0, cursor.1))
        } else {
            None
        };
        self.backing
            .resize_cursor(width, height, true, false, false);
        if let Some((x, y)) = wrapped {
            cursor = self
                .backing
                .grid()
                .unwrap_position(x, y);
        }
        self.cursor_mut()
            .position_mut()
            .x = cursor.0;
        let history_size = self
            .backing
            .grid()
            .history_size;
        if cursor.1 < history_size {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(history_size - cursor.1);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = cursor.1 - history_size;
            self.scroll_to_offset(0);
        }
    }
}
pub(super) fn window_copy_sync_backing_ctx(context: &mut ModeCtx<'_>) -> bool {
    let source = context.source_pane_key();
    let pane = context.pane_key();
    let state = context.state::<CopyModeState>();
    let mut data = state.borrow_mut();
    if data.viewmode != 0 || source != Some(pane) {
        return false;
    }
    context
        .core()
        .with_registry(|registry| {
            let pane = registry
                .pane(context.pane_key())
                .expect("copy source pane is registered");
            data.sync_backing(pane.base())
        })
}

fn window_copy_init_ctx_cb(
    _core: &CoreState,
    target: crate::terminal::screen_write::WriterTarget,
    context: &mut TtyCommandContext,
) {
    let crate::terminal::screen_write::WriterTarget::Mode(_pane, _instance) = target else {
        unreachable!("mode writer has a non-mode target");
    };
    context.redraw = None;
    context.set_client = None;
}

/// Appends one line to a view-mode pane's backing screen and redraws what
/// changed.
///
/// `parse` picks how the line is read: as terminal output, where escape
/// sequences act, or as literal text written through the default cell. Either
/// way the whole line is assembled first and ends at its first NUL, which is
/// where both C paths stopped as well.
pub(crate) fn window_copy_add(core: &CoreState, pane: PaneKey, parse: i32, build: impl FnOnce(&mut ByteWriter)) {
    let mode = core
        .with_registry(|registry| {
            registry
                .pane(pane)
                .expect("view mode pane is registered")
                .current_mode_id()
        })
        .expect("view mode pane has no current mode");
    core.modes()
        .with_mode(mode, |context| window_copy_add_ctx(context, parse != 0, build))
        .expect("view mode pane has no current mode");
}

fn window_copy_add_ctx(context: &mut ModeCtx<'_>, parse: bool, build: impl FnOnce(&mut ByteWriter)) {
    let message =
        try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
    let message = c_string_bytes(&message);
    let core = context.core();
    let id = context.id();
    let state = context.state::<CopyModeState>();
    let (old_cursor_y, history_size, cursor_y) = {
        let mut data = state.borrow_mut();
        let CopyModeState {
            backing,
            backing_written,
            ictx,
            ..
        } = &mut *data;
        let old_history_size = backing
            .grid()
            .history_size;
        let old_cursor_y = backing.cursor_y;
        {
            let mut writer = ScreenWriter::start(core, backing);
            if *backing_written != 0 {
                writer.carriage_return();
                writer.linefeed(false, Colour::Default);
            } else {
                *backing_written = 1;
            }
            writer.finish();
        }
        // This paneless parser has no palette or client owner. Its initializer only clears
        // TTY callbacks, so backing writes cannot re-enter the borrowed mode state.
        if parse {
            let parser = ictx
                .as_deref_mut()
                .expect("view mode has no input parser");
            input_parse_screen(
                core,
                parser,
                backing,
                Some(window_copy_init_ctx_cb),
                crate::terminal::screen_write::WriterTarget::Mode(id.pane, id.instance),
                message,
            );
        } else {
            let mut writer = ScreenWriter::start(core, backing);
            writer.nputs_bytes(0, &grid_default_cell, message);
            writer.finish();
        }

        // View-mode output can trim history past the old size while the view is open.
        let history_size = backing
            .grid()
            .history_size;
        let cursor_y = backing.cursor_y;
        let history_offset = data
            .history_offset()
            .wrapping_add(history_size.wrapping_sub(old_history_size));
        data.scroll_to_offset(history_offset);
        (old_cursor_y, history_size, cursor_y)
    };
    if history_size != 0 {
        window_copy_redraw_lines_ctx(context, 0, 1);
    }
    // Parsed view-mode output can move the cursor above old_cy with an escape sequence.
    window_copy_redraw_lines_ctx(context, old_cursor_y, (cursor_y + 1).wrapping_sub(old_cursor_y));
}
pub(crate) fn window_copy_handle_deadline(core: &CoreState, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() {
        return;
    }
    core.modes()
        .with_mode(id, |context| match due.kind {
            DeadlineKind::CopyDrag => window_copy_handle_drag_deadline(context),
            DeadlineKind::CopyRefresh => window_copy_handle_refresh_deadline(context),
            _ => {}
        });
}

impl ModeStateScreen for CopyModeState {
    fn lend_screen(&self, read: &mut dyn FnMut(&Screen)) {
        read(&self.screen);
    }

    fn lend_screen_mut(&mut self, write: &mut dyn FnMut(&mut Screen)) {
        write(&mut self.screen);
    }
}

pub static window_copy_mode: WindowModeDescriptor = {
    let mut descriptor =
        WindowModeDescriptor::native(c"copy-mode", None, 0, window_copy_init, window_copy_mode_teardown);
    descriptor.resize = Some(window_copy_mode_resize);
    descriptor.style_changed = Some(window_copy_mode_style_changed);
    descriptor.key_table = Some(window_copy_mode_key_table);
    descriptor.command = Some(window_copy_mode_command);
    descriptor.formats = Some(window_copy_mode_formats);
    descriptor.screen = Some(window_copy_mode_screen);
    descriptor
};
pub static window_view_mode: WindowModeDescriptor = {
    let mut descriptor =
        WindowModeDescriptor::native(c"view-mode", None, 0, window_copy_view_init, window_copy_mode_teardown);
    descriptor.resize = Some(window_copy_mode_resize);
    descriptor.style_changed = Some(window_copy_mode_style_changed);
    descriptor.key_table = Some(window_copy_mode_key_table);
    descriptor.command = Some(window_copy_mode_command);
    descriptor.formats = Some(window_copy_mode_formats);
    descriptor.screen = Some(window_copy_mode_screen);
    descriptor
};

pub(super) fn window_copy_with_current_mode<T>(
    core: &CoreState,
    pane: PaneKey,
    callback: impl FnOnce(&mut ModeCtx<'_>) -> T,
) -> Option<T> {
    let id = core.with_registry(|registry| {
        registry
            .pane(pane)?
            .current_mode_id()
    })?;
    core.modes()
        .with_mode(id, callback)
}

pub(super) fn window_copy_mode_is_current(context: &ModeCtx<'_>) -> bool {
    context
        .core()
        .with_registry(|registry| {
            registry
                .pane(context.pane_key())
                .is_some_and(|pane| pane.current_mode_id() == Some(context.id()))
        })
}

pub(super) fn window_copy_mode_id(pane: &Pane) -> Option<ModeId> {
    let descriptor = pane.current_mode_descriptor()?;
    if !ptr::eq(descriptor, &window_copy_mode) && !ptr::eq(descriptor, &window_view_mode) {
        return None;
    }
    pane.current_mode_id()
}

fn window_copy_common_init(context: &ModeCtx<'_>) -> Rc<RefCell<CopyModeState>> {
    let core = context.core();
    let drag_deadline_order = match core.allocate_deadline_order() {
        Ok(order) => order,
        Err(_) => crate::fatalx!("out of memory"),
    };
    let refresh_deadline_order = match core.allocate_deadline_order() {
        Ok(order) => order,
        Err(_) => crate::fatalx!("out of memory"),
    };
    let (width, height, searchtype, searchregex, searchstr) = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("copy pane is registered");
        let grid = pane
            .base()
            .grid();
        let (kind, regex, search) = match &pane.searchstr {
            Some(search) => (CopySearchOrJump::SearchUp, pane.searchregex, Some(search.clone())),
            None => (CopySearchOrJump::Off, 0, None),
        };
        (grid.width, grid.height, kind, regex, search)
    });
    let mut screen = Screen::default();
    screen.init(core, width, height, 0);
    screen.apply_default_cursor(crate::terminal::screen::DefaultCursor::read(
        core.options(OptionOwner::GlobalWindow),
    ));
    let modekeys = option_number(core, context.window_owner(), b"mode-keys") as i32;
    let mut state = CopyModeState::new(screen, modekeys, [drag_deadline_order, refresh_deadline_order]);
    state.searchtype = searchtype;
    state.searchregex = searchregex;
    state.searchstr = searchstr;
    context.install_state(state, true)
}
fn window_copy_init(context: &mut ModeCtx<'_>, arguments: ModeInitArgs<'_>) -> bool {
    let state = window_copy_common_init(context);
    let core = context.core();
    let source = context
        .source_pane_key()
        .expect("copy mode has a source pane");
    let arguments = arguments
        .arguments
        .expect("copy mode requires command arguments");
    let trim = source != context.pane_key();
    let (backing, backing_cursor, source_window) = core.with_registry(|registry| {
        let source = registry
            .pane(source)
            .expect("copy source pane is registered");
        let mut data = state.borrow_mut();
        let (backing, cursor) = data.clone_backing(core, source.base(), trim, true);
        data.sync_snapshot(
            source
                .base()
                .grid(),
        );
        data.screen
            .hyperlinks = source
            .base()
            .hyperlinks
            .clone();
        (
            backing,
            cursor,
            source
                .window_key()
                .expect("copy source has a window"),
        )
    });
    let (cursor_x, cursor_y, screen_height) = {
        let mut data = state.borrow_mut();
        let cursor_x = data.cursor_offset(
            backing.grid(),
            core,
            OptionOwner::Window(source_window),
            backing_cursor.0,
            data.screen
                .grid()
                .width,
        );
        data.initialize_copy_cursor(backing.grid(), backing_cursor, cursor_x);
        data.backing = backing;
        data.scroll_exit = arguments.flag_count(b'e') != 0;
        data.hide_position = arguments.flag_count(b'H') as i32;
        (
            cursor_x,
            data.position()
                .y,
            data.screen
                .grid()
                .height,
        )
    };

    let mut writer_state = {
        let mut data = state.borrow_mut();
        ScreenWriter::start(core, &mut data.screen).into_state()
    };
    for row in 0..screen_height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    let mut data = state.borrow_mut();
    let mut writer = ScreenWriter::resume(core, &mut data.screen, writer_state);
    writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
    writer.finish();
    data.recentre_state = CopyRecentreState::Middle;
    data.recentre_line = 0;
    true
}
fn window_copy_view_init(context: &mut ModeCtx<'_>, _arguments: ModeInitArgs<'_>) -> bool {
    let core = context.core();
    let (width, height) = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("view pane is registered");
        let grid = pane
            .base()
            .grid();
        (grid.width, grid.height)
    });
    let state = window_copy_common_init(context);
    let mut backing = CopyBacking::default();
    backing.init(core, width, height, UINT_MAX);
    let history_size = backing
        .grid()
        .history_size;
    let parser = InputParser::new(core, InputOwner::default());
    let mut data = state.borrow_mut();
    data.viewmode = 1;
    data.line_numbers = CopyLineNumberOverride::Off;
    data.backing = backing;
    data.ictx = Some(parser);
    let position = data.position();
    let mark = Point {
        x: position.x,
        y: history_size + position.y - data.history_offset(),
    };
    data.jump_mut()
        .initialize_mark(mark);
    true
}
fn window_copy_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let (_, owner) = context.deadline_owner();
    context
        .core()
        .remove_deadline_owner(owner);
    let state = context.state::<CopyModeState>();
    let mut state = state.borrow_mut();
    state.clear_search_marks();
    state
        .jump_mut()
        .clear_target();
    let parser = state
        .ictx
        .take();
    drop(parser);
    state.searchstr = None;
    state
        .backing
        .free();
    state
        .screen
        .free();
}

fn window_copy_mode_screen(context: &mut ModeCtx<'_>, _args: ()) -> Rc<Screen> {
    let state = context.state::<CopyModeState>();
    state
        .borrow()
        .backing
        .snapshot()
}
pub(super) fn window_copy_size_changed_ctx(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let search = state
        .borrow()
        .searchmark
        .is_some();
    window_copy_clear_selection_ctx(context);
    window_copy_clear_marks_ctx(context);
    let height = state
        .borrow()
        .screen
        .grid()
        .height;
    let mut writer_state = {
        let mut data = state.borrow_mut();
        ScreenWriter::start(context.core(), &mut data.screen).into_state()
    };
    for row in 0..height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    {
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(context.core(), &mut data.screen, writer_state);
        writer.finish();
    }
    let search_regex = {
        let data = state.borrow();
        (search && data.timeout == 0).then_some(data.searchregex)
    };
    if let Some(search_regex) = search_regex {
        window_copy_search_marks_ctx(context, None, search_regex, 0);
        if !window_copy_mode_is_current(context) {
            return;
        }
    }
    let mut data = state.borrow_mut();
    data.searchx = data
        .position()
        .x as i32;
    data.searchy = data
        .position()
        .y as i32;
    data.searcho = data.history_offset() as i32;
}
fn window_copy_mode_resize(context: &mut ModeCtx<'_>, (width, height): (u32, u32)) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .resize_backing(width, height);
    window_copy_size_changed_ctx(context);
    window_copy_redraw_screen_ctx(context);
}
fn window_copy_mode_key_table(context: &mut ModeCtx<'_>, _args: ()) -> &'static CStr {
    let vi_mode: i64 = MODEKEY_VI.into();
    if option_number(context.core(), context.window_owner(), b"mode-keys") == vi_mode {
        return c"copy-mode-vi";
    }
    c"copy-mode"
}

#[cfg(test)]
mod tests {
    use super::*;

    mod view_add {
        use super::*;
        use crate::mux::window::window_pane_set_mode;
        use crate::terminal::colour::AnsiColour;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a view backing, when escaped red text is appended twice, then both lines retain its colour.
        #[test]
        fn parses_escapes_into_backing() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert_eq!(window_pane_set_mode(core, pane, None, &window_view_mode, None, None, None), 0);

            // When
            for _ in 0..2 {
                window_copy_add(core, pane, 1, |out| out.bytes(b"\x1b[31mred"));
            }

            // Then
            window_copy_with_current_mode(core, pane, |context| {
                let state = context.state::<CopyModeState>();
                let data = state.borrow();
                let grid = data
                    .backing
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
            window_pane_reset_mode(core, pane);
        }
    }

    mod backing_clone {
        use super::*;

        /// Given literal non-UTF-8 cells, when cloning without trimming, then cells and cursor survive.
        #[test]
        fn preserves_raw_cells_and_the_source_cursor() {
            // Given
            let (core, state) = state::test_support::copy_state(4, 3);
            let mut source = Screen::default();
            source.init(&core, 4, 3, 10);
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
            source.cursor_x = 3;
            source.cursor_y = 2;
            // When
            let (backing, cursor) = state.clone_backing(&core, &source, false, false);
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
        let (_core, mut state) = state::test_support::copy_state(8, 4);
        let mut grid = Grid::standalone(8, 8, 0);
        grid.history_size = 4;
        grid.height = 4;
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
            (
                state
                    .screen
                    .cursor_x,
                state
                    .screen
                    .cursor_y
            ),
            (6, 0)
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
            (
                state
                    .screen
                    .cursor_x,
                state
                    .screen
                    .cursor_y
            ),
            (7, 2)
        );
    }

    #[test]
    fn cloning_backing_trims_blank_rows_and_clamps_source_cursor() {
        let (_core, state) = state::test_support::copy_state(4, 3);
        let mut source = Screen::default();
        source.init(&_core, 4, 3, 10);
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
        source.cursor_x = 2;
        source.cursor_y = 2;
        let (backing, cursor) = state.clone_backing(&_core, &source, true, true);
        assert_eq!(cursor, (0, 0));
        let cell = backing
            .grid()
            .cell(0, 0);
        assert_eq!(
            cell.character
                .as_bytes(),
            b"x"
        );
        let (_, cursor) = state.clone_backing(&_core, &source, false, true);
        assert_eq!(cursor, (2, 2));
    }

    #[test]
    fn resizing_backing_reflows_the_copy_cursor() {
        let (_core, mut state) = state::test_support::copy_state(4, 2);
        let mut source = Screen::default();
        source.init(&_core, 4, 2, 10);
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
        *state.backing = source;
        state.resize_backing(2, 2);
        let source = &state.backing;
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
                .screen
                .grid()
                .width,
            2
        );
    }
}
