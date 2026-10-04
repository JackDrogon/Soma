use super::*;
use crate::platform::posix_regex::PosixRegex;

/// Remembered search, incremental origin and visible match identities.
pub(super) struct CopySearch {
    kind: CopySearchOrJump,
    direction: SearchDirection,
    regex: bool,
    text: Option<BString>,
    marks: Option<Box<[u8]>>,
    count: Option<u32>,
    more: bool,
    all: bool,
    origin: Option<(Point, u32)>,
    generation: u8,
    timed_out: bool,
}

impl Default for CopySearch {
    fn default() -> Self {
        Self {
            kind: CopySearchOrJump::Off,
            direction: SearchDirection::Backward,
            regex: false,
            text: None,
            marks: None,
            count: Some(0),
            more: false,
            all: false,
            origin: Some((Point::default(), 0)),
            generation: 0,
            timed_out: false,
        }
    }
}

impl CopySearch {
    pub(super) fn new() -> Self {
        Self {
            origin: None,
            all: true,
            ..Self::default()
        }
    }

    pub(super) fn last_search(&self) -> Option<(&BStr, CopySearchOrJump, SearchDirection)> {
        Some((self.text()?, self.kind, self.direction))
    }

    pub(super) fn remember_search(
        &mut self,
        text: BString,
        kind: CopySearchOrJump,
        direction: SearchDirection,
        regex: bool,
    ) {
        self.text = Some(text);
        self.kind = kind;
        self.direction = direction;
        self.regex = regex;
    }

    pub(super) fn replace_text(&mut self, text: Option<BString>) {
        self.text = text;
    }

    pub(super) fn text(&self) -> Option<&BStr> {
        self.text
            .as_ref()
            .map(|text| text.as_bstr())
    }

    fn begin_search(&mut self, kind: CopySearchOrJump, regex: bool) -> bool {
        if self
            .text
            .is_none()
        {
            return false;
        }
        self.kind = kind;
        self.regex = regex;
        self.timed_out = false;
        true
    }

    pub(super) fn origin(&self) -> Option<(Point, u32)> {
        self.origin
    }
    pub(super) fn set_origin(&mut self, position: Point, offset: u32) {
        self.origin = Some((position, offset));
    }
    pub(super) fn clear_origin(&mut self) {
        self.origin = None;
    }
    pub(super) fn regex(&self) -> bool {
        self.regex
    }
    pub(super) fn direction(&self) -> SearchDirection {
        self.direction
    }
    pub(super) fn timed_out(&self) -> bool {
        self.timed_out
    }
    pub(super) fn has_marks(&self) -> bool {
        self.marks
            .is_some()
    }
    pub(super) fn marks(&self) -> &[u8] {
        self.marks
            .as_deref()
            .unwrap_or_default()
    }
    pub(super) fn mark_at(&self, index: usize) -> u8 {
        self.marks()[index]
    }
    pub(super) fn marks_cover(&self, range: std::ops::RangeInclusive<usize>) -> bool {
        let marks = self.marks();
        let mark = marks[*range.start()];
        marks[range]
            .iter()
            .all(|value| *value == mark)
    }
    pub(super) fn counts(&self) -> (Option<u32>, bool) {
        (self.count, self.more)
    }
    pub(super) fn rescan_regex(&self) -> Option<bool> {
        (self.has_marks() && !self.timed_out).then_some(self.regex)
    }

    // Pane output must end the state borrow before writing; the mark allocation is returned afterwards.
    pub(super) fn take_marks(&mut self) -> Option<Box<[u8]>> {
        self.marks
            .take()
    }
    pub(super) fn restore_marks(&mut self, marks: Option<Box<[u8]>>) {
        self.marks = marks;
    }
}

impl CopyModeState {
    fn prepare_incremental_search(&mut self, changed: bool, vi_mode: bool) -> CopyCommandAction {
        self.search_mut()
            .timed_out = false;
        let Some((position, offset)) = self
            .search()
            .origin()
        else {
            let position = self.position();
            let offset = self.history_offset();
            self.search_mut()
                .set_origin(position, offset);
            return CopyCommandAction::Move;
        };
        if !changed {
            return CopyCommandAction::Move;
        }
        self.cursor_mut()
            .restore_view(position, offset);
        let grid = self
            .backing()
            .grid();
        let row = self.visible_row(grid, position.y);
        let column = self.cursor_limit(grid, row, false, vi_mode);
        self.cursor_mut()
            .position_mut()
            .x = column;
        CopyCommandAction::Redraw
    }
}

// These handlers share one search lifecycle; table entries differ only in their direction and text policy.
fn run_search_command(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext,
    direction: SearchDirection,
    regex: bool,
) -> CopyCommandAction {
    let repetitions = context.prefix();
    if !command.expand_search_string(context) {
        return CopyCommandAction::Move;
    }
    let kind = if direction == SearchDirection::Forward {
        CopySearchOrJump::SearchDown
    } else {
        CopySearchOrJump::SearchUp
    };
    let ready = command
        .state
        .borrow_mut()
        .search_mut()
        .begin_search(kind, regex);
    if ready {
        for _ in 0..repetitions {
            window_copy_search_ctx(context, direction, regex);
        }
    }
    CopyCommandAction::Move
}

fn repeat_last_search(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext,
    reverse: bool,
) -> CopyCommandAction {
    let repetitions = context.prefix();
    let (direction, regex) = {
        let state = command
            .state
            .borrow();
        let search = state.search();
        let direction = match (search.last_search(), reverse) {
            (Some((_, CopySearchOrJump::SearchUp, _)), false)
            | (Some((_, CopySearchOrJump::SearchDown, _)), true) => SearchDirection::Backward,
            (Some((_, CopySearchOrJump::SearchDown, _)), false)
            | (Some((_, CopySearchOrJump::SearchUp, _)), true) => SearchDirection::Forward,
            _ => return CopyCommandAction::Move,
        };
        (direction, search.regex())
    };
    for _ in 0..repetitions {
        window_copy_search_ctx(context, direction, regex);
    }
    CopyCommandAction::Move
}

fn run_incremental_search(
    context: &mut ModeCtx<'_>,
    command: &CopyCommandContext,
    direction: SearchDirection,
) -> CopyCommandAction {
    let argument = command
        .wargs
        .string(0)
        .expect("incremental search has one argument");
    let (prefix, text) = match argument.split_first() {
        Some((&prefix, text)) => (prefix, text),
        None => (0, b"".as_slice()),
    };
    let name = if direction == SearchDirection::Forward {
        "window_copy_cmd_search_forward_incremental"
    } else {
        "window_copy_cmd_search_backward_incremental"
    };
    crate::log_debug!("{name}: {}", LogBytes(argument));
    let vi_mode =
        ModeKeys::from(option_number(context.core(), context.window_owner(), b"mode-keys")) == ModeKeys::Vi;
    let action = {
        let mut state = command
            .state
            .borrow_mut();
        let changed = state
            .search()
            .text()
            .is_some_and(|previous| previous != text);
        state.prepare_incremental_search(changed, vi_mode)
    };
    if text.is_empty() {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::Redraw;
    }
    let direction = match prefix {
        b'=' => direction,
        b'+' => SearchDirection::Forward,
        b'-' => SearchDirection::Backward,
        _ => return action,
    };
    {
        let mut state = command
            .state
            .borrow_mut();
        let previous_direction = state
            .search()
            .direction();
        let kind = if direction == SearchDirection::Forward {
            CopySearchOrJump::SearchDown
        } else {
            CopySearchOrJump::SearchUp
        };
        state
            .search_mut()
            .remember_search(BString::from(c_string_bytes(text)), kind, previous_direction, false);
    }
    if !window_copy_search_ctx(context, direction, false) {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::Redraw;
    }
    action
}

pub(super) fn window_copy_cmd_search_again(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    repeat_last_search(context, command, false)
}
pub(super) fn window_copy_cmd_search_reverse(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    repeat_last_search(context, command, true)
}
pub(super) fn window_copy_cmd_search_backward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Backward, true)
}
pub(super) fn window_copy_cmd_search_backward_text(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Backward, false)
}
pub(super) fn window_copy_cmd_search_forward(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Forward, true)
}
pub(super) fn window_copy_cmd_search_forward_text(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    run_search_command(context, command, SearchDirection::Forward, false)
}
pub(super) fn window_copy_cmd_search_backward_incremental(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    run_incremental_search(context, command, SearchDirection::Backward)
}
pub(super) fn window_copy_cmd_search_forward_incremental(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    run_incremental_search(context, command, SearchDirection::Forward)
}

pub(super) fn window_copy_characters_match(
    character: &Utf8Char,
    search: &Utf8Char,
    case_insensitive: bool,
) -> bool {
    if character.len() != search.len() || character.width() != search.width() {
        return false;
    }
    if case_insensitive && character.len() == 1 {
        return character
            .first_byte()
            .to_ascii_lowercase()
            == search.first_byte();
    }
    character.as_bytes() == search.as_bytes()
}

fn previous_search_cell(grid: &Grid, mut position: Point, wrap: bool) -> Point {
    if position.x == 0 {
        if position.y == 0 {
            if wrap {
                position.x = grid.width() - 1;
                // Trimming blank backing rows can leave an empty grid.
                position.y = (grid.history_size() + grid.height()).wrapping_sub(1);
            }
            return position;
        }
        position.x = grid.width() - 1;
        position.y -= 1;
    } else {
        position.x -= 1;
    }
    position
}
fn next_search_cell(grid: &Grid, mut position: Point, wrap: bool) -> Point {
    if position.x == grid.width() - 1 {
        // Trimming blank backing rows can leave an empty grid.
        if position.y == (grid.history_size() + grid.height()).wrapping_sub(1) {
            if wrap {
                position = Point::default();
            }
            return position;
        }
        position.x = 0;
        position.y += 1;
    } else {
        position.x += 1;
    }
    position
}
fn window_copy_is_lowercase(text: &[u8]) -> bool {
    !text
        .iter()
        .any(u8::is_ascii_uppercase)
}

struct CopySearchPattern<'a> {
    grid: &'a Grid,
    case_insensitive: bool,
    regex: Option<PosixRegex>,
}

impl<'a> CopySearchPattern<'a> {
    fn new(grid: &'a Grid, text: &[u8], use_regex: bool) -> Option<Self> {
        let case_insensitive = window_copy_is_lowercase(text);
        if !use_regex {
            return Some(Self {
                grid,
                case_insensitive,
                regex: None,
            });
        }
        let pattern = GridText::new(grid).stringify(0, 0..grid.width());
        let regex = PosixRegex::new(pattern.to_bytes(), case_insensitive)?;
        Some(Self {
            grid,
            case_insensitive,
            regex: Some(regex),
        })
    }

    fn find(
        &mut self,
        grid: &Grid,
        row: u32,
        columns: std::ops::Range<u32>,
        reverse: bool,
    ) -> Option<(u32, u32)> {
        let Some(regex) = &mut self.regex else {
            return GridText::new(grid)
                .find_copy_text(self.grid, row, columns, self.case_insensitive, reverse)
                .map(|column| {
                    (
                        column,
                        self.grid
                            .width(),
                    )
                });
        };
        GridText::new(grid).find_regex(regex, row, columns, reverse)
    }

    fn jump(
        &mut self,
        grid: &Grid,
        (mut column, first_row): (u32, u32),
        last_row: u32,
        forward: bool,
        wrap: bool,
    ) -> Option<(u32, u32)> {
        if forward {
            for row in first_row..=last_row {
                if let Some((column, _)) = self.find(grid, row, column..grid.width(), false) {
                    return Some((column, row));
                }
                column = 0;
            }
        } else {
            let mut next_row = first_row + 1;
            while last_row < next_row {
                if let Some((mut column, width)) = self.find(grid, next_row - 1, 0..column + 1, true) {
                    if let Some(regex) = &mut self.regex {
                        (column, next_row) =
                            GridText::new(grid).backward_regex_overlap(regex, column, width, next_row, last_row);
                    }
                    return Some((column, next_row - 1));
                }
                column = grid.width() - 1;
                next_row -= 1;
            }
        }
        if !wrap {
            return None;
        }
        let start = if forward {
            (0, 0)
        } else {
            // An empty trimmed backing grid has no final row.
            (grid.width() - 1, (grid.history_size() + grid.height()).wrapping_sub(1))
        };
        self.jump(grid, start, first_row, forward, false)
    }
}

pub(super) fn window_copy_search_ctx(
    context: &mut ModeCtx<'_>,
    direction: SearchDirection,
    regex: bool,
) -> bool {
    let core = context.core();
    let state = context.state::<CopyModeState>();
    let search = {
        let data = state.borrow();
        data.search()
            .text()
            .expect("search text initialized")
            .to_owned()
    };
    let regex = regex
        && search
            .iter()
            .any(|byte| b"^$*+()?[].\\".contains(byte));
    let forward = direction == SearchDirection::Forward;

    let same_search = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("search pane is registered");
        pane.search() == (Some(search.as_bstr()), regex)
    });
    let visible_only = {
        let mut data = state.borrow_mut();
        let search = data.search_mut();
        search.direction = direction;
        if search.timed_out() {
            return false;
        }
        let visible_only = !search.all && same_search;
        if !visible_only {
            search.all = false;
        }
        if !visible_only && search.has_marks() {
            search.clear_search_marks();
        }
        visible_only
    };
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(context.pane_key())
            .expect("search pane is registered");
        if pane.search() != (Some(search.as_bstr()), regex) {
            pane.set_search(Some(search.clone()), regex);
        }
    });

    let search_width = screen_write_strlen(core.utf8(), |out| out.bytes(&search)) as u32;
    if search_width == 0 {
        return false;
    }
    let mut search_screen = Screen::default();
    search_screen.init(core, search_width, 1, 0);
    let mut writer = ScreenWriter::start(core, &mut search_screen);
    writer.nputs_bytes(-1, &GRID_DEFAULT_CELL, &search);
    writer.finish();
    drop(writer);

    let owner = context.window_owner();
    let wrap_search = option_number(core, owner, b"wrap-search") != 0;
    let mode_keys = ModeKeys::from(option_number(core, owner, b"mode-keys"));
    let Some(mut pattern) = CopySearchPattern::new(search_screen.grid(), &search, regex) else {
        window_copy_redraw_screen_ctx(context);
        return false;
    };
    let (end_line, target) = {
        let data = state.borrow();
        let backing = data.backing();
        let grid = backing.grid();
        let mut column = data
            .position()
            .x;
        let mut row = grid.history_size() - data.history_offset()
            + data
                .position()
                .y;
        let end_line = if forward {
            if mode_keys == ModeKeys::Vi {
                if !data
                    .search()
                    .has_marks()
                {
                    let position = next_search_cell(
                        grid,
                        Point {
                            x: column,
                            y: row,
                        },
                        wrap_search,
                    );
                    (column, row) = (position.x, position.y);
                } else {
                    data.search()
                        .move_after_search_mark(grid, data.history_offset(), &mut column, &mut row, wrap_search);
                }
            }
            (grid.history_size() + grid.height()).wrapping_sub(1)
        } else {
            let position = previous_search_cell(
                grid,
                Point {
                    x: column,
                    y: row,
                },
                wrap_search,
            );
            (column, row) = (position.x, position.y);
            0
        };
        let target = pattern.jump(grid, (column, row), end_line, forward, wrap_search);
        (end_line, target)
    };
    let Some((found_column, found_row)) = target else {
        window_copy_redraw_screen_ctx(context);
        return false;
    };
    window_copy_scroll_to_ctx(context, found_column, found_row, 1);
    if !window_copy_mode_is_current(context) {
        return true;
    }
    {
        let mut data = state.borrow_mut();
        data.scan_backing_search_marks(&mut pattern, visible_only);
    }
    if !window_copy_mode_is_current(context) {
        return true;
    }

    let overlap_target = {
        let data = state.borrow();
        let backing = data.backing();
        let grid = backing.grid();
        let search = data.search();
        let position = data.position();
        let offset = data.history_offset();
        let mut column = position.x;
        let mut row = grid.history_size() - offset + position.y;
        let current_mark = CopySearch::mark_index(grid, offset, column, row);
        let overlapping = match current_mark {
            Some(index) if forward && index > 0 && search.has_marks() => {
                search.marks_cover(index as usize - 1..=index as usize)
            }
            _ => false,
        };
        if overlapping {
            search.move_after_search_mark(grid, offset, &mut column, &mut row, wrap_search);
            pattern.jump(grid, (column, row), end_line, forward, wrap_search)
        } else {
            None
        }
    };
    if let Some((overlap_column, overlap_row)) = overlap_target {
        window_copy_scroll_to_ctx(context, overlap_column, overlap_row, 1);
        if !window_copy_mode_is_current(context) {
            return true;
        }
    }

    {
        let mut data = state.borrow_mut();
        let mut column = data
            .position()
            .x;
        let first_row = data
            .backing()
            .grid()
            .history_size()
            - data.history_offset();
        let mut row = first_row
            + data
                .position()
                .y;
        if forward && mode_keys == ModeKeys::Emacs {
            data.search()
                .move_after_search_mark(
                    data.backing()
                        .grid(),
                    data.history_offset(),
                    &mut column,
                    &mut row,
                    wrap_search,
                );
            data.cursor_mut()
                .position_mut()
                .x = column;
            // An overlapping mark can move the result above the scrolled view.
            data.cursor_mut()
                .position_mut()
                .y = row.wrapping_sub(first_row);
        } else if !forward
            && let Some(start) = CopySearch::mark_index(
                data.backing()
                    .grid(),
                data.history_offset(),
                column,
                row,
            )
        {
            while let Some(index) = CopySearch::mark_index(
                data.backing()
                    .grid(),
                data.history_offset(),
                column,
                row,
            ) {
                if !data
                    .search()
                    .has_marks()
                    || data
                        .search()
                        .mark_at(index as usize)
                        != data
                            .search()
                            .mark_at(start as usize)
                {
                    break;
                }
                data.cursor_mut()
                    .position_mut()
                    .x = column;
                // Reverse mark traversal can move the result above the scrolled view.
                data.cursor_mut()
                    .position_mut()
                    .y = row.wrapping_sub(first_row);
                if index == 0 {
                    break;
                }
                let position = previous_search_cell(
                    data.backing()
                        .grid(),
                    Point {
                        x: column,
                        y: row,
                    },
                    false,
                );
                (column, row) = (position.x, position.y);
            }
        }
    }
    window_copy_redraw_screen_ctx(context);
    true
}
pub(super) fn window_copy_clip_width(width: u32, start: u32, columns: u32, rows: u32) -> u32 {
    width.min(columns * rows - start)
}
pub(super) fn window_copy_search_marks_ctx(
    context: &mut ModeCtx<'_>,
    search_screen: Option<&Screen>,
    regex: bool,
    visible_only: bool,
) -> bool {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let text = data
        .search()
        .text()
        .expect("search text initialized");
    let mut owned_search_screen = Screen::default();
    let search_screen = if let Some(search_screen) = search_screen {
        search_screen
    } else {
        let width = screen_write_strlen(
            context
                .core()
                .utf8(),
            |out| out.bytes(text),
        ) as u32;
        owned_search_screen.init(context.core(), width, 1, 0);
        let mut writer = ScreenWriter::start(context.core(), &mut owned_search_screen);
        writer.nputs_bytes(-1, &GRID_DEFAULT_CELL, text);
        writer.finish();
        drop(writer);
        &owned_search_screen
    };
    let pattern = CopySearchPattern::new(search_screen.grid(), text, regex);
    drop(data);
    let mut data = state.borrow_mut();
    let Some(mut pattern) = pattern else {
        data.search_mut()
            .release_search_marks();
        return false;
    };
    data.scan_backing_search_marks(&mut pattern, visible_only);
    true
}
pub(super) fn window_copy_clear_marks_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .search_mut()
        .clear_search_marks();
}

impl CopyModeState {
    fn scan_backing_search_marks(&mut self, pattern: &mut CopySearchPattern<'_>, visible_only: bool) {
        let offset = self.history_offset();
        let (backing, search) = self.search_parts();
        search.scan_search_marks(backing.grid(), pattern, visible_only, offset);
    }
}

impl CopySearch {
    pub(super) fn release_search_marks(&mut self) {
        self.marks = None;
    }

    pub(super) fn clear_search_marks(&mut self) {
        self.count = None;
        self.more = false;
        self.release_search_marks();
    }

    fn reset_search_marks(&mut self, grid: &Grid) {
        let cells = (grid.width() * grid.height()) as usize;
        // Resizing clears the marks first; repeated scans reuse this visible-cell allocation.
        let marks = self
            .marks
            .get_or_insert_with(|| vec![0; cells].into_boxed_slice());
        marks.fill(0);
        self.generation = 1;
    }

    fn set_search_count(&mut self, matches: u32, partial: bool) {
        self.count = match (partial, matches) {
            (false, _) => Some(matches),
            (true, 1001..) => Some(1000),
            (true, 101..) => Some(100),
            (true, 11..) => Some(10),
            (true, _) => None,
        };
        self.more = partial;
    }

    fn scan_search_marks(
        &mut self,
        grid: &Grid,
        pattern: &mut CopySearchPattern<'_>,
        visible_only: bool,
        offset: u32,
    ) {
        let started = get_timer();
        let regex = pattern
            .regex
            .is_some();
        let (mut first_row, mut end_row, mut deadline) = if visible_only {
            let (first, end) = Self::visible_lines(grid, offset);
            (first, end, None)
        } else {
            (
                0,
                grid.history_size() + grid.height(),
                Some(Duration::from_micros(get_timer()) + WINDOW_COPY_SEARCH_ALL_TIMEOUT),
            )
        };
        let mut matches = 0;
        let mut partial = false;
        loop {
            self.reset_search_marks(grid);
            for row in first_row..end_row {
                let mut next_column = 0;
                while let Some((column, mut width)) = pattern.find(grid, row, next_column..grid.width(), false) {
                    if regex {
                        let cell = if column == 0 && width == 0 {
                            GRID_DEFAULT_CELL
                        } else {
                            grid.cell(column + width - 1, row)
                        };
                        let character_width = cell
                            .character
                            .width();
                        if character_width > 2 {
                            width += u32::from(character_width - 1);
                        }
                    }
                    matches += 1;
                    next_column = column + self.mark_search_match(grid, offset, column, row, width, regex);
                }
                let now = get_timer();
                // A backwards realtime fallback jump expires the search deadline, like C.
                if Duration::from_micros(now.wrapping_sub(started)) > WINDOW_COPY_SEARCH_TIMEOUT {
                    self.timed_out = true;
                    break;
                }
                if deadline.is_some_and(|deadline| Duration::from_micros(now) > deadline) {
                    partial = true;
                    break;
                }
            }
            if self.timed_out {
                self.clear_search_marks();
                return;
            }
            if partial && deadline.is_some() {
                (first_row, end_row) = Self::visible_lines(grid, offset);
                deadline = None;
                continue;
            }
            if !visible_only {
                self.set_search_count(matches, partial);
            }
            return;
        }
    }

    fn visible_lines(grid: &Grid, offset: u32) -> (u32, u32) {
        let first = grid.history_size() - offset;
        let mut start = first;
        while start > 0
            && grid
                .line(start - 1)
                .flags()
                .contains(LineFlags::WRAPPED)
        {
            start -= 1;
        }
        (start, first + grid.height())
    }

    pub(super) fn mark_index(grid: &Grid, offset: u32, x: u32, y: u32) -> Option<u32> {
        let first = grid.history_size() - offset;
        if y < first || grid.height() == 0 || y - first >= grid.height() {
            return None;
        }
        Some((y - first) * grid.width() + x)
    }

    fn move_after_search_mark(&self, grid: &Grid, offset: u32, x: &mut u32, y: &mut u32, wrap: bool) {
        let Some(start) = Self::mark_index(grid, offset, *x, *y) else {
            return;
        };
        let mark = self.mark_at(start as usize);
        if mark == 0 {
            return;
        }
        while let Some(index) = Self::mark_index(grid, offset, *x, *y) {
            if self.mark_at(index as usize) != mark {
                break;
            }
            if !wrap && *x == grid.width() - 1 && *y == grid.history_size() + grid.height() - 1 {
                break;
            }
            let position = next_search_cell(
                grid,
                Point {
                    x: *x,
                    y: *y,
                },
                wrap,
            );
            (*x, *y) = (position.x, position.y);
        }
    }

    fn mark_search_match(&mut self, grid: &Grid, offset: u32, x: u32, y: u32, width: u32, regex: bool) -> u32 {
        let Some(start) = Self::mark_index(grid, offset, x, y) else {
            return width;
        };
        let mut marked_width = window_copy_clip_width(width, start, grid.width(), grid.height());
        let mut index = start;
        let marks = self
            .marks
            .as_deref_mut()
            .expect("search marks initialized");
        while index < start + marked_width {
            if !regex {
                let cell = grid.cell(x + index - start, y);
                if cell
                    .flags
                    .contains(CellFlags::TAB)
                {
                    marked_width += u32::from(
                        cell.character
                            .width()
                            - 1,
                    );
                }
                marked_width = window_copy_clip_width(marked_width, start, grid.width(), grid.height());
            }
            if marks[index as usize] == 0 {
                marks[index as usize] = self.generation;
            }
            index += 1;
        }
        self.generation = if self.generation == u8::MAX {
            1
        } else {
            self.generation + 1
        };
        marked_width
    }

    pub(super) fn match_at_cursor(&self, grid: &Grid, position: Point, offset: u32) -> Option<BString> {
        let marks = self
            .marks
            .as_deref()?;
        let row = grid.history_size() - offset + position.y;
        let mut at = Self::mark_index(grid, offset, position.x, row)? as usize;
        if marks[at] == 0 {
            at = at.checked_sub(1)?;
            if marks[at] == 0 {
                return None;
            }
        }

        let mark = marks[at];
        let mut start = at;
        let mut end = at;
        while start > 0 && marks[start - 1] == mark {
            start -= 1;
        }
        while end + 1 < marks.len() && marks[end + 1] == mark {
            end += 1;
        }
        let mut bytes = Vec::new();
        for index in start..=end {
            let row = index as u32 / grid.width();
            let column = index as u32 % grid.width();
            let cell = grid.cell(column, grid.history_size() - offset + row);
            if cell
                .flags
                .contains(CellFlags::TAB)
            {
                bytes.push(b'\t');
            } else if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                bytes.extend_from_slice(
                    cell.character
                        .as_bytes(),
                );
            }
        }
        if bytes.is_empty() { None } else { Some(bytes.into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::grid::test_support::standalone_grid;

    use grid_text::test_support::text_grid;

    mod construction {
        use super::*;

        /// Both constructors start without a remembered search, matches or timeout.
        fn assert_empty_search(search: &CopySearch) {
            assert_eq!(search.kind, CopySearchOrJump::Off);
            assert!(!search.regex);
            assert!(
                search
                    .text
                    .is_none()
            );
            assert_eq!(search.direction, SearchDirection::Backward);
            assert!(
                search
                    .marks
                    .is_none()
            );
            assert_eq!(search.counts(), (Some(0), false));
            assert!(!search.timed_out);
            assert_eq!(search.generation, 0);
        }

        /// Given no mode initializer, when defaulted, then the origin and scan policy retain their zero values.
        #[test]
        fn default_keeps_zero_origin_and_visible_scan_policy() {
            // Given / When
            let search = CopySearch::default();

            // Then
            assert_empty_search(&search);
            assert_eq!(search.origin(), Some((Point::default(), 0)));
            assert!(!search.all);
        }

        /// Given mode initialization, when constructed, then the first scan includes history and has no origin.
        #[test]
        fn initialized_search_scans_all_rows_without_an_incremental_origin() {
            // Given / When
            let search = CopySearch::new();

            // Then
            assert_empty_search(&search);
            assert_eq!(search.origin(), None);
            assert!(search.all);
        }
    }

    mod search_steps {
        use super::*;

        /// Given history and visible rows, when stepping across an edge, then wrapping alone crosses the grid ends.
        #[test]
        fn steps_preserve_row_edges_and_optional_wrap() {
            // Given
            let mut grid = standalone_grid(4, 3, 0);
            grid.set_history_size(1);
            grid.set_height(2);
            for (forward, wrap, start, expected) in [
                (false, false, (0, 0), (0, 0)),
                (false, true, (0, 0), (3, 2)),
                (false, false, (0, 1), (3, 0)),
                (false, false, (2, 1), (1, 1)),
                (true, false, (3, 2), (3, 2)),
                (true, true, (3, 2), (0, 0)),
                (true, false, (3, 0), (0, 1)),
                (true, false, (1, 1), (2, 1)),
            ] {
                let position = Point {
                    x: start.0,
                    y: start.1,
                };
                // When
                let position = if forward {
                    next_search_cell(&grid, position, wrap)
                } else {
                    previous_search_cell(&grid, position, wrap)
                };
                // Then
                assert_eq!(
                    (position.x, position.y),
                    expected,
                    "forward={forward}, wrap={wrap}, start={start:?}"
                );
            }
        }

        /// Given repeated text across history, when jumping in either direction, then the grid edges bound the search.
        #[test]
        fn jumps_wrap_only_when_requested() {
            // Given
            let grid = text_grid(4, b"abxxxxxxabxx");
            let search = text_grid(2, b"ab");
            let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
            // When / Then
            assert_eq!(pattern.jump(&grid, (2, 2), 2, true, false), None);
            assert_eq!(pattern.jump(&grid, (2, 2), 2, true, true), Some((0, 0)));
            assert_eq!(pattern.jump(&grid, (0, 0), 0, false, false), Some((0, 0)));
            assert_eq!(pattern.jump(&grid, (3, 1), 0, false, false), Some((0, 0)));
        }
    }

    mod search_state {
        use super::*;

        /// Given matches above and inside a scrolled view, when scanning all rows, then only visible cells
        /// carry marks while the count still includes history.
        #[test]
        fn history_matches_count_without_highlighting_offscreen_cells() {
            // Given
            let mut grid = text_grid(4, b"abxxabxxabxx");
            grid.set_history_size(1);
            grid.set_height(2);
            let search = text_grid(2, b"ab");
            let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
            let mut state = CopySearch::default();

            // When
            state.scan_search_marks(&grid, &mut pattern, false, 0);

            // Then
            assert_eq!(state.counts(), (Some(3), false));
            assert_eq!(
                state
                    .marks
                    .as_deref(),
                Some([1, 1, 0, 0, 2, 2, 0, 0].as_slice())
            );
        }

        /// Given more than 255 matches, when assigning mark identities, then generation wraps to one,
        /// never to the unmarked identity zero.
        #[test]
        fn mark_generation_wraps_without_losing_a_match() {
            // Given
            let grid = text_grid(300, &[b'a'; 300]);
            let search = text_grid(1, b"a");
            let mut pattern = CopySearchPattern::new(&search, b"a", false).unwrap();
            let mut state = CopySearch::default();

            // When
            state.scan_search_marks(&grid, &mut pattern, false, 0);

            // Then
            let marks = state
                .marks
                .as_deref()
                .unwrap();
            assert_eq!(state.count, Some(300));
            assert_eq!((marks[254], marks[255], state.generation), (255, 1, 46));
            assert!(
                marks
                    .iter()
                    .all(|mark| *mark != 0),
                "all matches must stay highlighted"
            );
        }

        /// Given a remembered raw-byte search and marks, when clearing marks, then the search and its
        /// origin remain available for repeat and incremental commands.
        #[test]
        fn clearing_marks_preserves_repeat_search_and_origin() {
            // Given
            let mut state = CopySearch::default();
            state.remember_search(
                BString::from(b"a\xff".as_slice()),
                CopySearchOrJump::SearchDown,
                SearchDirection::Forward,
                true,
            );
            state.set_origin(
                Point {
                    x: 3,
                    y: 4,
                },
                5,
            );
            state.restore_marks(Some(vec![1, 1].into_boxed_slice()));
            (state.count, state.more) = (Some(1), true);

            // When
            state.clear_search_marks();

            // Then
            assert!(!state.has_marks());
            assert_eq!(state.counts(), (None, false));
            assert_eq!(state.text(), Some(b"a\xff".as_bstr()));
            assert_eq!(
                state
                    .last_search()
                    .map(|(_, kind, _)| kind),
                Some(CopySearchOrJump::SearchDown)
            );
            assert_eq!((state.direction(), state.regex()), (SearchDirection::Forward, true));
            assert_eq!(
                state.origin(),
                Some((
                    Point {
                        x: 3,
                        y: 4
                    },
                    5
                ))
            );
        }
    }

    mod regex_boundaries {
        use super::*;

        /// Given a suffix starting inside a row, when searching, then NOTBOL suppresses only anchored branches.
        #[test]
        fn suffix_search_keeps_unanchored_first_byte_and_end_anchor() {
            // Given
            let grid = text_grid(4, b"xaab");
            for (bytes, expected, reverse_expected) in [
                (b"^a".as_slice(), None, None),
                (b"^a|a", Some((1, 1)), Some((1, 1))),
                (b"b$", Some((3, 1)), None),
            ] {
                let search = text_grid(bytes.len() as u32, bytes);
                let mut pattern = CopySearchPattern::new(&search, bytes, true).unwrap();
                // When / Then
                assert_eq!(pattern.find(&grid, 0, 1..4, false), expected, "{bytes:?}");
                assert_eq!(pattern.find(&grid, 0, 1..2, true), reverse_expected, "{bytes:?}");
            }
        }

        /// Given repeated matches, when searching backwards, then the last permitted match wins.
        #[test]
        fn reverse_search_preserves_column_limits_and_empty_match_rejection() {
            // Given
            let grid = text_grid(8, b"ab ab ab");
            let search = text_grid(3, b"ab+");
            let mut pattern = CopySearchPattern::new(&search, b"ab+", true).unwrap();

            // When / Then
            assert_eq!(pattern.find(&grid, 0, 0..8, true), Some((6, 2)));
            assert_eq!(pattern.find(&grid, 0, 0..6, true), Some((3, 2)));
            assert_eq!(pattern.find(&grid, 0, 1..8, false), Some((3, 2)));
            let empty_search = text_grid(2, b"z*");
            let mut empty = CopySearchPattern::new(&empty_search, b"z*", true).unwrap();
            assert_eq!(empty.find(&grid, 0, 0..8, false), None);
        }

        /// Given a wrapped word, when a regex spans two rows, then its start belongs to the first row.
        #[test]
        fn wrapped_regex_reports_cell_width_in_both_directions() {
            // Given
            let mut grid = text_grid(3, b"xxabxx");
            grid.line_mut(0)
                .insert_flags(LineFlags::WRAPPED);
            let search = text_grid(3, b"ab+");
            let mut pattern = CopySearchPattern::new(&search, b"ab+", true).unwrap();

            // When / Then
            assert_eq!(pattern.find(&grid, 0, 0..3, false), Some((2, 2)));
            assert_eq!(pattern.find(&grid, 0, 0..3, true), Some((2, 2)));
            assert_eq!(pattern.jump(&grid, (2, 1), 0, false, false), Some((2, 0)));
        }
    }

    #[test]
    fn search_pattern_wraps_in_both_directions_and_releases_compiled_regex() {
        let grid = text_grid(6, b"abxaba");
        let search = text_grid(2, b"ab");
        let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
        assert_eq!(pattern.jump(&grid, (4, 0), 0, true, false), None);
        assert_eq!(pattern.jump(&grid, (4, 0), 0, true, true), Some((0, 0)));
        assert_eq!(pattern.jump(&grid, (0, 0), 0, false, true), Some((0, 0)));
        let regex_grid = text_grid(2, b"a+");
        let mut regex = CopySearchPattern::new(&regex_grid, b"a+", true).unwrap();
        assert_eq!(regex.find(&text_grid(6, b"aaa bb"), 0, 0..6, false), Some((0, 3)));
        assert!(CopySearchPattern::new(&text_grid(1, b"["), b"[", true).is_none());
    }

    /// Given repeated literal matches, when rescanning the visible rows, then counts and allocation stay intact.
    #[test]
    fn marks_scanning_keeps_counts_and_reuses_visible_storage() {
        // Given
        let grid = text_grid(8, b"ab ab ab");
        let search = text_grid(2, b"ab");
        let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
        let mut state = CopySearch::default();
        // When / Then
        state.scan_search_marks(&grid, &mut pattern, false, 0);
        assert_eq!((state.count, state.more, state.generation), (Some(3), false, 4));
        assert_eq!(
            state
                .match_at_cursor(&grid, Point::default(), 0)
                .as_deref()
                .map(Vec::as_slice),
            Some(b"ab".as_slice())
        );
        let allocation = state
            .marks
            .as_deref()
            .unwrap()
            .as_ptr();
        state.scan_search_marks(&grid, &mut pattern, true, 0);
        assert_eq!(
            state
                .marks
                .as_deref()
                .unwrap()
                .as_ptr(),
            allocation
        );
        assert_eq!((state.count, state.more, state.generation), (Some(3), false, 4));
        state.clear_search_marks();
        assert!(
            state
                .marks
                .is_none()
        );
        assert_eq!(state.counts(), (None, false));
    }

    /// Given a partial search, when reporting its count, then thresholds are strictly greater than each bound.
    #[test]
    fn partial_search_counts_preserve_strict_thresholds() {
        // Given
        let mut state = CopySearch::default();
        for (matches, expected) in [
            (10, None),
            (11, Some(10)),
            (100, Some(10)),
            (101, Some(100)),
            (1000, Some(100)),
            (1001, Some(1000)),
        ] {
            // When / Then
            state.set_search_count(matches, true);
            assert_eq!(state.counts(), (expected, true));
        }
        state.set_search_count(42, false);
        assert_eq!(state.counts(), (Some(42), false));
    }

    #[test]
    fn incremental_search_restores_origin_only_when_text_changes() {
        let mut grid = standalone_grid(4, 6, 0);
        grid.set_history_size(2);
        grid.set_height(4);
        grid.set_cell(
            0,
            1,
            &Cell {
                character: Utf8Char::from_byte(b'x'),
                ..Cell::default()
            },
        );
        let (_core, mut state) = state::test_support::backed_state(&grid);
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 3,
                    y: 1,
                },
                2,
            );
        state
            .search_mut()
            .clear_origin();
        state
            .search_mut()
            .timed_out = true;
        assert_eq!(state.prepare_incremental_search(false, false), CopyCommandAction::Move);
        assert_eq!(
            state
                .search()
                .origin(),
            Some((
                Point {
                    x: 3,
                    y: 1
                },
                2
            ))
        );
        assert!(
            !state
                .search()
                .timed_out()
        );
        state
            .cursor_mut()
            .restore_view(
                Point {
                    x: 2,
                    y: 3,
                },
                0,
            );
        assert_eq!(state.prepare_incremental_search(false, true), CopyCommandAction::Move);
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
            (2, 3, 0)
        );
        assert_eq!(state.prepare_incremental_search(true, true), CopyCommandAction::Redraw);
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
            (0, 1, 2)
        );
        assert_eq!(state.prepare_incremental_search(true, false), CopyCommandAction::Redraw);
        assert_eq!(
            state
                .cursor()
                .position()
                .x,
            1
        );
    }

    #[test]
    fn search_mark_width_stops_at_view_boundary() {
        assert_eq!(window_copy_clip_width(4, 6, 4, 2), 2);
        assert_eq!(window_copy_clip_width(2, 4, 4, 2), 2);
    }

    #[test]
    fn search_character_comparison_preserves_raw_bytes() {
        let maximum = [0x80; Utf8Char::CAPACITY];
        for character in [
            Utf8Char::EMPTY,
            Utf8Char::from_byte(0),
            Utf8Char::from_parts(&[0xff], 1),
            Utf8Char::from_parts(&maximum, 1),
        ] {
            assert!(window_copy_characters_match(&character, &character, false));
        }
        assert!(!window_copy_characters_match(
            &Utf8Char::from_parts(&[0xff], 1),
            &Utf8Char::from_parts(&[0xfe], 1),
            false,
        ));
    }
}
