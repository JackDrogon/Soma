use super::*;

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
    let core = context.core();
    let owner = context
        .id()
        .deadline_owner();
    core.arm(owner, kind, order, Instant::now() + interval);
}
impl CopyModeState {
    fn initialize_copy_cursor(&mut self, grid: &Grid, (column, absolute_row): (u32, u32), visible_column: u32) {
        self.cursor_mut()
            .position_mut()
            .x = column;
        if absolute_row < grid.history_size() {
            self.cursor_mut()
                .position_mut()
                .y = 0;
            self.scroll_to_offset(grid.history_size() - absolute_row);
        } else {
            self.cursor_mut()
                .position_mut()
                .y = absolute_row - grid.history_size();
            self.scroll_to_offset(0);
        }
        let cursor = Point {
            x: visible_column,
            y: self
                .position()
                .y,
        };
        self.screen_mut()
            .set_cursor(cursor);
        self.jump_mut()
            .initialize_mark(Point {
                x: column,
                y: absolute_row,
            });
    }

    fn resize_backing(&mut self, width: u32, height: u32) {
        self.screen_mut()
            .resize(width, height, false);
        let absolute_row = self
            .backing()
            .grid()
            .history_size()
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
            .backing()
            .grid();
        let wrapped = if grid.width() != width {
            Some(grid.wrap_position(cursor.0, cursor.1))
        } else {
            None
        };
        self.backing_mut()
            .resize_cursor(width, height, true, false, false);
        if let Some((x, y)) = wrapped {
            cursor = self
                .backing()
                .grid()
                .unwrap_position(x, y);
        }
        self.cursor_mut()
            .position_mut()
            .x = cursor.0;
        let history_size = self
            .backing()
            .grid()
            .history_size();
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
    if data.is_view_mode() || source != Some(pane) {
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

pub(super) fn window_copy_init_ctx_cb(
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
        .with_mode(mode, |context| CopyCtx::new(context).append_line(parse != 0, build))
        .expect("view mode pane has no current mode");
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

pub static WINDOW_COPY_MODE: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"copy-mode",
        None,
        crate::ui::window_panes::WindowPanesFlags::empty(),
        window_copy_init,
        window_copy_mode_teardown,
    );
    descriptor.resize = Some(window_copy_mode_resize);
    descriptor.style_changed = Some(window_copy_mode_style_changed);
    descriptor.key_table = Some(window_copy_mode_key_table);
    descriptor.command = Some(window_copy_mode_command);
    descriptor.formats = Some(window_copy_mode_formats);
    descriptor.screen = Some(window_copy_mode_screen);
    descriptor
};
pub static WINDOW_VIEW_MODE: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"view-mode",
        None,
        crate::ui::window_panes::WindowPanesFlags::empty(),
        window_copy_view_init,
        window_copy_mode_teardown,
    );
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

fn window_copy_common_init(context: &ModeCtx<'_>, viewmode: bool) -> Rc<RefCell<CopyModeState>> {
    let core = context.core();
    let drag_deadline_order = core.new_deadline_order();
    let refresh_deadline_order = core.new_deadline_order();
    let (width, height, searchtype, searchregex, searchstr) = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("copy pane is registered");
        let grid = pane
            .base()
            .grid();
        let (text, regex) = pane.search();
        let (kind, regex, search) = match text {
            Some(search) => (CopySearchOrJump::SearchUp, regex, Some(search.to_owned())),
            None => (CopySearchOrJump::Off, false, None),
        };
        (grid.width(), grid.height(), kind, regex, search)
    });
    let mut screen = Screen::default();
    screen.init(core, width, height, 0);
    screen.apply_default_cursor(crate::terminal::screen::DefaultCursor::read(
        core.options(OptionOwner::GlobalWindow),
    ));
    let modekeys = ModeKeys::from(option_number(core, context.window_owner(), b"mode-keys"));
    let mut state =
        CopyModeState::new(screen, modekeys, [drag_deadline_order, refresh_deadline_order], viewmode);
    if let Some(search) = searchstr {
        state
            .search_mut()
            .remember_search(search, searchtype, SearchDirection::Backward, searchregex);
    }
    context.install_state(state, true)
}
fn window_copy_init(context: &mut ModeCtx<'_>, arguments: ModeInitArgs<'_>) -> bool {
    let state = window_copy_common_init(context, false);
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
        data.screen_mut()
            .set_hyperlinks(
                source
                    .base()
                    .hyperlinks()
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
    let (cursor_x, cursor_y, screen_height) = {
        let mut data = state.borrow_mut();
        let cursor_x = data.cursor_offset(
            backing.grid(),
            core,
            OptionOwner::Window(source_window),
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

    let mut writer_state = {
        let mut data = state.borrow_mut();
        ScreenWriter::start(core, data.screen_mut()).into_state()
    };
    for row in 0..screen_height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    let mut data = state.borrow_mut();
    let mut writer = ScreenWriter::resume(core, data.screen_mut(), writer_state);
    writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
    writer.finish();
    drop(writer);
    data.set_recentre(CopyRecentreState::Middle, 0);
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
        (grid.width(), grid.height())
    });
    let state = window_copy_common_init(context, true);
    let mut backing = CopyBacking::default();
    backing.init(core, width, height, u32::MAX);
    let history_size = backing
        .grid()
        .history_size();
    let parser = crate::terminal::input::InputParserHandle::new(core, InputOwner::default());
    let mut data = state.borrow_mut();
    data.set_line_numbers(CopyLineNumberOverride::Off);
    data.replace_backing(backing);
    data.install_input_parser(Some(parser));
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
    state.clear_resources();
}

fn window_copy_mode_screen(context: &mut ModeCtx<'_>, _args: ()) -> Rc<Screen> {
    let state = context.state::<CopyModeState>();
    state
        .borrow()
        .backing()
        .snapshot()
}
pub(super) fn window_copy_size_changed_ctx(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let search = state
        .borrow()
        .search()
        .has_marks();
    window_copy_clear_selection_ctx(context);
    window_copy_clear_marks_ctx(context);
    let height = state
        .borrow()
        .screen()
        .grid()
        .height();
    let mut writer_state = {
        let mut data = state.borrow_mut();
        ScreenWriter::start(context.core(), data.screen_mut()).into_state()
    };
    for row in 0..height {
        writer_state = window_copy_write_mode_line_ctx(context, writer_state, row);
    }
    {
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(context.core(), data.screen_mut(), writer_state);
        writer.finish();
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
fn window_copy_mode_resize(context: &mut ModeCtx<'_>, (width, height): (u32, u32)) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .resize_backing(width, height);
    window_copy_size_changed_ctx(context);
    window_copy_redraw_screen_ctx(context);
}
fn window_copy_mode_key_table(context: &mut ModeCtx<'_>, _args: ()) -> &'static CStr {
    let keys = ModeKeys::from(option_number(context.core(), context.window_owner(), b"mode-keys"));
    if keys == ModeKeys::Vi {
        return c"copy-mode-vi";
    }
    c"copy-mode"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    mod deadlines {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a new view mode, when both copy timers are armed and the mode resets, then their ranks differ and both end.
        #[test]
        fn initialization_registers_independent_timers_and_reset_cancels_them() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(
                core.modes()
                    .set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None)
            );

            // When
            let owner = window_copy_with_current_mode(core, pane, |context| {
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

            // Then
            assert!(core.is_armed(owner, DeadlineKind::CopyDrag), "drag timer not registered");
            assert!(core.is_armed(owner, DeadlineKind::CopyRefresh), "refresh timer not registered");
            core.modes()
                .reset_pane(pane);
            assert!(!core.is_armed(owner, DeadlineKind::CopyDrag), "drag timer survived reset");
            assert!(!core.is_armed(owner, DeadlineKind::CopyRefresh), "refresh timer survived reset");
        }
    }

    mod view_add {
        use super::*;
        use crate::terminal::colour::AnsiColour;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given literal view output containing NUL, when appended, then only the prefix reaches the backing screen.
        #[test]
        fn literal_output_stops_at_the_first_nul() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(
                core.modes()
                    .set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None)
            );
            // When
            window_copy_add(core, pane, 0, |out| out.bytes(b"word\0ignored"));
            // Then
            assert_eq!(
                window_copy_get_line(core, pane, 0)
                    .unwrap()
                    .to_bytes(),
                b"word"
            );
            let mode = window_copy_with_current_mode(core, pane, |context| context.id()).unwrap();
            assert_eq!(
                core.modes()
                    .with_mode(mode, |context| {
                        let state = context.state::<CopyModeState>();
                        state
                            .borrow()
                            .current_offset()
                    }),
                Some((0, 0))
            );
            core.modes()
                .reset_pane(pane);
        }

        /// Given a view backing, when escaped red text is appended twice, then both lines retain its colour.
        #[test]
        fn parses_escapes_into_backing() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            assert!(
                core.modes()
                    .set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None)
            );

            // When
            for _ in 0..2 {
                window_copy_add(core, pane, 1, |out| out.bytes(b"\x1b[31mred"));
            }

            // Then
            window_copy_with_current_mode(core, pane, |context| {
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
            core.modes()
                .reset_pane(pane);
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
            source.set_cursor(Point {
                x: 3,
                y: 2,
            });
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
        source.set_cursor(Point {
            x: 2,
            y: 2,
        });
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
