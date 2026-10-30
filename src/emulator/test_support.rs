//! Shared emulator fixtures for input parsing, screen writing and isolated grids.

pub use fixture::{EmulatorFixture, default_settings};

mod fixture {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use crate::buffer::BufferState;
    use crate::deadline::DeadlineState;
    use crate::emulator::drawing_context::DrawingContext;
    use crate::emulator::emulator_settings::EmulatorSettings;
    use crate::emulator::emulator_state::EmulatorState;
    use crate::emulator::grid::HistoryClock;
    use crate::emulator::hyperlinks::HyperlinkStore;
    use crate::emulator::input_borrow::InputBorrow;
    use crate::emulator::pane_settings::PaneSettings;
    use crate::emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
    use crate::emulator::screen_resources::ScreenResources;
    use crate::emulator::screen_write::WriterScreen;
    use crate::emulator::style_links::StyleHyperlinkStore;
    use crate::emulator::writer_borrow::WriterBorrow;
    use crate::emulator::writer_dispatch_state::WriterDispatchState;
    use crate::emulator::{PaneScreenStore, PaneScreens};
    use crate::kernel::geometry::Point;
    use crate::kernel::key::Key;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::option_choices::{
        AllowPassthrough, CursorStyleChoice, ExtendedKeys, ExtendedKeysFormat, GetClipboard, SetClipboard,
    };
    use crate::platform::text_diagnostics::LoggedCharacterTable;
    use crate::process::process_state::ProcessState;
    use crate::text::width::WidthTable;

    /// The option schema's emulator defaults, as an empty role starts with them; mux pins the equality.
    pub fn default_settings() -> EmulatorSettings {
        EmulatorSettings {
            backspace: Key::from(0x7f_u64),
            extended_keys: ExtendedKeys::Off,
            extended_keys_format: ExtendedKeysFormat::Xterm,
            get_clipboard: GetClipboard::Buffer,
            set_clipboard: SetClipboard::External,
            buffer_limit: 50,
            variation_selector_always_wide: true,
            window_defaults: PaneSettings {
                allow_set_title: true,
                cursor_style: CursorStyleChoice::Default,
                allow_passthrough: AllowPassthrough::Off,
                allow_rename: false,
                scroll_on_clear: true,
                alternate_screen: true,
            },
        }
    }

    /// Role-local emulator state segments that a detached write or a paneless parse borrows, without a role root.
    /// Settings are given directly; the configuration-to-settings maintenance belongs to the layers above.
    pub struct EmulatorFixture {
        widths: Rc<WidthTable>,
        characters: Rc<LoggedCharacterTable>,
        hyperlink_store: Rc<RefCell<HyperlinkStore>>,
        style_links: StyleHyperlinkStore,
        screens: PaneScreenStore,
        emulator: EmulatorState,
        deadlines: DeadlineState,
        process: ProcessState,
        buffers: BufferState,
        next_pane: Cell<u32>,
    }

    impl EmulatorFixture {
        /// Fresh role resources and stores with the schema default settings.
        pub fn new() -> Self {
            let widths = Rc::new(WidthTable::default());
            let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
            Self {
                style_links: StyleHyperlinkStore::with_store(Rc::clone(&hyperlink_store)),
                widths,
                characters: Rc::new(LoggedCharacterTable::default()),
                hyperlink_store,
                screens: PaneScreenStore::default(),
                emulator: EmulatorState::new(default_settings()),
                deadlines: DeadlineState::new(),
                process: ProcessState::new(),
                buffers: BufferState::default(),
                next_pane: Cell::new(1),
            }
        }

        pub fn emulator(&self) -> &EmulatorState {
            &self.emulator
        }

        pub fn screens(&self) -> &PaneScreenStore {
            &self.screens
        }

        pub fn deadlines(&self) -> &DeadlineState {
            &self.deadlines
        }

        pub fn buffers(&self) -> &BufferState {
            &self.buffers
        }

        pub fn process(&self) -> &ProcessState {
            &self.process
        }

        pub fn widths(&self) -> &Rc<WidthTable> {
            &self.widths
        }

        pub fn characters(&self) -> &Rc<LoggedCharacterTable> {
            &self.characters
        }

        pub fn hyperlink_store(&self) -> &Rc<RefCell<HyperlinkStore>> {
            &self.hyperlink_store
        }

        pub fn style_links(&self) -> &StyleHyperlinkStore {
            &self.style_links
        }

        /// Shares this role's resources and the current extended-keys setting, as a pane or mode screen receives them.
        pub fn screen_resources(&self) -> ScreenResources {
            ScreenResources {
                widths: Rc::clone(&self.widths),
                characters: Rc::clone(&self.characters),
                hyperlink_store: Rc::clone(&self.hyperlink_store),
                extended_keys: self
                    .emulator
                    .settings()
                    .extended_keys,
            }
        }

        /// The history time of a role whose turn clock was never sampled and whose start time is the epoch.
        pub fn history_clock(&self) -> HistoryClock {
            HistoryClock {
                current_time: 0,
                start_time_seconds: 0,
            }
        }

        /// Registers screens for a fresh pane key with the current window settings, as model registration does.
        ///
        /// # Panics
        /// Panics if the key is already registered, which a fresh index cannot be.
        pub fn register_pane(&self) -> PaneKey {
            let index = self
                .next_pane
                .replace(
                    self.next_pane
                        .get()
                        + 1,
                );
            let key = PaneKey::from_parts(index, 1).expect("fixture pane index is valid");
            let settings = self
                .emulator
                .settings()
                .window_defaults;
            self.screens
                .borrow_mut()
                .register(key, PaneScreens::new(settings))
                .expect("fresh fixture pane key");
            key
        }

        /// Lends writer inputs for detached targets; the output port fails the test if a write reaches it.
        pub fn with_writer<R>(&self, write: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
            write(WriterBorrow::new(
                &self.screens,
                &self.emulator,
                &self.deadlines,
                &DetachedOutput,
                self.history_clock(),
                None,
            ))
        }

        /// Lends parser inputs for parsers created without a pane owner.
        pub fn with_paneless_input<R>(&self, parse: impl FnOnce(InputBorrow<'_>) -> R) -> R {
            self.with_writer(|writer| {
                parse(InputBorrow::paneless(&self.emulator, writer, &self.process, &self.buffers))
            })
        }
    }

    /// The writer consults its output port only for pane targets, so a detached write never reaches this one;
    /// a test driving a pane-target step through it fails on the first output query.
    struct DetachedOutput;

    const DETACHED: &str = "the emulator fixture has no terminal output; a write reached the output port";

    impl ScreenOutput for DetachedOutput {
        fn install_pane_target(&self, _: &mut DrawingContext, _: PaneKey) {
            unreachable!("{DETACHED}")
        }

        fn pane_needs_sync(&self, _: PaneKey) -> bool {
            unreachable!("{DETACHED}")
        }

        fn send(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: ScreenOutputCommand<'_>,
            _: &mut DrawingContext,
        ) {
            unreachable!("{DETACHED}")
        }

        fn redraw_line(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: &mut DrawingContext,
            _: u32,
        ) {
            unreachable!("{DETACHED}")
        }

        fn redraw_pane(&self, _: &mut WriterDispatchState, _: &mut WriterScreen<'_>, _: &mut DrawingContext) {
            unreachable!("{DETACHED}")
        }

        fn dispatch_or_redraw(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: &mut DrawingContext,
            _: ScreenOutputCommand<'_>,
            _: Redraw,
        ) {
            unreachable!("{DETACHED}")
        }

        fn redraw(&self, _: &DrawingContext, _: u32, _: u32) {
            unreachable!("{DETACHED}")
        }

        fn pane_is_obscured(&self, _: PaneKey) -> bool {
            unreachable!("{DETACHED}")
        }

        fn uncovered_ranges(
            &self,
            _: PaneKey,
            _: &mut WriterScreen<'_>,
            _: i32,
            _: i32,
            _: u32,
        ) -> DrawingRanges {
            unreachable!("{DETACHED}")
        }

        fn pane_offset(&self, _: PaneKey) -> Point<i32> {
            unreachable!("{DETACHED}")
        }

        fn cursor_moved(&self, _: PaneKey) {
            unreachable!("{DETACHED}")
        }

        fn send_sync_scroll(
            &self,
            _: &mut WriterDispatchState,
            _: &mut WriterScreen<'_>,
            _: &mut DrawingContext,
            _: u32,
        ) {
            unreachable!("{DETACHED}")
        }
    }
}

pub mod input {
    pub use crate::emulator::input::test_hooks::{
        link_palette_request, parser_at_ground, queue_reply, reply_queue_is_empty,
    };
    /// Test output fixtures may flush collected input through their own `ScreenOutput` implementation.
    pub trait PendingInput {
        fn parse_collecting(
            &mut self,
            input: crate::emulator::input_borrow::InputBorrow<'_>,
            writer: &mut crate::emulator::screen_write::ScreenWriter<'_>,
            bytes: &[u8],
        );
    }

    pub trait ReplyCapture {
        fn capture(&mut self);
        fn take_replies(&mut self) -> Vec<u8>;
    }

    /// Counts registrations directly from the parser store at a use-case boundary.
    /// Panics if a parser is currently being dispatched.
    pub fn parser_count(emulator: &crate::emulator::emulator_state::EmulatorState) -> usize {
        let next = emulator.next_input_owner();
        (1..next)
            .filter(|&id| {
                emulator
                    .with_input_parser(crate::deadline::InputDeadlineOwner::new(id).unwrap(), |_| ())
                    .is_some()
            })
            .count()
    }

    /// `InputBorrow::pane_settings`: the pane's settings, or the window defaults without a pane.
    pub fn pane_settings(
        input: crate::emulator::input_borrow::InputBorrow<'_>,
        pane: Option<crate::kernel::model_key::PaneKey>,
    ) -> crate::emulator::pane_settings::PaneSettings {
        input.pane_settings(pane)
    }

    /// Registers a paneless parser whose replies remain available to the test.
    #[cfg(test)]
    pub(crate) fn capturing_parser(
        fixture: &super::EmulatorFixture,
        owner: crate::emulator::input::InputOwner,
    ) -> crate::emulator::input::InputParserHandle {
        let handle =
            fixture.with_paneless_input(|input| crate::emulator::input::InputParserHandle::new(input, owner));
        fixture
            .emulator()
            .with_input_parser(handle.owner(), ReplyCapture::capture)
            .unwrap();
        handle
    }
    #[cfg(test)]
    pub(crate) use corpus::{CorpusDigest, each_concatenation, each_sequence, each_string};
    #[cfg(test)]
    pub(crate) use fixtures::ReplyFixture;

    #[cfg(test)]
    mod corpus {
        //! Edge tables and full-corpus digests frozen from the replaced C-shaped
        //! parsers on Linux x86_64 GNU. Corpus order and output framing are part
        //! of each digest; hostile inputs also exercise the integrated parser.

        use std::fmt::Debug;

        /// Newline-delimited Debug outputs retain every result in the frozen corpus.
        pub(crate) struct CorpusDigest {
            hash: u64,
            cases: usize,
        }

        impl CorpusDigest {
            pub(crate) fn new() -> Self {
                Self {
                    hash: 0xcbf2_9ce4_8422_2325,
                    cases: 0,
                }
            }

            pub(crate) fn record(&mut self, output: impl Debug) {
                for byte in format!("{output:?}\n").bytes() {
                    // FNV-1a multiplication is modular by definition.
                    self.hash = (self.hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                }
                self.cases += 1;
            }

            pub(crate) fn assert_frozen(self, cases: usize, hash: u64) {
                assert_eq!((self.cases, self.hash), (cases, hash), "frozen C oracle corpus");
            }
        }

        /// Calls `visit` with every sequence of up to `max_length` indexes
        /// below `count`, the empty one included.
        pub(crate) fn each_sequence(count: usize, max_length: usize, visit: &mut impl FnMut(&[usize])) {
            fn extend(
                count: usize,
                remaining: usize,
                prefix: &mut Vec<usize>,
                visit: &mut impl FnMut(&[usize]),
            ) {
                visit(prefix);
                if remaining == 0 {
                    return;
                }
                for index in 0..count {
                    prefix.push(index);
                    extend(count, remaining - 1, prefix, visit);
                    prefix.pop();
                }
            }
            extend(count, max_length, &mut Vec::new(), visit);
        }

        /// Every string of up to `max_length` bytes from `alphabet`.
        pub(crate) fn each_string(alphabet: &[u8], max_length: usize, visit: &mut impl FnMut(&[u8])) {
            each_sequence(alphabet.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .map(|&index| alphabet[index])
                    .collect();
                visit(&text);
            });
        }

        /// Every concatenation of up to `max_length` tokens.
        pub(crate) fn each_concatenation(tokens: &[&[u8]], max_length: usize, visit: &mut impl FnMut(&[u8])) {
            each_sequence(tokens.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .flat_map(|&index| tokens[index])
                    .copied()
                    .collect();
                visit(&text);
            });
        }
    }

    #[cfg(test)]
    mod fixtures {
        use super::super::EmulatorFixture;
        use super::{ReplyCapture, capturing_parser, parser_count};
        use crate::emulator::input_borrow::InputBorrow;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_write::{InitDrawingContext, WriterTarget};

        use crate::emulator::input::{InputOwner, InputParser, InputParserHandle, input_parse_screen};

        /// A paneless parser whose replies remain available to the test.
        pub(crate) struct ReplyFixture {
            context: InputParserHandle,
            screen: Screen,
            fixture: EmulatorFixture,
        }

        impl ReplyFixture {
            /// Borrows the fixture's registered parser handle without transferring its lifetime.
            pub(crate) fn context(&self) -> &InputParserHandle {
                &self.context
            }

            /// Borrows the detached screen for assertions about parsed output.
            pub(crate) fn screen(&self) -> &Screen {
                &self.screen
            }

            /// Mutably borrows the detached screen for fixture setup and resizing.
            pub(crate) fn screen_mut(&mut self) -> &mut Screen {
                &mut self.screen
            }

            pub(crate) fn new() -> Self {
                let fixture = EmulatorFixture::new();
                let mut screen = Screen::default();
                screen.init(fixture.screen_resources(), 80, 24, 0);
                let context = capturing_parser(&fixture, InputOwner::default());
                Self {
                    context,
                    screen,
                    fixture,
                }
            }

            pub(crate) fn parse(&mut self, bytes: &[u8]) {
                self.parse_with_callback(bytes, None);
            }

            pub(crate) fn fixture(&self) -> &EmulatorFixture {
                &self.fixture
            }

            pub(crate) fn parse_with_callback(&mut self, bytes: &[u8], callback: Option<InitDrawingContext>) {
                let Self {
                    context,
                    screen,
                    fixture,
                } = self;
                let emulator = fixture.emulator();
                emulator
                    .with_input_parser(context.owner(), |parser| {
                        fixture.with_paneless_input(|input| {
                            input_parse_screen(input, parser, screen, callback, WriterTarget::Detached, bytes)
                        });
                    })
                    .unwrap();
            }

            /// Returns the replies so far and clears the sink for the next step.
            pub(crate) fn replies(&mut self) -> Vec<u8> {
                let emulator = self
                    .fixture
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        ReplyCapture::take_replies,
                    )
                    .unwrap()
            }

            pub(crate) fn with_parser<R>(
                &self,
                access: impl FnOnce(InputBorrow<'_>, &mut InputParser) -> R,
            ) -> R {
                let emulator = self
                    .fixture
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            self.fixture
                                .with_paneless_input(|input| access(input, parser))
                        },
                    )
                    .unwrap()
            }

            /// Explicitly retires the parser before freeing the detached screen.
            ///
            /// # Panics
            /// Panics if the parser is still dispatched or another registration has leaked in this fixture.
            pub(crate) fn free(self) {
                let Self {
                    context,
                    mut screen,
                    fixture,
                } = self;
                fixture.with_paneless_input(|input| context.release(input));
                assert_eq!(parser_count(fixture.emulator()), 0);
                screen.free();
            }
        }
    }
}

/// Writer fixtures, and forwarders to crate-private writer steps that other crates' tests drive directly; each
/// forwarder calls the step it is named after, whose visibility stays as it is.
pub mod screen_write {
    use crate::kernel::cell::{Cell, CellFlags};
    use crate::kernel::colour::Colour;

    use crate::emulator::screen::{Screen, ScreenMode};
    use crate::emulator::screen_write::{DirtyRows, ScreenWriter};

    #[cfg(test)]
    pub(crate) fn default_cell() -> &'static Cell {
        &crate::kernel::cell::GRID_DEFAULT_CELL
    }

    /// Adds one cell to the writer's collected row, as printable input does before a flush.
    pub fn collect_add(writer: &mut ScreenWriter<'_>, cell: &Cell) {
        writer.collect_add(cell);
    }

    /// Ends the current collected run, as a cursor move or a non-printable command does.
    pub fn collect_end(writer: &mut ScreenWriter<'_>) {
        writer.collect_end();
    }

    pub fn mode_set(writer: &mut ScreenWriter<'_>, mode: ScreenMode) {
        writer.mode_set(mode);
    }

    pub fn mode_clear(writer: &mut ScreenWriter<'_>, mode: ScreenMode) {
        writer.mode_clear(mode);
    }

    pub fn scroll_up(writer: &mut ScreenWriter<'_>, count: u32, background: Colour) {
        writer.scroll_up(count, background);
    }

    pub fn clear_line(writer: &mut ScreenWriter<'_>, background: Colour) {
        writer.clear_line(background);
    }

    pub fn clear_start_of_line(writer: &mut ScreenWriter<'_>, background: Colour) {
        writer.clear_start_of_line(background);
    }

    pub fn insert_character(writer: &mut ScreenWriter<'_>, count: u32, background: Colour) {
        writer.insert_character(count, background);
    }

    pub fn delete_character(writer: &mut ScreenWriter<'_>, count: u32, background: Colour) {
        writer.delete_character(count, background);
    }

    /// `DirtyRows::scroll`: records a held scroll of the synchronized region.
    pub fn scroll_dirty_rows(
        rows: &mut DirtyRows,
        height: u32,
        upper: u32,
        lower: u32,
        count: u32,
        background: Colour,
    ) {
        rows.scroll(height, upper, lower, count, background);
    }

    /// Runs one detached write against a fresh screen and returns its cells.
    pub fn render(sx: u32, sy: u32, write: impl FnOnce(&mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
        let fixture = super::EmulatorFixture::new();
        let mut screen = Screen::default();
        screen.init(fixture.screen_resources(), sx, sy, 0);
        fixture.with_writer(|borrow| {
            let mut writer = ScreenWriter::start(borrow, &mut screen);
            write(&mut writer);
            writer.finish();
        });
        let rows = (0..sy)
            .map(|y| {
                (0..sx)
                    .map(|x| {
                        screen
                            .grid()
                            .view_cell(x, y)
                    })
                    .collect()
            })
            .collect();
        screen.free();
        rows
    }

    /// Reads a row without wide-character padding or trailing blanks.
    pub fn row_bytes(row: &[Cell]) -> Vec<u8> {
        let mut text: Vec<u8> = row
            .iter()
            .filter(|cell| {
                !cell
                    .flags
                    .contains(CellFlags::PADDING)
            })
            .flat_map(|cell| {
                cell.character
                    .as_bytes()
                    .iter()
                    .copied()
            })
            .collect();
        while text.last() == Some(&b' ') {
            text.pop();
        }
        text
    }

    #[cfg(test)]
    pub(crate) fn occupied(row: &[Cell]) -> Vec<&Cell> {
        row.iter()
            .filter(|cell| {
                !cell
                    .flags
                    .contains(CellFlags::PADDING)
                    && cell
                        .character
                        .as_bytes()
                        != b" "
            })
            .collect()
    }
}

/// Grid fixtures, and forwarders to the crate-private grid and line steps other crates' tests use to build a scene or
/// read stored metadata; each forwarder calls the method it is named after, whose visibility stays as it is.
pub mod grid {
    use crate::emulator::grid::{Grid, GridFlags, HistoryClock, Line};
    use crate::kernel::cell::Cell;
    use crate::kernel::colour::Colour;
    use crate::platform::text_diagnostics::LoggedCharacterTable;
    use crate::text::width::WidthTable;
    use std::rc::Rc;

    /// Creates an isolated grid through the production constructor without a role root.
    pub fn standalone_grid(width: u32, height: u32, history_limit: u32) -> Grid {
        Grid::new(Rc::default(), Rc::default(), width, height, history_limit)
    }

    /// `Grid::new` with the caller's role tables.
    pub fn new_grid(
        widths: Rc<WidthTable>,
        characters: Rc<LoggedCharacterTable>,
        width: u32,
        height: u32,
        history_limit: u32,
    ) -> Grid {
        Grid::new(widths, characters, width, height, history_limit)
    }

    pub fn grid_flags(grid: &Grid) -> GridFlags {
        grid.grid_flags()
    }

    pub fn set_cell(grid: &mut Grid, x: u32, y: u32, cell: &Cell) {
        grid.set_cell(x, y, cell);
    }

    pub fn set_cells(grid: &mut Grid, x: u32, y: u32, cell: &Cell, text: &[u8]) {
        grid.set_cells(x, y, cell, text);
    }

    pub fn set_padding(grid: &mut Grid, x: u32, y: u32, background: Colour) {
        grid.set_padding(x, y, background);
    }

    pub fn view_set_cell(grid: &mut Grid, x: u32, y: u32, cell: &Cell) {
        grid.view_set_cell(x, y, cell);
    }

    pub fn view_set_cells(grid: &mut Grid, x: u32, y: u32, cell: &Cell, bytes: &[u8]) {
        grid.view_set_cells(x, y, cell, bytes);
    }

    pub fn view_set_padding(grid: &mut Grid, x: u32, y: u32, background: Colour) {
        grid.view_set_padding(x, y, background);
    }

    pub fn scroll_history(grid: &mut Grid, clock: HistoryClock, background: Colour) {
        grid.scroll_history(clock, background);
    }

    pub fn start_prompt(line: &mut Line, column: u16) {
        line.start_prompt(column);
    }

    pub fn start_output(line: &mut Line, column: u16) {
        line.start_output(column);
    }

    pub fn end_output(line: &mut Line, column: u16, status: u8) {
        line.end_output(column, status);
    }
}

/// Forwarders to crate-private screen accessors that other crates' tests use; each calls the method it is named after.
pub mod screen {
    use crate::emulator::screen::{CursorStyle, Screen, ScreenMode};

    pub fn set_cursor_style(screen: &mut Screen, style: CursorStyle) {
        screen.set_cursor_style(style);
    }

    pub fn default_cursor_style(screen: &Screen) -> CursorStyle {
        screen.default_cursor_style()
    }

    pub fn default_mode(screen: &Screen) -> ScreenMode {
        screen.default_mode()
    }

    pub fn set_scroll_region(screen: &mut Screen, upper: u32, lower: u32) {
        screen.set_scroll_region(upper, lower);
    }

    /// Whether the screen holds no pending write lines (`Screen::write_list`, whose element type stays crate-private).
    pub fn write_list_is_empty(screen: &Screen) -> bool {
        screen
            .write_list()
            .is_empty()
    }
}

/// Forwarders to crate-private per-pane screen state that other crates' tests read or set up; each calls the method it
/// is named after.
pub mod pane_screens {
    use crate::emulator::PaneScreens;
    use crate::emulator::pane_screens::ScreenFlags;
    use crate::emulator::pane_settings::PaneSettings;
    use crate::kernel::cell::Cell;
    use crate::runtime::DeadlineDispatchOrder;

    pub fn settings(screens: &PaneScreens) -> PaneSettings {
        screens.settings()
    }

    pub fn flags(screens: &PaneScreens) -> ScreenFlags {
        screens.flags()
    }

    pub fn remove_flags(screens: &mut PaneScreens, flags: ScreenFlags) {
        screens.remove_flags(flags);
    }

    pub fn cached_window_cell(screens: &PaneScreens, active: bool) -> (Cell, u32) {
        screens.cached_window_cell(active)
    }

    pub fn sync_deadline_order(screens: &PaneScreens) -> Option<DeadlineDispatchOrder> {
        screens.sync_deadline_order()
    }

    /// `PaneScreens::sync_dirty_rows_mut`: the rows held until synchronized output ends.
    pub fn sync_dirty_rows(screens: &mut PaneScreens) -> &mut Vec<bool> {
        screens.sync_dirty_rows_mut()
    }
}

/// Forwarders to the crate-private output-port pieces that the port implementation's tests (in other crates) drive:
/// dispatch state, drawing context and span arithmetic; each calls the item it is named after.
pub mod screen_output {
    use crate::emulator::drawing_context::DrawingContext;
    use crate::emulator::screen_output::ScreenOutput;
    use crate::emulator::screen_write::{WriterScreen, WriterTarget};
    use crate::emulator::writer_dispatch_state::WriterDispatchState;
    use crate::kernel::colour::Colour;
    use crate::kernel::geometry::Point;
    use crate::kernel::model_key::PaneKey;
    use std::ops::Range;

    pub fn visible_width(ranges: &[Range<u32>]) -> u32 {
        crate::emulator::screen_output::visible_width(ranges)
    }

    pub fn clear_with(context: &mut DrawingContext, background: Colour) {
        context.clear_with(background);
    }

    pub fn window_offset(context: &DrawingContext) -> Point<i32> {
        context.window_offset()
    }

    /// `WriterDispatchState::for_pane`.
    pub fn dispatch_for_pane(pane: PaneKey) -> WriterDispatchState {
        WriterDispatchState::for_pane(pane)
    }

    /// `WriterDispatchState::for_callback`.
    pub fn dispatch_for_callback(
        initialize: Option<fn(WriterTarget, &mut DrawingContext)>,
        target: WriterTarget,
    ) -> WriterDispatchState {
        WriterDispatchState::for_callback(initialize, target)
    }

    pub fn initialize(
        state: &mut WriterDispatchState,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        state.initialize(host, screen, context, is_sync, check_obscured);
    }

    pub fn pane_is_obscured(state: &mut WriterDispatchState, host: &dyn ScreenOutput) -> bool {
        state.pane_is_obscured(host)
    }

    pub fn send_sync_scroll(
        state: &mut WriterDispatchState,
        host: &dyn ScreenOutput,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        count: u32,
    ) {
        state.send_sync_scroll(host, screen, context, count);
    }
}

/// Forwarder to the crate-private hyperlink registry constructor.
pub mod hyperlinks {
    use crate::emulator::hyperlinks::{HyperlinkStore, Hyperlinks};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// `Hyperlinks::new`: a registry in `store`.
    pub fn new_hyperlinks(store: Rc<RefCell<HyperlinkStore>>) -> Hyperlinks {
        Hyperlinks::new(store)
    }
}
