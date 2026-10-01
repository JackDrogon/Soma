use super::*;
use crate::platform::libc_bindings::{REG_EXTENDED, REG_ICASE};
use crate::platform::posix_regex::PosixRegex;

impl CopyModeState {
    fn prepare_incremental_search(&mut self, changed: bool, vi_mode: bool) -> CopyCommandAction {
        self.timeout = 0;
        if self.searchx == -1 || self.searchy == -1 {
            self.searchx = self
                .position()
                .x as i32;
            self.searchy = self
                .position()
                .y as i32;
            self.searcho = self.history_offset() as i32;
            return CopyCommandAction::Move;
        }
        if !changed {
            return CopyCommandAction::Move;
        }
        self.cursor_mut()
            .position_mut()
            .x = self.searchx as u32;
        self.cursor_mut()
            .position_mut()
            .y = self.searchy as u32;
        self.scroll_to_offset(self.searcho as u32);
        self.cursor_mut()
            .position_mut()
            .x = self.cursor_limit(
            self.backing
                .grid(),
            self.visible_row(
                self.backing
                    .grid(),
                self.position()
                    .y,
            ),
            false,
            vi_mode,
        );
        CopyCommandAction::Redraw
    }
}

pub(super) fn window_copy_cmd_search_again(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repetitions = context.prefix();
    let (search_type, search_regex) = {
        let state = command
            .state
            .borrow();
        (state.searchtype, state.searchregex)
    };
    if search_type == CopySearchOrJump::SearchUp {
        for _ in 0..repetitions {
            window_copy_search_ctx(context, 0, search_regex);
        }
    } else if search_type == CopySearchOrJump::SearchDown {
        for _ in 0..repetitions {
            window_copy_search_ctx(context, 1, search_regex);
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_search_reverse(
    context: &mut ModeCtx<'_>,
    command: &mut CopyCommandContext,
) -> CopyCommandAction {
    let repetitions = context.prefix();
    let (search_type, search_regex) = {
        let state = command
            .state
            .borrow();
        (state.searchtype, state.searchregex)
    };
    if search_type == CopySearchOrJump::SearchUp {
        for _ in 0..repetitions {
            window_copy_search_ctx(context, 1, search_regex);
        }
    } else if search_type == CopySearchOrJump::SearchDown {
        for _ in 0..repetitions {
            window_copy_search_ctx(context, 0, search_regex);
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_search_backward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if cs.expand_search_string(context) == 0 {
        return CopyCommandAction::Move;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = state
            .searchstr
            .is_some();
        if search {
            state.searchtype = CopySearchOrJump::SearchUp;
            state.searchregex = 1;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 0, 1);
            np -= 1;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_search_backward_text(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if cs.expand_search_string(context) == 0 {
        return CopyCommandAction::Move;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = state
            .searchstr
            .is_some();
        if search {
            state.searchtype = CopySearchOrJump::SearchUp;
            state.searchregex = 0;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 0, 0);
            np -= 1;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_search_forward(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if cs.expand_search_string(context) == 0 {
        return CopyCommandAction::Move;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = state
            .searchstr
            .is_some();
        if search {
            state.searchtype = CopySearchOrJump::SearchDown;
            state.searchregex = 1;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 1, 1);
            np -= 1;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_search_forward_text(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    let mut np: u_int = context.prefix();
    if cs.expand_search_string(context) == 0 {
        return CopyCommandAction::Move;
    }
    let search = {
        let mut state = cs
            .state
            .borrow_mut();
        let search = state
            .searchstr
            .is_some();
        if search {
            state.searchtype = CopySearchOrJump::SearchDown;
            state.searchregex = 0;
            state.timeout = 0;
        }
        search
    };
    if search {
        while np != 0 as u_int {
            window_copy_search_ctx(context, 1, 0);
            np -= 1;
        }
    }
    CopyCommandAction::Move
}
pub(super) fn window_copy_cmd_search_backward_incremental(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &cs.wargs;
    let argument = arguments
        .string(0)
        .expect("incremental search has one argument");
    let (prefix, search) = match argument.split_first() {
        Some((&prefix, search)) => (prefix, search),
        None => (0, b"".as_slice()),
    };
    crate::log_debug!("window_copy_cmd_search_backward_incremental: {}", LogBytes(argument));

    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(context.core(), context.window_owner(), b"mode-keys") == vi_mode_value;
    let action = {
        let mut state = cs
            .state
            .borrow_mut();
        // SAFETY: search text and backing screen remain owned by the mode during this borrow.
        let changed = state
            .searchstr
            .as_ref()
            .is_some_and(|previous| previous.as_slice() != search);
        state.prepare_incremental_search(changed, vi_mode)
    };
    if search.is_empty() {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::Redraw;
    }
    match i32::from(prefix) {
        61 | 45 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::SearchUp;
                state.searchregex = 0;

                state.searchstr = Some(BString::from(c_string_bytes(search)));
            }
            if window_copy_search_ctx(context, 0, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::Redraw;
            }
        }
        43 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::SearchDown;
                state.searchregex = 0;

                state.searchstr = Some(BString::from(c_string_bytes(search)));
            }
            if window_copy_search_ctx(context, 1, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::Redraw;
            }
        }
        _ => {}
    }
    action
}
pub(super) fn window_copy_cmd_search_forward_incremental(
    context: &mut ModeCtx<'_>,
    cs: &mut CopyCommandContext,
) -> CopyCommandAction {
    // SAFETY: parsed copy-mode arguments remain owned by the command state during this handler.
    let arguments = &cs.wargs;
    let argument = arguments
        .string(0)
        .expect("incremental search has one argument");
    let (prefix, search) = match argument.split_first() {
        Some((&prefix, search)) => (prefix, search),
        None => (0, b"".as_slice()),
    };
    crate::log_debug!("window_copy_cmd_search_forward_incremental: {}", LogBytes(argument));

    let vi_mode_value: i64 = MODEKEY_VI.into();
    let vi_mode = option_number(context.core(), context.window_owner(), b"mode-keys") == vi_mode_value;
    let action = {
        let mut state = cs
            .state
            .borrow_mut();
        // SAFETY: search text and backing screen remain owned by the mode during this borrow.
        let changed = state
            .searchstr
            .as_ref()
            .is_some_and(|previous| previous.as_slice() != search);
        state.prepare_incremental_search(changed, vi_mode)
    };
    if search.is_empty() {
        window_copy_clear_marks_ctx(context);
        return CopyCommandAction::Redraw;
    }
    match i32::from(prefix) {
        61 | 43 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::SearchDown;
                state.searchregex = 0;

                state.searchstr = Some(BString::from(c_string_bytes(search)));
            }
            if window_copy_search_ctx(context, 1, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::Redraw;
            }
        }
        45 => {
            {
                let mut state = cs
                    .state
                    .borrow_mut();
                state.searchtype = CopySearchOrJump::SearchUp;
                state.searchregex = 0;

                state.searchstr = Some(BString::from(c_string_bytes(search)));
            }
            if window_copy_search_ctx(context, 0, 0) == 0 {
                window_copy_clear_marks_ctx(context);
                return CopyCommandAction::Redraw;
            }
        }
        _ => {}
    }
    action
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

fn window_copy_move_left(grid: &Grid, column: &mut u32, row: &mut u32, wrap: i32) {
    if *column == 0 {
        if *row == 0 {
            if wrap != 0 {
                *column = grid.width - 1;
                // Trimming blank backing rows can leave an empty grid.
                *row = (grid.history_size + grid.height).wrapping_sub(1);
            }
            return;
        }
        *column = grid.width - 1;
        *row -= 1;
    } else {
        *column -= 1;
    }
}
pub(super) fn window_copy_move_right(grid: &Grid, column: &mut u32, row: &mut u32, wrap: i32) {
    if *column == grid.width - 1 {
        // Trimming blank backing rows can leave an empty grid.
        if *row == (grid.history_size + grid.height).wrapping_sub(1) {
            if wrap != 0 {
                *column = 0;
                *row = 0;
            }
            return;
        }
        *column = 0;
        *row += 1;
    } else {
        *column += 1;
    }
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
        let pattern = GridText::new(grid).stringify(0, 0..grid.width);
        let flags = REG_EXTENDED | if case_insensitive { REG_ICASE } else { 0 };
        let regex = PosixRegex::new(&pattern, flags)?;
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
                            .width,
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
                if let Some((column, _)) = self.find(grid, row, column..grid.width, false) {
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
                column = grid.width - 1;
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
            (grid.width - 1, (grid.history_size + grid.height).wrapping_sub(1))
        };
        self.jump(grid, start, first_row, forward, false)
    }
}

pub(super) fn window_copy_search_ctx(context: &mut ModeCtx<'_>, direction: i32, mut regex: i32) -> i32 {
    let core = context.core();
    let state = context.state::<CopyModeState>();
    let search = {
        let data = state.borrow();
        data.searchstr
            .as_ref()
            .expect("search text initialized")
            .clone()
    };
    if regex != 0
        && !search
            .iter()
            .any(|byte| b"^$*+()?[].\\".contains(byte))
    {
        regex = 0;
    }

    let same_search = core.with_registry(|registry| {
        let pane = registry
            .pane(context.pane_key())
            .expect("search pane is registered");
        pane.searchregex == regex
            && pane
                .searchstr
                .as_ref()
                == Some(&search)
    });
    let visible_only = {
        let mut data = state.borrow_mut();
        data.searchdirection = direction;
        if data.timeout != 0 {
            return 0;
        }
        let visible_only = data.searchall == 0 && same_search;
        if !visible_only {
            data.searchall = 0;
        }
        if !visible_only
            && data
                .searchmark
                .is_some()
        {
            data.searchcount = -1;
            data.searchmore = 0;
            data.searchmark = None;
        }
        visible_only
    };
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(context.pane_key())
            .expect("search pane is registered");
        if pane
            .searchstr
            .as_ref()
            .is_none_or(|previous| previous != &search)
        {
            pane.searchstr = Some(search.clone());
        }
        pane.searchregex = regex;
    });

    let search_width = screen_write_strlen(core.utf8(), |out| out.bytes(&search)) as u32;
    if search_width == 0 {
        return 0;
    }
    let mut search_screen = Screen::default();
    search_screen.init(core, search_width, 1, 0);
    let mut writer = ScreenWriter::start(core, &mut search_screen);
    writer.nputs_bytes(-1, &grid_default_cell, &search);
    writer.finish();

    let owner = context.window_owner();
    let wrap_search = option_number(core, owner, b"wrap-search") != 0;
    let mode_keys = option_number(core, owner, b"mode-keys") as i32;
    let Some(mut pattern) = CopySearchPattern::new(search_screen.grid(), &search, regex != 0) else {
        window_copy_redraw_screen_ctx(context);
        return 0;
    };
    let (end_line, target) = {
        let data = state.borrow();
        let backing = &*data.backing;
        let grid = backing.grid();
        let mut column = data
            .position()
            .x;
        let mut row = grid.history_size - data.history_offset()
            + data
                .position()
                .y;
        let end_line = if direction != 0 {
            if mode_keys == MODEKEY_VI {
                if data
                    .searchmark
                    .is_none()
                {
                    window_copy_move_right(grid, &mut column, &mut row, i32::from(wrap_search));
                } else {
                    data.move_after_search_mark(grid, &mut column, &mut row, wrap_search);
                }
            }
            (grid.history_size + grid.height).wrapping_sub(1)
        } else {
            window_copy_move_left(grid, &mut column, &mut row, i32::from(wrap_search));
            0
        };
        let target = pattern.jump(grid, (column, row), end_line, direction != 0, wrap_search);
        (end_line, target)
    };
    let Some((found_column, found_row)) = target else {
        window_copy_redraw_screen_ctx(context);
        return 0;
    };
    window_copy_scroll_to_ctx(context, found_column, found_row, 1);
    if !window_copy_mode_is_current(context) {
        return 1;
    }
    {
        let mut data = state.borrow_mut();
        data.scan_backing_search_marks(&mut pattern, visible_only);
    }
    if !window_copy_mode_is_current(context) {
        return 1;
    }

    let overlap_target = {
        let data = state.borrow();
        let grid = data
            .backing
            .grid();
        let mut column = data
            .position()
            .x;
        let first_row = data
            .backing
            .grid()
            .history_size
            - data.history_offset();
        let mut row = first_row
            + data
                .position()
                .y;
        let current_mark = data.search_mark_index(grid, column, row);
        let overlapping = match current_mark {
            Some(index)
                if direction != 0
                    && index > 0
                    && data
                        .searchmark
                        .is_some() =>
            {
                let marks = data
                    .searchmark
                    .as_deref()
                    .expect("search marks initialized");
                marks[index as usize] == marks[index as usize - 1]
            }
            _ => false,
        };
        if overlapping {
            data.move_after_search_mark(
                data.backing
                    .grid(),
                &mut column,
                &mut row,
                wrap_search,
            );
            pattern.jump(grid, (column, row), end_line, direction != 0, wrap_search)
        } else {
            None
        }
    };
    if let Some((overlap_column, overlap_row)) = overlap_target {
        window_copy_scroll_to_ctx(context, overlap_column, overlap_row, 1);
        if !window_copy_mode_is_current(context) {
            return 1;
        }
    }

    {
        let mut data = state.borrow_mut();
        let mut column = data
            .position()
            .x;
        let first_row = data
            .backing
            .grid()
            .history_size
            - data.history_offset();
        let mut row = first_row
            + data
                .position()
                .y;
        if direction != 0 && mode_keys == MODEKEY_EMACS {
            data.move_after_search_mark(
                data.backing
                    .grid(),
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
        } else if direction == 0
            && let Some(start) = data.search_mark_index(
                data.backing
                    .grid(),
                column,
                row,
            )
        {
            while let Some(index) = data.search_mark_index(
                data.backing
                    .grid(),
                column,
                row,
            ) {
                if data
                    .searchmark
                    .is_none()
                    || data
                        .searchmark
                        .as_deref()
                        .expect("search marks initialized")[index as usize]
                        != data
                            .searchmark
                            .as_deref()
                            .expect("search marks initialized")[start as usize]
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
                window_copy_move_left(
                    data.backing
                        .grid(),
                    &mut column,
                    &mut row,
                    0,
                );
            }
        }
    }
    window_copy_redraw_screen_ctx(context);
    1
}
pub(super) fn window_copy_clip_width(width: u32, start: u32, columns: u32, rows: u32) -> u32 {
    width.min(columns * rows - start)
}
pub(super) fn window_copy_search_marks_ctx(
    context: &mut ModeCtx<'_>,
    search_screen: Option<&Screen>,
    regex: i32,
    visible_only: i32,
) -> i32 {
    let state = context.state::<CopyModeState>();
    let data = state.borrow();
    let text = data
        .searchstr
        .as_deref()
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
        writer.nputs_bytes(-1, &grid_default_cell, text);
        writer.finish();
        &owned_search_screen
    };
    let pattern = CopySearchPattern::new(search_screen.grid(), text, regex != 0);
    drop(data);
    let mut data = state.borrow_mut();
    let Some(mut pattern) = pattern else {
        data.release_search_marks();
        return 0;
    };
    data.scan_backing_search_marks(&mut pattern, visible_only != 0);
    1
}
pub(super) fn window_copy_clear_marks_ctx(context: &mut ModeCtx<'_>) {
    let state = context.state::<CopyModeState>();
    state
        .borrow_mut()
        .clear_search_marks();
}

impl CopyModeState {
    fn scan_backing_search_marks(&mut self, pattern: &mut CopySearchPattern<'_>, visible_only: bool) {
        // Search mutates only marks and counters; moving the screen contents splits those borrows without
        // copying grid storage or changing the address of the mode's owning Box.
        let backing = std::mem::take(&mut *self.backing);
        self.scan_search_marks(backing.grid(), pattern, visible_only);
        *self.backing = backing;
    }

    fn release_search_marks(&mut self) {
        self.searchmark = None;
    }

    pub(super) fn clear_search_marks(&mut self) {
        self.searchcount = -1;
        self.searchmore = 0;
        self.release_search_marks();
    }

    fn reset_search_marks(&mut self, grid: &Grid) {
        let cells = (grid.width * grid.height) as usize;
        // Resizing clears the marks first; repeated scans reuse this visible-cell allocation.
        let marks = self
            .searchmark
            .get_or_insert_with(|| vec![0; cells].into_boxed_slice());
        marks.fill(0);
        self.searchgen = 1;
    }

    fn set_search_count(&mut self, matches: u32, partial: bool) {
        self.searchcount = if !partial {
            matches as i32
        } else if matches > 1000 {
            1000
        } else if matches > 100 {
            100
        } else if matches > 10 {
            10
        } else {
            -1
        };
        self.searchmore = i32::from(partial);
    }

    fn scan_search_marks(&mut self, grid: &Grid, pattern: &mut CopySearchPattern<'_>, visible_only: bool) {
        let started = get_timer();
        let (mut first_row, mut end_row, mut deadline) = if visible_only {
            let (first, end) = self.visible_lines(grid);
            (first, end, None)
        } else {
            (0, grid.history_size + grid.height, Some(get_timer() + WINDOW_COPY_SEARCH_ALL_TIMEOUT as u64))
        };
        let mut matches = 0;
        let mut partial = false;
        loop {
            self.reset_search_marks(grid);
            for row in first_row..end_row {
                let mut next_column = 0;
                while let Some((column, mut width)) = pattern.find(grid, row, next_column..grid.width, false) {
                    if pattern
                        .regex
                        .is_some()
                    {
                        let cell = if column == 0 && width == 0 {
                            grid_default_cell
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
                    next_column = column
                        + self.mark_search_match(
                            grid,
                            column,
                            row,
                            width,
                            pattern
                                .regex
                                .is_some(),
                        );
                }
                let now = get_timer();
                // A backwards realtime fallback jump expires the search deadline, like C.
                if now.wrapping_sub(started) > WINDOW_COPY_SEARCH_TIMEOUT as u64 {
                    self.timeout = 1;
                    break;
                }
                if deadline.is_some_and(|deadline| now > deadline) {
                    partial = true;
                    break;
                }
            }
            if self.timeout != 0 {
                self.clear_search_marks();
                return;
            }
            if partial && deadline.is_some() {
                (first_row, end_row) = self.visible_lines(grid);
                deadline = None;
                continue;
            }
            if !visible_only {
                self.set_search_count(matches, partial);
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use grid_text::test_support::text_grid;

    mod regex_boundaries {
        use super::*;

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
                .flags
                .insert(LineFlags::WRAPPED);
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

    #[test]
    fn marks_scanning_keeps_counts_and_reuses_visible_storage() {
        let grid = text_grid(8, b"ab ab ab");
        let search = text_grid(2, b"ab");
        let mut pattern = CopySearchPattern::new(&search, b"ab", false).unwrap();
        let mut state = CopyModeState::default();
        state.scan_search_marks(&grid, &mut pattern, false);
        assert_eq!((state.searchcount, state.searchmore, state.searchgen), (3, 0, 4));
        assert_eq!(
            state
                .search_match_at_cursor(&grid)
                .as_deref()
                .map(Vec::as_slice),
            Some(b"ab".as_slice())
        );
        let allocation = state
            .searchmark
            .as_deref()
            .unwrap()
            .as_ptr();
        state.scan_search_marks(&grid, &mut pattern, true);
        assert_eq!(
            state
                .searchmark
                .as_deref()
                .unwrap()
                .as_ptr(),
            allocation
        );
        assert_eq!((state.searchcount, state.searchmore, state.searchgen), (3, 0, 4));
        state.clear_search_marks();
        assert!(
            state
                .searchmark
                .is_none()
        );
        assert_eq!((state.searchcount, state.searchmore), (-1, 0));
    }

    #[test]
    fn partial_search_counts_preserve_strict_thresholds() {
        let mut state = CopyModeState::default();
        for (matches, expected) in [(10, -1), (11, 10), (100, 10), (101, 100), (1000, 100), (1001, 1000)] {
            state.set_search_count(matches, true);
            assert_eq!((state.searchcount, state.searchmore), (expected, 1));
        }
        state.set_search_count(42, false);
        assert_eq!((state.searchcount, state.searchmore), (42, 0));
    }

    #[test]
    fn incremental_search_restores_origin_only_when_text_changes() {
        let mut grid = Grid::standalone(4, 6, 0);
        grid.history_size = 2;
        grid.height = 4;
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
        (state.searchx, state.searchy, state.timeout) = (-1, -1, 1);
        assert_eq!(state.prepare_incremental_search(false, false), CopyCommandAction::Move);
        assert_eq!((state.searchx, state.searchy, state.searcho, state.timeout), (3, 1, 2, 0));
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
