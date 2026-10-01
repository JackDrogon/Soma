use super::*;

/// The word at coordinates the pane's own view names: copy mode reads the
/// scrolled-back text, so the offset it is scrolled by is taken off here.
pub fn window_copy_get_word(core: &CoreState, pane: PaneKey, x: u32, y: u32) -> Option<CString> {
    window_copy_with_current_mode(core, pane, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let backing = &*data.backing;
        data.word_at(context.core(), backing.grid(), x, y)
    })
    .expect("copy mode pane has no current mode")
}
/// The line at a coordinate the pane's own view names; see
/// [`window_copy_get_word`] for the offset.
pub fn window_copy_get_line(core: &CoreState, pane: PaneKey, y: u32) -> Option<CString> {
    window_copy_with_current_mode(core, pane, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        let backing = &*data.backing;
        data.line_at(backing.grid(), y)
    })
    .expect("copy mode pane has no current mode")
}
/// The hyperlink at coordinates the pane's own view names. This one reads the
/// mode's own screen, which is not scrolled back, so no offset applies.
pub fn window_copy_get_hyperlink(core: &CoreState, pane: PaneKey, x: u32, y: u32) -> Option<CString> {
    window_copy_with_current_mode(core, pane, |context| {
        let state = context.state::<CopyModeState>();
        let data = state.borrow();
        data.hyperlink_at(
            data.screen
                .grid(),
            &data.screen,
            x,
            y,
        )
    })
    .expect("copy mode pane has no current mode")
}
fn with_copy_format_state<T>(
    tree: &FormatTree,
    read: impl FnOnce(&CoreState, &CopyModeState) -> T,
) -> Option<T> {
    let mode = tree.with_pane(Pane::current_mode_id)??;
    let core = tree.core();
    Some(
        core.modes()
            .with_mode(mode, |context| {
                let state = context.state::<CopyModeState>();
                read(core, &state.borrow())
            })
            .expect("copy mode format callback has no current mode"),
    )
}

pub(super) fn window_copy_cursor_hyperlink_cb(tree: &mut FormatTree) -> Option<BString> {
    with_copy_format_state(tree, |_, data| {
        data.hyperlink_at(
            data.screen
                .grid(),
            &data.screen,
            data.position()
                .x,
            data.position()
                .y,
        )
        .map(|value| BString::from(value.into_bytes()))
    })?
}
pub(super) fn window_copy_cursor_word_cb(tree: &mut FormatTree) -> Option<BString> {
    with_copy_format_state(tree, |core, data| {
        let backing = &data.backing;
        data.word_at(
            core,
            backing.grid(),
            data.position()
                .x,
            data.position()
                .y,
        )
        .map(|value| BString::from(value.into_bytes()))
    })?
}
pub(super) fn window_copy_cursor_line_cb(tree: &mut FormatTree) -> Option<BString> {
    with_copy_format_state(tree, |_, data| {
        let backing = &data.backing;
        data.line_at(
            backing.grid(),
            data.position()
                .y,
        )
        .map(|value| BString::from(value.into_bytes()))
    })?
}
pub(super) fn window_copy_search_match_cb(tree: &mut FormatTree) -> Option<BString> {
    with_copy_format_state(tree, |_, data| {
        let backing = &data.backing;
        data.search_match_at_cursor(backing.grid())
    })?
}
pub(super) fn window_copy_mode_formats(context: &mut ModeCtx<'_>, tree: &mut FormatTree) {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let backing = &data.backing;
    let core = context.core();
    let owner = context.window_owner();
    let backing_grid = backing.grid();
    let history_size = backing_grid.history_size;
    let top_line_time = backing
        .grid()
        .line(history_size - data.history_offset())
        .time_seconds(core);
    tree.add(b"top_line_time", |message| write!(message, "{}", top_line_time as u64));
    tree.add(b"scroll_position", |message| {
        write!(
            message,
            "{}",
            data.cursor()
                .history_offset() as i32
        )
    });
    let (position, limit) = if data.line_numbers_are_absolute(core, owner) {
        (history_size - data.history_offset() + 1, history_size + backing_grid.height)
    } else {
        (data.history_offset(), history_size)
    };
    tree.add(b"copy_position", |message| write!(message, "{position}"));
    tree.add(b"copy_position_limit", |message| write!(message, "{limit}"));
    tree.add(b"copy_line_numbers", |message| {
        write!(message, "{}", i32::from(data.line_numbers_active(core, owner)))
    });
    tree.add(b"refresh_active", |message| write!(message, "{}", data.refresh_active));
    tree.add(b"rectangle_toggle", |message| {
        write!(
            message,
            "{}",
            i32::from(
                data.selection()
                    .mode()
                    .rectangle
            )
        )
    });
    tree.add(b"copy_cursor_x", |message| {
        write!(
            message,
            "{}",
            data.cursor()
                .position()
                .x as i32
        )
    });
    tree.add(b"copy_cursor_y", |message| {
        write!(
            message,
            "{}",
            data.cursor()
                .position()
                .y as i32
        )
    });
    if data
        .screen
        .sel
        .is_some()
    {
        tree.add(b"selection_start_x", |message| {
            write!(
                message,
                "{}",
                data.selection()
                    .start()
                    .x as i32
            )
        });
        tree.add(b"selection_start_y", |message| {
            write!(
                message,
                "{}",
                data.selection()
                    .start()
                    .y as i32
            )
        });
        tree.add(b"selection_end_x", |message| {
            write!(
                message,
                "{}",
                data.selection()
                    .end()
                    .x as i32
            )
        });
        tree.add(b"selection_end_y", |message| {
            write!(
                message,
                "{}",
                data.selection()
                    .end()
                    .y as i32
            )
        });
        if data
            .selection()
            .mode()
            .dragging
            != CopyCursorDrag::None
        {
            tree.add(b"selection_active", |message| message.bytes(b"1"));
        } else {
            tree.add(b"selection_active", |message| message.bytes(b"0"));
        }
        if data
            .selection()
            .end()
            .x
            != data
                .selection()
                .start()
                .x
            || data
                .selection()
                .end()
                .y
                != data
                    .selection()
                    .start()
                    .y
        {
            tree.add(b"selection_present", |message| message.bytes(b"1"));
        } else {
            tree.add(b"selection_present", |message| message.bytes(b"0"));
        }
    } else {
        tree.add(b"selection_active", |message| message.bytes(b"0"));
        tree.add(b"selection_present", |message| message.bytes(b"0"));
    }
    match data
        .selection()
        .mode()
        .unit
    {
        CopySelectionUnit::Char => {
            tree.add(b"selection_mode", |message| message.bytes(b"char"));
        }
        CopySelectionUnit::Word => {
            tree.add(b"selection_mode", |message| message.bytes(b"word"));
        }
        CopySelectionUnit::Line => {
            tree.add(b"selection_mode", |message| message.bytes(b"line"));
        }
    }
    tree.add(b"search_present", |message| {
        write!(
            message,
            "{}",
            i32::from(
                !data
                    .searchmark
                    .is_none()
            )
        )
    });
    tree.add(b"search_timed_out", |message| write!(message, "{}", data.timeout));
    if data.searchcount != -1 {
        tree.add(b"search_count", |message| write!(message, "{}", data.searchcount));
        tree.add(b"search_count_partial", |message| write!(message, "{}", data.searchmore));
    }
    tree.add_callback(b"search_match", window_copy_search_match_cb);
    tree.add_callback(b"copy_cursor_word", window_copy_cursor_word_cb);
    tree.add_callback(b"copy_cursor_line", window_copy_cursor_line_cb);
    tree.add_callback(b"copy_cursor_hyperlink", window_copy_cursor_hyperlink_cb);
}
pub(super) fn window_copy_cmd_toggle_position(
    _context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut state = command
        .state
        .borrow_mut();
    state.hide_position = i32::from(state.hide_position == 0);
    CopyCommandAction::Redraw
}
pub(super) fn window_copy_cmd_line_numbers_on(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_set_line_numbers_ctx(context, 1, 1);
    CopyCommandAction::Nothing
}
pub(super) fn window_copy_cmd_line_numbers_off(
    context: &mut ModeCtx<'_>,
    _cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    window_copy_set_line_numbers_ctx(context, 0, 0);
    CopyCommandAction::Nothing
}
pub(super) fn window_copy_cmd_line_numbers_toggle(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let enabled = !command
        .state
        .borrow()
        .line_numbers_active(context.core(), context.window_owner());
    window_copy_set_line_numbers_ctx(context, i32::from(enabled), 1);
    CopyCommandAction::Nothing
}

#[derive(Clone, Copy)]
struct CopyRenderState<'a> {
    history_offset: u32,
    cursor_x: u32,
    cursor_y: u32,
    mark_x: u32,
    mark_y: u32,
    show_mark: bool,
    search_marks: &'a [u8],
    search_direction: i32,
    line_number_mode: CopyLineNumberMode,
    line_number_width: u32,
    screen_width: u32,
}

#[derive(Clone, Copy)]
struct CopyRenderOptions {
    line_number_mode: CopyLineNumberMode,
    line_number_width: u32,
}

impl CopyRenderOptions {
    fn new(data: &CopyModeState, backing: &Screen, core: &CoreState, owner: OptionOwner) -> Self {
        Self {
            line_number_mode: data.line_number_mode(core, owner),
            line_number_width: data.line_number_width(backing.grid(), core, owner),
        }
    }
}

impl<'a> CopyRenderState<'a> {
    fn new(data: &CopyModeState, options: CopyRenderOptions) -> Self {
        Self {
            history_offset: data.history_offset(),
            cursor_x: data
                .position()
                .x,
            cursor_y: data
                .position()
                .y,
            mark_x: data
                .jump()
                .mark()
                .x,
            mark_y: data
                .jump()
                .mark()
                .y,
            show_mark: data
                .jump()
                .mark_visible(),
            search_marks: &[],
            search_direction: data.searchdirection,
            line_number_mode: options.line_number_mode,
            line_number_width: options.line_number_width,
            screen_width: data
                .screen
                .grid()
                .width,
        }
    }

    fn content_width(&self) -> u32 {
        if self.line_number_width >= self.screen_width {
            1
        } else {
            self.screen_width - self.line_number_width
        }
    }

    fn line_number(&self, grid: &Grid, row: u32) -> u32 {
        let absolute = grid.history_size - self.history_offset + row + 1;
        match self.line_number_mode {
            CopyLineNumberMode::Default => row.abs_diff(self.history_offset),
            CopyLineNumberMode::Absolute => absolute,
            CopyLineNumberMode::Hybrid if row == self.cursor_y => absolute,
            CopyLineNumberMode::Off | CopyLineNumberMode::Relative | CopyLineNumberMode::Hybrid => {
                row.abs_diff(self.cursor_y)
            }
        }
    }

    fn search_mark_index(&self, grid: &Grid, x: u32, y: u32) -> Option<u32> {
        let first_row = grid.history_size - self.history_offset;
        if y < first_row || grid.height == 0 || y - first_row >= grid.height {
            return None;
        }
        Some((y - first_row) * grid.width + x)
    }

    fn is_current_match(&self, grid: &Grid, column: u32, row: u32, mode_keys: i32) -> bool {
        let Some(current) = self.search_mark_index(grid, column, row) else {
            return false;
        };
        let mark = self.search_marks[current as usize];
        let cursor_row = grid.history_size - self.history_offset + self.cursor_y;
        let Some(cursor) = self.search_mark_index(grid, self.cursor_x, cursor_row) else {
            return false;
        };
        let cursor = if cursor != 0 && mode_keys == MODEKEY_EMACS && self.search_direction != 0 {
            cursor - 1
        } else {
            cursor
        };
        if self.search_marks[cursor as usize] != mark {
            return false;
        }
        let start = current.min(cursor) as usize;
        let end = current.max(cursor) as usize;
        self.search_marks[start..=end]
            .iter()
            .all(|&value| value == mark)
    }

    fn cursor_offset(&self, cursor_x: u32) -> u32 {
        if self.line_number_width == 0 {
            return cursor_x;
        }
        let content_width = self.content_width();
        if cursor_x >= content_width {
            self.screen_width - 1
        } else {
            self.line_number_width + cursor_x
        }
    }
}

#[derive(Default)]
struct CopyLineStyle {
    position: Cell,
    search_match: Cell,
    current_search_match: Cell,
    mark: Cell,
    current_line: Cell,
    line_number: Cell,
    current_line_number: Cell,
    position_text: Option<BString>,
}

#[derive(Default)]
struct LineNumberText(smallvec::SmallVec<[u8; 16]>);

impl std::fmt::Write for LineNumberText {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0
            .extend_from_slice(text.as_bytes());
        Ok(())
    }
}

impl CopyRenderState<'_> {
    fn styled_cell(&self, grid: &Grid, column: u32, row: u32, mode_keys: i32, styles: &CopyLineStyle) -> Cell {
        let mut cell = grid.cell(column, row);
        let cursor_row = grid.history_size - self.history_offset + self.cursor_y;
        if row == cursor_row {
            if styles
                .current_line
                .foreground
                != Colour::Default
            {
                cell.foreground = styles
                    .current_line
                    .foreground;
            }
            if styles
                .current_line
                .background
                != Colour::Default
            {
                cell.background = styles
                    .current_line
                    .background;
            }
            cell.attributes
                .insert(
                    styles
                        .current_line
                        .attributes,
                );
        }
        let invert = self.show_mark && row == self.mark_y && column == self.mark_x;
        let mut overlay = (self.show_mark && row == self.mark_y).then_some(&styles.mark);
        if !self
            .search_marks
            .is_empty()
            && let Some(index) = self.search_mark_index(grid, column, row)
            && self.search_marks[index as usize] != 0
        {
            overlay = Some(if self.is_current_match(grid, column, row, mode_keys) {
                &styles.current_search_match
            } else {
                &styles.search_match
            });
        }
        if let Some(style) = overlay {
            cell.attributes = style.attributes;
            (cell.foreground, cell.background) = if invert {
                (style.background, style.foreground)
            } else {
                (style.foreground, style.background)
            };
        }
        cell
    }

    fn write_content(
        &self,
        backing: &Screen,
        styles: &CopyLineStyle,
        mode_keys: i32,
        writer: &mut ScreenWriter<'_>,
        row: u32,
    ) {
        let grid = backing.grid();
        let visible_x = self.line_number_width;
        let visible_y = row;
        let backing_y = grid.history_size - self.history_offset + row;
        let width = self.content_width();
        writer.cursor_move(Some(visible_x), Some(visible_y), false);
        for column in 0..width {
            let mut cell = self.styled_cell(grid, column, backing_y, mode_keys, styles);
            if cell
                .character
                .width() as u32
                <= width - column
            {
                if cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    if writer
                        .screen
                        .cursor_y
                        == visible_y
                        && writer
                            .screen
                            .cursor_x
                            <= visible_x + column
                    {
                        cell.flags
                            .remove(CellFlags::PADDING);
                        writer.cursor_move(Some(visible_x + column), Some(visible_y), false);
                        writer.put_char(&cell, b' ');
                    }
                } else if cell
                    .flags
                    .contains(CellFlags::TAB)
                {
                    let width = cell
                        .character
                        .width();
                    cell.flags
                        .remove(CellFlags::TAB);
                    for _ in 0..width {
                        writer.put_char(&cell, b' ');
                    }
                } else {
                    writer.write_cell(&cell);
                }
            } else {
                writer.put_char(&grid_default_cell, b' ');
            }
        }
    }
}
pub(super) fn window_copy_cursor_line_active(core: &CoreState, owner: OptionOwner) -> bool {
    let style = option_string(core, owner, b"copy-mode-current-line-style");
    style.as_slice() != b"default"
}
pub fn window_copy_set_line_numbers(core: &CoreState, pane: PaneKey, enabled: i32) {
    let descriptor = core.with_registry(|registry| {
        registry
            .pane(pane)?
            .current_mode_descriptor()
    });
    if !matches!(descriptor, Some(descriptor) if ptr::eq(descriptor, &window_copy_mode)) {
        return;
    }
    window_copy_with_current_mode(core, pane, |context| window_copy_set_line_numbers_ctx(context, enabled, 0));
}

pub(super) fn window_copy_set_line_numbers_ctx(context: &mut ModeCtx<'_>, enabled: i32, force: i32) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let core = context.core();
    let owner = context.window_owner();
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let active = i32::from(data.line_numbers_active(core, owner));
    let line_numbers = if enabled == 0 {
        CopyLineNumberOverride::Off
    } else if force != 0
        && option_number(core, owner, b"copy-mode-line-numbers") == CopyLineNumberMode::Off as i64
    {
        CopyLineNumberOverride::Forced
    } else {
        CopyLineNumberOverride::Configured
    };
    if data.line_numbers == line_numbers && active == enabled {
        return;
    }
    drop(data);
    state
        .borrow_mut()
        .line_numbers = line_numbers;
    window_copy_redraw_screen_ctx(context);
}
pub fn window_copy_get_current_offset(core: &CoreState, mode: ModeId) -> Option<(u32, u32)> {
    core.modes()
        .with_mode(mode, |context| {
            let state = context.state::<CopyModeState>();
            let data = state.borrow();
            let backing = &*data.backing;
            let history_size = backing
                .grid()
                .history_size;
            (history_size - data.history_offset(), history_size)
        })
}
fn window_copy_prepare_line(context: &mut ModeCtx<'_>, row: u32) -> CopyLineStyle {
    let core = context.core();
    let owner = context.window_owner();
    let state = context.state::<CopyModeState>();
    let line_number_width = {
        let data = state.borrow();
        let backing = &*data.backing;
        data.line_number_width(backing.grid(), core, owner)
    };
    let mut styles = CopyLineStyle::default();
    let mut format = FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
    format.defaults_by_key(None, None, None, Some(context.pane_key()));
    let options = core.options(owner);
    style_apply(&mut styles.position, options, b"copy-mode-position-style", Some(&mut format));
    styles
        .position
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&mut styles.search_match, options, b"copy-mode-match-style", Some(&mut format));
    styles
        .search_match
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&mut styles.current_search_match, options, b"copy-mode-current-match-style", Some(&mut format));
    styles
        .current_search_match
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&mut styles.mark, options, b"copy-mode-mark-style", Some(&mut format));
    styles
        .mark
        .flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&mut styles.current_line, options, b"copy-mode-current-line-style", Some(&mut format));
    styles
        .current_line
        .flags
        .insert(CellFlags::NO_PALETTE);
    if line_number_width != 0 {
        style_apply(&mut styles.line_number, options, b"copy-mode-line-number-style", Some(&mut format));
        styles
            .line_number
            .flags
            .insert(CellFlags::NO_PALETTE);
        style_apply(
            &mut styles.current_line_number,
            options,
            b"copy-mode-current-line-number-style",
            Some(&mut format),
        );
        styles
            .current_line_number
            .flags
            .insert(CellFlags::NO_PALETTE);
    }
    if window_copy_mode_is_current(context) {
        let show_position = {
            let data = state.borrow();
            row == 0
                && data
                    .screen
                    .scroll_upper
                    < data
                        .screen
                        .scroll_lower
                && data.hide_position == 0
        };
        if show_position {
            let value = option_string(core, owner, b"copy-mode-position-format");
            if !value.is_empty() {
                let expanded = format.expand(&value);
                if !expanded.is_empty() {
                    styles.position_text = Some(expanded);
                }
            }
        }
    }
    styles
}

fn window_copy_render_line(
    render: &CopyRenderState<'_>,
    backing: &Screen,
    styles: &CopyLineStyle,
    mode_keys: i32,
    writer: &mut ScreenWriter<'_>,
    row: u32,
) {
    let content_width = render.content_width();
    if render.line_number_width != 0 {
        let current = row == render.cursor_y;
        let line_number = render.line_number(backing.grid(), row);
        writer.cursor_move(Some(0), Some(row), false);
        let cell = if current {
            &styles.current_line_number
        } else {
            &styles.line_number
        };
        // u32 needs at most ten digits; SmallVec keeps this per-line text on the stack.
        let mut number_text = LineNumberText::default();
        std::fmt::Write::write_fmt(
            &mut number_text,
            format_args!("{line_number:>digits$} ", digits = render.line_number_width as usize - 1),
        )
        .expect("inline line number write cannot fail");
        writer.nputs_bytes(render.line_number_width as isize, cell, &number_text.0);
    }
    render.write_content(backing, styles, mode_keys, writer, row);
    if let Some(position_text) = &styles.position_text {
        writer.cursor_move(Some(render.line_number_width), Some(0), false);
        format_draw(writer, &styles.position, content_width, position_text, None, false);
    }
    if row == render.cursor_y && render.cursor_x >= content_width {
        writer.cursor_move(Some(render.cursor_offset(render.cursor_x)), Some(row), false);
        writer.put_char(&grid_default_cell, b'$');
    }
}

pub(super) fn window_copy_write_line_ctx(context: &mut ModeCtx<'_>, writer: &mut ScreenWriter<'_>, row: u32) {
    writer.cursor_move(Some(0), Some(row), false);
    let styles = window_copy_prepare_line(context, row);
    if !window_copy_mode_is_current(context) {
        return;
    }
    let core = context.core();
    let owner = context.window_owner();
    let mode_keys = option_number(core, owner, b"mode-keys") as i32;
    let state = context.state::<CopyModeState>();
    let options = {
        let data = state.borrow();
        CopyRenderOptions::new(&data, &data.backing, core, owner)
    };
    window_copy_render_pane_line(&state, options, &styles, mode_keys, writer, row);
}

fn window_copy_render_pane_line(
    state: &RefCell<CopyModeState>,
    options: CopyRenderOptions,
    styles: &CopyLineStyle,
    mode_keys: i32,
    writer: &mut ScreenWriter<'_>,
    row: u32,
) {
    let (mut render, backing, marks) = {
        let mut data = state.borrow_mut();
        pane_render_inputs(&mut data, options)
    };
    render.search_marks = marks
        .as_deref()
        .unwrap_or_default();
    window_copy_render_line(&render, &backing, styles, mode_keys, writer, row);
    state
        .borrow_mut()
        .searchmark = marks;
}

pub(super) fn window_copy_write_mode_line_ctx(
    context: &mut ModeCtx<'_>,
    mut writer_state: crate::terminal::screen_write::WriterState,
    row: u32,
) -> crate::terminal::screen_write::WriterState {
    let state = context.state::<CopyModeState>();
    {
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(context.core(), &mut data.screen, writer_state);
        writer.cursor_move(Some(0), Some(row), false);
        writer_state = writer.into_state();
    }
    let styles = window_copy_prepare_line(context, row);
    if !window_copy_mode_is_current(context) {
        return writer_state;
    }
    let core = context.core();
    let owner = context.window_owner();
    let mode_keys = option_number(core, owner, b"mode-keys") as i32;
    let options = {
        let data = state.borrow();
        let backing = &*data.backing;
        CopyRenderOptions::new(&data, backing, core, owner)
    };
    let mut data = state.borrow_mut();
    let mut render = CopyRenderState::new(&data, options);
    let CopyModeState {
        backing,
        screen,
        searchmark,
        ..
    } = &mut *data;
    render.search_marks = searchmark
        .as_deref()
        .unwrap_or_default();
    let mut writer = ScreenWriter::resume(core, screen, writer_state);
    window_copy_render_line(&render, backing, &styles, mode_keys, &mut writer, row);
    writer.into_state()
}

// The render handoff ends the state borrow before pane output and keeps the backing in place for formats.
fn pane_render_inputs(
    data: &mut CopyModeState,
    options: CopyRenderOptions,
) -> (CopyRenderState<'static>, Rc<Screen>, Option<Box<[u8]>>) {
    let render = CopyRenderState::new(data, options);
    (
        render,
        data.backing
            .snapshot(),
        data.searchmark
            .take(),
    )
}

impl CopyModeState {
    pub(super) fn selection_redraw_rows(&self, grid: &Grid, old_y: u32) -> (u32, u32) {
        let start = old_y.min(
            self.position()
                .y,
        );
        let mut end = old_y.max(
            self.position()
                .y,
        );
        if self
            .selection()
            .mode()
            .unit
            == CopySelectionUnit::Word
            && end < grid.height + self.history_offset() - 1
        {
            end += 1;
        }
        (start, end - start + 1)
    }
}

pub(super) fn window_copy_redraw_lines_ctx(context: &mut ModeCtx<'_>, first_row: u32, row_count: u32) {
    let core = context.core();
    let owner = context.window_owner();
    let mode_keys = option_number(core, owner, b"mode-keys") as i32;
    let state = context.state::<CopyModeState>();
    let (cursor_x, cursor_y, line_numbers_active, render_options) = {
        let data = state.borrow();
        let backing = &*data.backing;
        let options = CopyRenderOptions::new(&data, backing, core, owner);
        let render = CopyRenderState::new(&data, options);
        (render.cursor_offset(render.cursor_x), render.cursor_y, render.line_number_width != 0, options)
    };
    let draw_mode_screen = line_numbers_active || CopyCtx::new(context).scrollbar_overlay_visible();

    if draw_mode_screen {
        let mut writer_state = {
            let mut data = state.borrow_mut();
            ScreenWriter::start(core, &mut data.screen).into_state()
        };
        for row in first_row..first_row + row_count {
            {
                let mut data = state.borrow_mut();
                let mut writer = ScreenWriter::resume(core, &mut data.screen, writer_state);
                writer.cursor_move(Some(0), Some(row), false);
                writer_state = writer.into_state();
            }
            let styles = window_copy_prepare_line(context, row);
            if !window_copy_mode_is_current(context) {
                return;
            }
            let mut data = state.borrow_mut();
            let mut render = CopyRenderState::new(&data, render_options);
            let CopyModeState {
                backing,
                screen,
                searchmark,
                ..
            } = &mut *data;
            render.search_marks = searchmark
                .as_deref()
                .unwrap_or_default();
            let mut writer = ScreenWriter::resume(core, screen, writer_state);
            window_copy_render_line(&render, backing, &styles, mode_keys, &mut writer, row);
            writer_state = writer.into_state();
        }
        let mut data = state.borrow_mut();
        let mut writer = ScreenWriter::resume(core, &mut data.screen, writer_state);
        writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
        writer.finish();
        drop(writer);
        drop(data);
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(context.pane_key())
                .expect("copy pane is registered");
            pane.flags
                .insert(crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        });
        return;
    }

    let completed = CopyCtx::new(context).write_pane(|context, writer| {
        for row in first_row..first_row + row_count {
            writer.cursor_move(Some(0), Some(row), false);
            let styles = window_copy_prepare_line(context, row);
            if !window_copy_mode_is_current(context) {
                return false;
            }
            window_copy_render_pane_line(&state, render_options, &styles, mode_keys, writer, row);
        }
        writer.cursor_move(Some(cursor_x), Some(cursor_y), false);
        true
    });
    if !completed {
        return;
    }
    window_pane_scrollbar_redraw(core, context.pane_key());
}
pub(super) fn window_copy_redraw_screen_ctx(context: &mut ModeCtx<'_>) {
    /* SAFETY: ModeCtx owns the live mode; backing and legacy pane accesses are confined to this callback. */
    let state = context.state::<CopyModeState>();
    let height = state
        .borrow()
        .screen
        .grid()
        .height;
    window_copy_redraw_lines_ctx(context, 0, height);
}
pub(super) fn window_copy_mode_style_changed(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<CopyModeState>();
    let has_selection = state
        .borrow()
        .screen
        .sel
        .is_some();
    // SAFETY: the style callback runs inside the mode context, which keeps the pane live.
    if has_selection {
        window_copy_set_selection_ctx(context, false, true);
    }
    window_copy_redraw_screen_ctx(context);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod selection_redraw {
        use super::*;

        /// Given a word selection, when its cursor row changes, then redraw includes the following visible row.
        #[test]
        fn word_selection_extends_redraw_without_crossing_the_last_row() {
            // Given
            let (_core, mut state) = state::test_support::copy_state(8, 4);
            state
                .selection_mut()
                .mode_mut()
                .unit = CopySelectionUnit::Word;
            let grid = Grid::standalone(8, 4, 0);

            // When / Then
            state
                .cursor_mut()
                .position_mut()
                .y = 1;
            assert_eq!(state.selection_redraw_rows(&grid, 0), (0, 3));
            state
                .cursor_mut()
                .position_mut()
                .y = 3;
            assert_eq!(state.selection_redraw_rows(&grid, 1), (1, 3));
        }
    }

    mod render_handoff {
        use super::*;

        /// Given copy backing and search marks, when preparing pane output, then callbacks can still
        /// read the same backing allocation while the marks are temporarily lent to the renderer.
        #[test]
        fn backing_stays_in_place_for_reentrant_format_reads() {
            // Given
            let (core, state) = state::test_support::copy_state(8, 4);
            let state = RefCell::new(state);
            let original = ptr::NonNull::from(
                &*state
                    .borrow()
                    .backing,
            );
            state
                .borrow_mut()
                .searchmark = Some(vec![1; 4].into_boxed_slice());
            let owner = OptionOwner::GlobalWindow;

            // When
            let (_, backing, marks) = {
                let mut data = state.borrow_mut();
                let options = CopyRenderOptions::new(&data, &data.backing, &core, owner);
                pane_render_inputs(&mut data, options)
            };

            // Then
            let data = state.borrow();
            assert_eq!(ptr::NonNull::from(backing.as_ref()), original, "render backing changed allocation");
            assert_eq!(ptr::NonNull::from(&*data.backing), original);
            assert_eq!(
                data.backing
                    .grid()
                    .width,
                8,
                "format callback lost its backing"
            );
            assert!(
                data.searchmark
                    .is_none(),
                "marks must be lent outside the state borrow"
            );
            drop(data);
            state
                .borrow_mut()
                .searchmark = marks;
            assert_eq!(
                state
                    .borrow()
                    .searchmark
                    .as_deref(),
                Some([1; 4].as_slice())
            );
        }
    }

    #[test]
    fn copy_format_callbacks_do_not_resolve_a_missing_pane() {
        let core = crate::app::core::test_core();
        let mut tree = FormatTree::new_no_jobs(&core, None, crate::format::FormatQueueItem::None, 0, 0);
        assert_eq!(window_copy_cursor_hyperlink_cb(&mut tree), None);
        assert_eq!(window_copy_cursor_word_cb(&mut tree), None);
        assert_eq!(window_copy_cursor_line_cb(&mut tree), None);
        assert_eq!(window_copy_search_match_cb(&mut tree), None);
    }

    #[test]
    fn line_number_text_is_padded_without_heap_storage() {
        let mut text = LineNumberText::default();
        std::fmt::Write::write_fmt(&mut text, format_args!("{:>3} ", 12)).unwrap();
        assert_eq!(
            text.0
                .as_slice(),
            b" 12 "
        );
        assert!(
            !text
                .0
                .spilled()
        );
        text.0
            .clear();
        std::fmt::Write::write_fmt(&mut text, format_args!("{:>5} ", 12345)).unwrap();
        assert_eq!(
            text.0
                .as_slice(),
            b"12345 "
        );
        assert!(
            !text
                .0
                .spilled()
        );
    }

    fn render_state<'a>(backing: &'a Screen, search_marks: &'a [u8]) -> CopyRenderState<'a> {
        CopyRenderState {
            history_offset: 0,
            cursor_x: 0,
            cursor_y: 0,
            mark_x: 0,
            mark_y: 0,
            show_mark: false,
            search_marks,
            search_direction: 0,
            line_number_mode: CopyLineNumberMode::Default,
            line_number_width: 0,
            screen_width: backing
                .grid()
                .width,
        }
    }

    #[test]
    fn cell_styles_preserve_current_line_mark_and_search_precedence() {
        let (_core, state) = state::test_support::copy_state(6, 2);
        let mut render = render_state(&state.screen, &[1, 1, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0]);
        let styles = CopyLineStyle {
            position: Cell::default(),
            search_match: Cell {
                foreground: Colour::Palette(2),
                ..Cell::default()
            },
            current_search_match: Cell {
                foreground: Colour::Palette(3),
                ..Cell::default()
            },
            mark: Cell {
                foreground: Colour::Palette(4),
                background: Colour::Palette(5),
                ..Cell::default()
            },
            current_line: Cell {
                attributes: CellAttributes::BRIGHT,
                ..Cell::default()
            },
            line_number: Cell::default(),
            current_line_number: Cell::default(),
            position_text: None,
        };
        assert_eq!(
            render
                .styled_cell(
                    state
                        .screen
                        .grid(),
                    0,
                    0,
                    MODEKEY_VI,
                    &styles
                )
                .foreground,
            Colour::Palette(3)
        );
        assert_eq!(
            render
                .styled_cell(
                    state
                        .screen
                        .grid(),
                    3,
                    0,
                    MODEKEY_VI,
                    &styles
                )
                .foreground,
            Colour::Palette(2)
        );
        assert!(
            render
                .styled_cell(
                    state
                        .screen
                        .grid(),
                    2,
                    0,
                    MODEKEY_VI,
                    &styles
                )
                .attributes
                .contains(CellAttributes::BRIGHT)
        );
        render.show_mark = true;
        render.mark_x = 2;
        let marked = render.styled_cell(
            state
                .screen
                .grid(),
            2,
            0,
            MODEKEY_VI,
            &styles,
        );
        assert_eq!((marked.foreground, marked.background), (Colour::Palette(5), Colour::Palette(4)));
        assert_eq!(
            marked.attributes,
            styles
                .mark
                .attributes
        );
        render.cursor_x = 2;
        render.search_direction = 1;
        assert!(
            render.is_current_match(
                state
                    .screen
                    .grid(),
                0,
                0,
                MODEKEY_EMACS
            )
        );
        assert!(
            !render.is_current_match(
                state
                    .screen
                    .grid(),
                3,
                0,
                MODEKEY_EMACS
            )
        );
        assert!(
            !render.is_current_match(
                state
                    .screen
                    .grid(),
                0,
                0,
                MODEKEY_VI
            )
        );
    }

    #[test]
    fn selection_redraw_includes_the_next_row_only_for_words() {
        let grid = Grid::standalone(8, 4, 0);
        let mut state = CopyModeState::default();
        state
            .cursor_mut()
            .position_mut()
            .y = 2;
        assert_eq!(state.selection_redraw_rows(&grid, 0), (0, 3));
        state
            .selection_mut()
            .mode_mut()
            .unit = CopySelectionUnit::Word;
        assert_eq!(state.selection_redraw_rows(&grid, 0), (0, 4));
        state
            .cursor_mut()
            .position_mut()
            .y = 3;
        assert_eq!(state.selection_redraw_rows(&grid, 2), (2, 2));
    }

    #[test]
    fn render_line_numbers_preserve_absolute_relative_and_hybrid_rules() {
        let (_core, mut state) = state::test_support::copy_state(8, 14);
        {
            let grid = state
                .screen
                .grid_mut();
            grid.history_size = 10;
            grid.height = 4;
        }
        let mut render = CopyRenderState {
            history_offset: 3,
            cursor_x: 0,
            cursor_y: 2,
            mark_x: 0,
            mark_y: 0,
            show_mark: false,
            search_marks: &[],
            search_direction: 0,
            line_number_mode: CopyLineNumberMode::Default,
            line_number_width: 4,
            screen_width: 8,
        };
        let grid = state
            .screen
            .grid();
        assert_eq!(render.line_number(grid, 1), 2);
        render.line_number_mode = CopyLineNumberMode::Absolute;
        assert_eq!(render.line_number(grid, 1), 9);
        render.line_number_mode = CopyLineNumberMode::Relative;
        assert_eq!(render.line_number(grid, 1), 1);
        render.line_number_mode = CopyLineNumberMode::Hybrid;
        assert_eq!(render.line_number(grid, 2), 10);
        assert_eq!(render.line_number(grid, 3), 1);
        assert_eq!(render.content_width(), 4);
        assert_eq!(render.cursor_offset(4), 7);
        render.line_number_width = 9;
        assert_eq!(render.content_width(), 1);
    }
}
