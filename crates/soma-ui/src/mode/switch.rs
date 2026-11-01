use std::cmp;

use bstr::BString;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::screen::screen::{Screen, ScreenMode};
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_format::draw::drawing::{FormatDrawInputs, format_draw};
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::fuzzy::fuzzy_match;
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::style_options::apply_style;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::colour::colour::Colour;
use soma_kernel::model_key::{SessionKey, WinLinkKey};
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_mux::sort::sort_get_sessions;
use soma_text::width::width_table::WidthTable;

use crate::mode::descriptor::WindowModeDescriptor;
use crate::mode::kind::ModeKind;
use crate::mode::mode_borrow::ModeBorrow;
use crate::mode::mode_ctx::ModeCtx;
use crate::mode::modes::{ModeFreed, UnzoomRequest};
use crate::mode::panes::flags::WindowPanesFlags;
use crate::mode::state::mode_state_screen::ModeStateScreen;
use crate::prompt::prompt::Prompt;
use crate::prompt::prompt_drawing::PromptDrawContext;
use crate::sort::sort_get_winlinks;

/// Fuzzy switcher state owning its screen, incremental prompt and ranked row snapshots.
/// Mirrors `struct window_switch_modedata`; selection/offset index the `matches` list,
/// whose entries index `item_list`. The last screen row is reserved for the prompt.
/// The command-side controller initializes and edits state through its methods.
pub struct SwitchModeState {
    /// Mode screen; `None` only while a writer holds it.
    screen: Option<Box<Screen>>,
    /// Window zoom sampled under `-Z`; `Some(false)` makes teardown undo the mode's zoom.
    zoomed: Option<bool>,
    /// Row format from `-F`, or the default.
    format: BString,
    /// Command template run for the chosen row.
    command: BString,
    /// Whether rows list sessions or windows (`-w`).
    r#type: SwitchItemKind,
    /// Sort order from `-O`.
    order: SortOrder,
    /// Whether the sort is reversed (`-r`).
    reversed: bool,
    /// Fuzzy filter typed into the prompt, without its leading byte.
    filter: BString,
    /// Incremental search prompt drawn on the last row.
    prompt: Option<Box<Prompt>>,
    /// Prompt cursor column from the last draw.
    prompt_cx: u32,
    /// Prepared rows in sort order.
    item_list: Vec<SwitchItem>,
    /// Ranked indices into `item_list` that match the filter.
    matches: Vec<usize>,
    /// Selected index into `matches`.
    current: u32,
    /// First visible index into `matches`.
    offset: u32,
}

impl Default for SwitchModeState {
    fn default() -> Self {
        Self {
            screen: None,
            zoomed: None,
            format: BString::default(),
            command: BString::default(),
            r#type: SwitchItemKind::Session,
            order: SortOrder::SORT_NAME,
            reversed: false,
            filter: BString::default(),
            prompt: None,
            prompt_cx: 0,
            item_list: Vec::new(),
            matches: Vec::new(),
            current: 0,
            offset: 0,
        }
    }
}

/// Target category of a switcher row, mirroring `enum window_switch_type`.
/// Determines whether command execution resolves a session's current link or a stored window index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwitchItemKind {
    /// Resolves selection through the session's current window.
    #[default]
    Session,
    /// Resolves selection through a stored session-local window index.
    Window,
}

/// Owned formatted switch row with non-owning session/window identity and fuzzy ranking metadata.
/// Mirrors `struct window_switch_itemdata`; window rows retain a session-local index
/// rather than a winlink key so commands can resolve a replacement at that same index.
#[derive(Clone, Debug, Default)]
pub struct SwitchItem {
    /// Whether the row targets a session or a window.
    r#type: SwitchItemKind,
    /// Owning session, resolved again when the row is chosen.
    session: Option<SessionKey>,
    /// Session-local window index for window rows.
    winlink: Option<i32>,
    text: BString,
    /// Bitset of matched display columns, or `None` when unfiltered or unmatched.
    r#match: Option<BString>,
    score: u32,
    order: usize,
}

/// Prepares a session row in the controller without retaining registry borrows across format expansion.
/// Port of `window_switch_add_session()`; returns `None` if the session key is absent.
fn window_switch_session_item(
    input: ModeBorrow<'_>,
    format: &[u8],
    key: SessionKey,
    order: usize,
) -> Option<SwitchItem> {
    input
        .mux()
        .borrow_registry()
        .session(key)?;
    let mut format_tree = FormatTree::new(input.formats(), None, None, FormatTag::None, FormatFlags::empty());
    format_tree.defaults_by_key(None, Some(key), None, None);
    Some(SwitchItem::for_session(key, format_tree.expand(format), order))
}

/// Prepares a window row in the controller, retaining its session-local index rather than a live link.
/// Port of `window_switch_add_window()`; missing link/session identity returns `None`.
fn window_switch_window_item(
    input: ModeBorrow<'_>,
    format: &[u8],
    key: WinLinkKey,
    order: usize,
) -> Option<SwitchItem> {
    let (session, index) = {
        let registry = input
            .mux()
            .borrow_registry();
        let link = registry.winlink(key)?;
        let session = link.session_key()?;
        registry.session(session)?;
        (session, link.index())
    };
    let mut format_tree = FormatTree::new(input.formats(), None, None, FormatTag::None, FormatFlags::empty());
    format_tree.defaults_by_key(None, Some(session), Some(key), None);
    Some(SwitchItem::for_window(session, index, format_tree.expand(format), order))
}

impl SwitchItem {
    /// Returns whether the row targets a session or a window.
    pub fn r#type(&self) -> SwitchItemKind {
        self.r#type
    }

    /// Returns the non-owning session identity to revalidate when the row is chosen.
    pub fn session(&self) -> Option<SessionKey> {
        self.session
    }

    /// Returns the stored session-local window index for target resolution.
    pub fn winlink(&self) -> Option<i32> {
        self.winlink
    }

    /// Stores a prepared session row without retaining its model or format context.
    fn for_session(session: SessionKey, text: BString, order: usize) -> Self {
        Self {
            r#type: SwitchItemKind::Session,
            session: Some(session),
            winlink: None,
            text,
            order,
            ..Self::default()
        }
    }

    /// Stores a prepared window row with its session-local index for later target resolution.
    fn for_window(session: SessionKey, index: i32, text: BString, order: usize) -> Self {
        Self {
            r#type: SwitchItemKind::Window,
            session: Some(session),
            winlink: Some(index),
            text,
            order,
            ..Self::default()
        }
    }

    /// Orders higher fuzzy scores first, preserving the selected sort order for ties.
    /// Port of `window_switch_compare()`; unfiltered rows have zero scores.
    fn compare_rank(&self, other: &Self) -> cmp::Ordering {
        other
            .score
            .cmp(&self.score)
            .then_with(|| {
                self.order
                    .cmp(&other.order)
            })
    }
}

impl ModeStateScreen for SwitchModeState {
    /// Lends the present switch screen; the reader must not re-enter mode state.
    fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
        read(self.screen())
    }

    /// Exposes the screen slot for writer transfer; `None` means a writer owns the screen.
    fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
        access(&mut self.screen)
    }
}

/// Default switcher command, substituting the selected target for `%%` and preserving zoom.
pub const WINDOW_SWITCH_DEFAULT_COMMAND: &str = "switch-client -Zt '%%'";
/// Default switcher row format, showing window details or session window counts and attachment state.
pub const WINDOW_SWITCH_DEFAULT_FORMAT: &str = "#{?window_format,#{window_name} #[dim]#{session_name}:#{window_index}#{window_flags}#[default] #[dim]#{pane_current_command}#[default] #[dim]#{?#{!=:#{pane_title},#{host_short}},#{pane_title},}#[default],#{session_name} #[dim]#{session_windows} windows#[default] #{?session_attached,attached,#[dim]detached#[default]} #[dim]#{window_name}#[default]}";
/// Metadata for tmux's switch-mode, using ordinary pane decorations and mode stacking.
pub static WINDOW_SWITCH_MODE: WindowModeDescriptor =
    WindowModeDescriptor::new(ModeKind::Switch, "switch-mode", WindowPanesFlags::empty());
/// Replaces row snapshots and fuzzy-match indices using the selected order and current screen width/filter.
/// Port of `window_switch_build()`; formats/matching run outside the mode-state borrow,
/// then matching rows are ranked by score and original order. Does not clamp selection or draw.
pub fn window_switch_build(context: &mut ModeCtx<'_>) {
    let state = context.state::<SwitchModeState>();
    let (item_kind, order, reversed, filter, format, width) = {
        let data = state.borrow();
        (
            data.r#type,
            data.order,
            data.reversed,
            data.filter
                .clone(),
            data.format
                .clone(),
            data.screen()
                .grid()
                .width(),
        )
    };
    let sort_criteria = SortCriteria::new(order, i32::from(reversed), &[]);
    let input = context.input();
    let mut items = Vec::new();
    match item_kind {
        SwitchItemKind::Session => {
            let keys = sort_get_sessions(input.mux(), &sort_criteria);
            for (order, session) in keys
                .into_iter()
                .enumerate()
            {
                if let Some(item) = window_switch_session_item(context.input(), &format, session, order) {
                    items.push(item);
                }
            }
        }
        SwitchItemKind::Window => {
            let keys = sort_get_winlinks(input.mux(), &sort_criteria);
            for (order, winlink) in keys
                .into_iter()
                .enumerate()
            {
                if let Some(item) = window_switch_window_item(context.input(), &format, winlink, order) {
                    items.push(item);
                }
            }
        }
    }

    let input = context.input();
    let matches = window_switch_match_rows(input.widths(), input.style_links(), &mut items, &filter, width);
    let state = context.state::<SwitchModeState>();
    let mut data = state.borrow_mut();
    data.item_list = items;
    data.matches = matches;
}

/// Ranks prepared rows and returns their matching indices without resolving targets or expanding formats.
/// Empty filters retain every row without allocating highlight bits, as in `window_switch_build()`.
fn window_switch_match_rows(
    widths: &WidthTable,
    links: &StyleHyperlinkStore,
    items: &mut [SwitchItem],
    filter: &[u8],
    width: u32,
) -> Vec<usize> {
    let mut matches = Vec::with_capacity(items.len());
    for (index, item) in items
        .iter_mut()
        .enumerate()
    {
        if filter.is_empty() {
            matches.push(index);
            continue;
        }
        item.r#match = fuzzy_match(widths, links, filter, &item.text, width, Some(&mut item.score));
        if item
            .r#match
            .is_some()
        {
            matches.push(index);
        }
    }
    matches.sort_by(|left, right| items[*left].compare_rank(&items[*right]));

    matches
}
impl SwitchModeState {
    /// Creates default switch state with the supplied screen slot before controller initialization.
    pub fn new(screen: Option<Box<Screen>>) -> Self {
        Self {
            screen,
            ..Self::default()
        }
    }

    /// Returns the zoom state sampled when the switch mode was entered.
    pub fn zoomed(&self) -> Option<bool> {
        self.zoomed
    }

    /// Records whether teardown must undo the switch mode's zoom.
    pub fn set_zoomed(&mut self, zoomed: Option<bool>) {
        self.zoomed = zoomed;
    }

    /// Replaces the row format before the next row build.
    pub fn set_format(&mut self, format: BString) {
        self.format = format;
    }

    /// Borrows the command template for the selected row.
    pub fn command(&self) -> &BString {
        &self.command
    }

    /// Replaces the command template used when a row is chosen.
    pub fn set_command(&mut self, command: BString) {
        self.command = command;
    }

    /// Selects whether the next build lists sessions or windows.
    pub fn set_type(&mut self, r#type: SwitchItemKind) {
        self.r#type = r#type;
    }

    /// Returns the selected row sort order.
    pub fn order(&self) -> SortOrder {
        self.order
    }

    /// Replaces the row sort order before the next build.
    pub fn set_order(&mut self, order: SortOrder) {
        self.order = order;
    }

    /// Records whether the next build reverses the selected sort order.
    pub fn set_reversed(&mut self, reversed: bool) {
        self.reversed = reversed;
    }

    /// Borrows the fuzzy filter without its prompt prefix.
    pub fn filter(&self) -> &BString {
        &self.filter
    }

    /// Replaces the fuzzy filter before matching rows again.
    pub fn set_filter(&mut self, filter: BString) {
        self.filter = filter;
    }

    /// Borrows the optional incremental search prompt for presence checks.
    pub fn prompt(&self) -> &Option<Box<Prompt>> {
        &self.prompt
    }

    /// Mutably borrows the prompt slot for controller input dispatch.
    pub fn prompt_mut(&mut self) -> &mut Option<Box<Prompt>> {
        &mut self.prompt
    }

    /// Installs the incremental prompt before the mode becomes visible to callbacks.
    pub fn set_prompt(&mut self, prompt: Option<Box<Prompt>>) {
        self.prompt = prompt;
    }

    /// Borrows prepared rows for resolving the selected match.
    pub fn item_list(&self) -> &Vec<SwitchItem> {
        &self.item_list
    }

    /// Borrows ranked row indices for selection and navigation.
    pub fn matches(&self) -> &Vec<usize> {
        &self.matches
    }

    /// Returns the selected index within the ranked matches.
    pub fn current(&self) -> u32 {
        self.current
    }

    /// Resets selection and viewport to the first row without clamping or reading the screen.
    pub fn reset_cursor(&mut self) {
        self.current = 0;
        self.offset = 0;
    }

    /// Returns the first visible ranked-match index.
    pub fn offset(&self) -> u32 {
        self.offset
    }

    /// Borrows the switch screen when it has not been transferred to a writer.
    pub fn screen(&self) -> &Screen {
        self.screen
            .as_deref()
            .expect("mode screen is with its writer")
    }

    /// Mutably borrows the switch screen when it has not been transferred to a writer.
    pub fn screen_mut(&mut self) -> &mut Screen {
        self.screen
            .as_deref_mut()
            .expect("mode screen is with its writer")
    }

    /// Computes list capacity after reserving the prompt row, including zero for tiny screens.
    /// Port of `window_switch_visible()`.
    pub fn visible_rows(&self) -> u32 {
        let height = self
            .screen()
            .grid()
            .height();
        if height <= 1 {
            return 0;
        }
        height - 1
    }

    /// Clamps selection to ranked matches and scrolls it into the list area.
    /// Port of `window_switch_set_current()`; no matches reset both indices to zero.
    pub fn set_current(&mut self, mut current: u32) {
        let visible = self.visible_rows();
        if self
            .matches
            .is_empty()
        {
            self.current = 0;
            self.offset = 0;
            return;
        }
        let last = self
            .matches
            .len() as u32
            - 1;
        if current > last {
            current = last;
        }
        self.current = current;
        if self.current < self.offset {
            self.offset = self.current;
        } else if visible != 0 && self.current >= self.offset + visible {
            self.offset = self.current - visible + 1;
        }
    }

    /// Orchestrates live styles and prompt preparation around the concrete row renderer.
    /// Controller wrapper for `window_switch_draw_screen()`; prompt formats run before the screen borrow.
    pub fn draw(context: &mut ModeCtx<'_>) {
        // Step 1: expand live styles before borrowing the row and prompt snapshots.
        let input = context.input();
        let options = input.options(OptionOwner::Pane(context.pane_key()));
        let mut mgc: Cell = Cell::default();
        let mut sgc: Cell = Cell::default();
        apply_style(&mut mgc, options, b"switch-mode-match-style", None, || {
            FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });
        apply_style(&mut sgc, options, b"mode-style", None, || {
            FormatTree::new_no_jobs(input.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS)
        });

        let state = context.state::<SwitchModeState>();
        let (rows, prompt, width, height) = {
            let data = state.borrow();
            let rows = data.snapshot_rows();
            let grid = data
                .screen()
                .grid();
            (
                rows,
                data.prompt
                    .as_deref()
                    .map(|prompt| prompt.drawing(input.widths())),
                grid.width(),
                grid.height(),
            )
        };
        // Step 2: prepare prompt formats before acquiring the screen writer's exclusive state borrow.
        let mut draw_context = PromptDrawContext {
            cursor_x: 0,
            area_x: 0,
            area_width: width,
            prompt_line: height.saturating_sub(1),
        };
        let prepared = if height > 1 {
            prompt
                .as_ref()
                .map(|prompt| prompt.prepare(input.formats(), input.widths(), &draw_context))
        } else {
            None
        };
        let mut data = state.borrow_mut();
        let SwitchModeState {
            screen,
            prompt_cx,
            ..
        } = &mut *data;
        let screen = screen
            .as_deref_mut()
            .expect("mode screen is with its writer");
        let mut ctx = ScreenWriter::start(input.writer(), screen);
        // Step 3: paint ranked rows and match highlights before drawing the prepared prompt.
        let inputs = FormatDrawInputs {
            style_links: input.style_links(),
            screen_resources: input.screen_resources(),
        };
        Self::draw_rows(&inputs, &mut ctx, rows, (width, height), &mgc, &sgc);
        if let (Some(prompt), Some(prepared)) = (prompt, prepared) {
            ctx.screen_mut()
                .insert_mode(ScreenMode::CURSOR);
            prompt.draw(&inputs, &mut ctx, &mut draw_context, prepared);
            *prompt_cx = draw_context.cursor_x;
            ctx.cursor_move(Some(*prompt_cx), Some(height - 1), false);
        }
        ctx.finish();
    }

    /// Owns the visible ranked-row snapshots for one `window_switch_draw_screen()` frame.
    /// Text and match bits are cloned exactly once before prompt format callbacks may change live state.
    ///
    /// # Panics
    /// Panics if a ranked match references an absent item or the mode screen is leased to a writer.
    fn snapshot_rows(&self) -> Vec<(u32, BString, Option<BString>, bool)> {
        self.matches
            .iter()
            .skip(self.offset as usize)
            .take(self.visible_rows() as usize)
            .enumerate()
            .map(|(row, &item_index)| {
                let item = &self.item_list[item_index];
                (
                    row as u32,
                    item.text
                        .clone(),
                    item.r#match
                        .clone(),
                    self.offset + row as u32 == self.current,
                )
            })
            .collect()
    }

    /// Clears the frame and writes prepared rows before overlaying fuzzy matches cell by cell.
    /// The prompt wrapper paints separately; screens with no list area remain blank.
    ///
    /// # Panics
    /// Panics if a match bitmap does not cover the frame width established when matches were built.
    fn draw_rows(
        inputs: &FormatDrawInputs<'_>,
        ctx: &mut ScreenWriter<'_>,
        rows: Vec<(u32, BString, Option<BString>, bool)>,
        (width, height): (u32, u32),
        mgc: &Cell,
        sgc: &Cell,
    ) {
        ctx.clear_screen(Colour::Default);
        if height <= 1 {
            return;
        }
        for (row, text, matches, selected) in rows {
            ctx.cursor_move(Some(0), Some(row), false);
            if !selected {
                format_draw(inputs, ctx, &GRID_DEFAULT_CELL, width, &text, None, false);
            } else {
                ctx.clear_end_of_line(sgc.background);
                format_draw(inputs, ctx, sgc, width, &text, None, false);
            }
            if let Some(matches) = matches {
                for column in 0..width {
                    if matches[(column >> 3) as usize] & 1 << (column & 0x7) != 0 {
                        let mut gc = ctx
                            .screen()
                            .grid()
                            .cell(column, row);
                        gc.attributes = mgc.attributes;
                        gc.foreground = mgc.foreground;
                        gc.background = mgc.background;
                        ctx.cursor_move(Some(column), Some(row), false);
                        ctx.write_cell(&gc);
                    }
                }
            }
        }
    }
}
/// Resizes the screen, rebuilds width-dependent matches, clamps selection and draws.
/// Port of `window_switch_resize()`.
pub(super) fn window_switch_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    context
        .state::<SwitchModeState>()
        .borrow_mut()
        .screen_mut()
        .resize(sx, sy, false);
    window_switch_build(context);

    let state = context.state::<SwitchModeState>();
    let current = state
        .borrow()
        .current;
    state
        .borrow_mut()
        .set_current(current);
    SwitchModeState::draw(context);
}

/// Clears rows, frees the screen and releases the prompt outside state borrowing.
/// Port of `window_switch_free()`; returns the zoom to undo only if this mode originally enabled it.
pub(super) fn window_switch_mode_teardown(context: &mut ModeCtx<'_>) -> ModeFreed {
    let state = context.state::<SwitchModeState>();
    let zoomed = {
        let data = state.borrow();
        data.zoomed
    };
    let unzoom = if zoomed == Some(false) {
        let mux = context
            .ui()
            .mux();
        let window = mux
            .with_registry(|registry| {
                registry
                    .pane(context.pane_key())
                    .expect("switch pane")
                    .window_key()
            })
            .expect("switch pane window key");
        Some(UnzoomRequest {
            window,
        })
    } else {
        None
    };

    let prompt = {
        let state = context.state::<SwitchModeState>();
        let mut data = state.borrow_mut();
        data.item_list
            .clear();
        data.matches
            .clear();
        data.screen_mut()
            .free();
        data.prompt
            .take()
    };
    drop(prompt);
    ModeFreed {
        unzoom,
        redraw_window: None,
        released_pin: None,
    }
}

/// Test hooks other crates' tests use as well: the switch list's template, filter, rows and matches are private.
#[cfg(test)]
pub mod test_hooks {
    use bstr::BString;

    use super::{SwitchItem, SwitchModeState};

    /// Replaces the row template.
    pub fn set_format(state: &mut SwitchModeState, format: &[u8]) {
        state.format = BString::from(format);
    }

    /// Replaces the filter.
    pub fn set_filter(state: &mut SwitchModeState, filter: &[u8]) {
        state.filter = filter.into();
    }

    /// The built rows, in display order.
    pub fn item_list(state: &SwitchModeState) -> &[SwitchItem] {
        &state.item_list
    }

    /// Indices of the rows the filter matched.
    pub fn matches(state: &SwitchModeState) -> &[usize] {
        &state.matches
    }

    /// A row's expanded text.
    pub fn text(item: &SwitchItem) -> &[u8] {
        &item.text
    }

    /// A row's fuzzy-match score.
    pub fn score(item: &SwitchItem) -> u32 {
        item.score
    }

    /// A row's matched-column bitset, absent when unfiltered or unmatched.
    pub fn highlights(item: &SwitchItem) -> Option<&Vec<u8>> {
        item.r#match
            .as_deref()
    }
}

#[cfg(test)]
mod tests {
    mod switch_item {
        use super::super::SwitchItem;

        #[test]
        fn fuzzy_rank_prefers_larger_scores_then_original_order() {
            let mut items = [
                SwitchItem {
                    score: 4,
                    order: 0,
                    ..SwitchItem::default()
                },
                SwitchItem {
                    score: 9,
                    order: 2,
                    ..SwitchItem::default()
                },
                SwitchItem {
                    score: 9,
                    order: 1,
                    ..SwitchItem::default()
                },
            ];
            items.sort_by(SwitchItem::compare_rank);
            let order: Vec<_> = items
                .iter()
                .map(|item| item.order)
                .collect();
            assert_eq!(order, [1, 2, 0]);
        }

        #[test]
        fn unfiltered_rank_preserves_the_sorted_build_order() {
            let mut items = [
                SwitchItem {
                    order: 2,
                    ..SwitchItem::default()
                },
                SwitchItem {
                    order: 0,
                    ..SwitchItem::default()
                },
                SwitchItem {
                    order: 1,
                    ..SwitchItem::default()
                },
            ];
            items.sort_by(SwitchItem::compare_rank);
            let order: Vec<_> = items
                .iter()
                .map(|item| item.order)
                .collect();
            assert_eq!(order, [0, 1, 2]);
        }
    }

    use super::*;

    mod rendering {
        use soma_kernel::attributes::CellAttributes;
        use soma_kernel::colour::colour::AnsiColour;

        use super::*;
        use crate::test_fixtures::{ScreenOptions, render, row_bytes};

        #[test]
        fn build_pins_fuzzy_columns_and_empty_filter_rows() {
            use crate::mode::modes::Modes;
            use crate::test_fixtures::PaneFixture;

            let fixture = PaneFixture::new(0);
            let ui = fixture
                .ui()
                .borrow();
            let modes = Modes::new(ui);
            let id = modes.insert_entry(fixture.pane(), None, &WINDOW_SWITCH_MODE);
            ui.with_mode(|input| {
                let context = ModeCtx::new(ui, input, id);
                let mut screen = Screen::default();
                screen.init(ui.screen_resources(), 20, 5, 0);
                context.install_state(SwitchModeState::new(Some(Box::new(screen))), false);
            });
            assert_eq!(modes.finish_entry(id, true), Some(id));
            modes
                .with_current(fixture.pane(), |context| {
                    let state = context.state::<SwitchModeState>();
                    state
                        .borrow_mut()
                        .set_format(b"abc".into());
                    for (filter, expected) in [(b"ac".as_slice(), Some(5)), (b"z", None), (b"", Some(0))] {
                        state
                            .borrow_mut()
                            .set_filter(filter.into());
                        window_switch_build(context);
                        let data = state.borrow();
                        assert_eq!(
                            data.item_list
                                .len(),
                            1
                        );
                        assert_eq!(data.item_list[0].text, b"abc");
                        assert_eq!(data.matches, if expected.is_some() { vec![0] } else { vec![] });
                        let highlights = data.item_list[0]
                            .r#match
                            .as_deref();
                        match expected {
                            Some(5) => {
                                assert_eq!(highlights.map(Vec::as_slice), Some(b"\x05\0\0".as_slice()));
                                assert_eq!(data.item_list[0].score, 11);
                            }
                            _ => assert_eq!(highlights, None),
                        }
                    }
                })
                .unwrap();
        }

        #[test]
        fn viewport_snapshot_pins_local_rows_and_selected_identity() {
            let options = ScreenOptions::install();
            let mut state = SwitchModeState {
                screen: Some(Box::default()),
                item_list: ["zero", "one", "two", "three"]
                    .into_iter()
                    .map(|text| SwitchItem {
                        text: text.into(),
                        ..SwitchItem::default()
                    })
                    .collect(),
                matches: vec![3, 1, 2, 0],
                current: 2,
                offset: 1,
                ..SwitchModeState::default()
            };
            state
                .screen_mut()
                .init(
                    options
                        .ui()
                        .borrow()
                        .screen_resources(),
                    8,
                    3,
                    0,
                );
            assert_eq!(
                state.snapshot_rows(),
                vec![(0, "one".into(), None, false), (1, "two".into(), None, true)]
            );
        }

        #[test]
        fn rows_pin_selection_fill_and_match_overlay_without_touching_prompt() {
            let matched = Cell {
                foreground: Colour::Basic(AnsiColour::Red),
                background: Colour::Basic(AnsiColour::Blue),
                attributes: CellAttributes::BRIGHT,
                ..GRID_DEFAULT_CELL
            };
            let selected = Cell {
                background: Colour::Basic(AnsiColour::Green),
                ..GRID_DEFAULT_CELL
            };
            let rows = render(8, 3, |ui, writer| {
                let rows = vec![(0, "abc".into(), Some(vec![5].into()), true), (1, "plain".into(), None, false)];
                SwitchModeState::draw_rows(
                    &FormatDrawInputs {
                        style_links: ui
                            .formats()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    writer,
                    rows,
                    (8, 3),
                    &matched,
                    &selected,
                );
            });
            assert_eq!(
                rows.iter()
                    .map(|row| row_bytes(row))
                    .collect::<Vec<_>>(),
                [b"abc".to_vec(), b"plain".to_vec(), vec![]]
            );
            for column in [0, 2] {
                assert_eq!(rows[0][column].foreground, matched.foreground);
                assert_eq!(rows[0][column].background, matched.background);
                assert_eq!(rows[0][column].attributes, matched.attributes);
            }
            for column in [1, 3, 4, 5, 6, 7] {
                assert_eq!(rows[0][column].background, selected.background);
            }
            assert_eq!(rows[1][0].background, Colour::Default);
        }
    }

    mod selection {
        use super::*;
        use crate::test_fixtures::ScreenOptions;

        /// Given more matches than screen rows, when selecting outside the viewport, then the prompt row is reserved.
        #[test]
        fn selection_scrolls_without_using_the_prompt_row() {
            // Given
            let options = ScreenOptions::install();
            let mut state = SwitchModeState {
                screen: Some(Box::default()),
                ..Default::default()
            };
            state
                .screen_mut()
                .init(
                    options
                        .ui()
                        .borrow()
                        .screen_resources(),
                    20,
                    4,
                    0,
                );
            state.matches = (0..8).collect();
            // When
            state.set_current(6);
            // Then
            assert_eq!((state.current, state.offset, state.visible_rows()), (6, 4, 3));
            // When
            state.set_current(1);
            // Then
            assert_eq!((state.current, state.offset), (1, 1));
            state
                .matches
                .clear();
            state.set_current(7);
            assert_eq!((state.current, state.offset), (0, 0));
        }
    }
}
