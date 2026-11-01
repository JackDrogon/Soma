//! Shared emulator fixtures for input parsing, screen writing and isolated grids.

/// Root-free role resources for detached screen writers and paneless input parsers.
pub(crate) mod fixture {
    use std::cell::RefCell;
    use std::rc::Rc;

    use soma_buffer::paste_store::BufferState;
    use soma_deadline::deadline_state::DeadlineState;
    use soma_kernel::geometry::Point;
    use soma_kernel::key::key::Key;
    use soma_kernel::model_key::PaneKey;
    use soma_kernel::option_choices::{
        AllowPassthrough, CursorStyleChoice, ExtendedKeys, ExtendedKeysFormat, GetClipboard, SetClipboard,
    };
    use soma_platform::text_diagnostics::LoggedCharacterTable;
    use soma_process::process_state::ProcessState;
    use soma_slots::slot_map::SlotMap;
    use soma_text::width::width_table::WidthTable;

    use crate::drawing_context::DrawingContext;
    use crate::emulator_settings::EmulatorSettings;
    use crate::emulator_state::EmulatorState;
    use crate::grid::history_clock::HistoryClock;
    use crate::hyperlinks::HyperlinkStore;
    use crate::input_borrow::InputBorrow;
    use crate::pane_screen_store::PaneScreenStore;
    use crate::pane_screens::PaneScreens;
    use crate::pane_settings::PaneSettings;
    use crate::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
    use crate::screen_resources::ScreenResources;
    use crate::screen_write::writer_screen::WriterScreen;
    use crate::style_links::StyleHyperlinkStore;
    use crate::writer_borrow::WriterBorrow;
    use crate::writer_dispatch_state::WriterDispatchState;

    /// The option schema's emulator defaults, as an empty role starts with them; mux pins the equality.
    pub(crate) fn default_settings() -> EmulatorSettings {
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
    pub(crate) struct EmulatorFixture {
        widths: Rc<WidthTable>,
        characters: Rc<LoggedCharacterTable>,
        hyperlink_store: Rc<RefCell<HyperlinkStore>>,
        style_links: StyleHyperlinkStore,
        screens: PaneScreenStore,
        emulator: EmulatorState,
        deadlines: DeadlineState,
        process: ProcessState,
        buffers: BufferState,
        panes: RefCell<SlotMap<PaneKey, ()>>,
    }

    impl EmulatorFixture {
        /// Fresh role resources and stores with the schema default settings.
        pub(crate) fn new() -> Self {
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
                panes: RefCell::default(),
            }
        }

        /// Borrows the fixture-owned parser registry and emulator settings.
        pub(crate) fn emulator(&self) -> &EmulatorState {
            &self.emulator
        }

        /// Borrows the companion screen store populated by fixture pane registration.
        pub(crate) fn screens(&self) -> &PaneScreenStore {
            &self.screens
        }

        /// Borrows the fixture's timer state for scheduling and expiry assertions.
        pub(crate) fn deadlines(&self) -> &DeadlineState {
            &self.deadlines
        }

        /// Borrows paste-buffer storage used by clipboard input sequences.
        pub(crate) fn buffers(&self) -> &BufferState {
            &self.buffers
        }

        /// Shares the display-width policy used by all screens in this fixture.
        pub(crate) fn widths(&self) -> &Rc<WidthTable> {
            &self.widths
        }

        /// Shares the packed-character table and diagnostics used by fixture grids.
        pub(crate) fn characters(&self) -> &Rc<LoggedCharacterTable> {
            &self.characters
        }

        /// Shares the backing store from which fixture screens allocate hyperlink registries.
        pub(crate) fn hyperlink_store(&self) -> &Rc<RefCell<HyperlinkStore>> {
            &self.hyperlink_store
        }

        /// Borrows the role's `link=` URI registry for styled drawing fixtures.
        pub(crate) fn style_links(&self) -> &StyleHyperlinkStore {
            &self.style_links
        }

        /// Shares this role's resources and the current extended-keys setting, as a pane or mode screen receives them.
        pub(crate) fn screen_resources(&self) -> ScreenResources {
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
        pub(crate) fn history_clock(&self) -> HistoryClock {
            HistoryClock {
                current_time: 0,
                start_time_seconds: 0,
            }
        }

        /// Registers screens for a fresh pane key with the current window settings, as model registration does.
        ///
        /// # Panics
        /// Panics if the key is already registered, which a newly issued key cannot be.
        pub(crate) fn register_pane(&self) -> PaneKey {
            let key = self
                .panes
                .borrow_mut()
                .insert(());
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
        pub(crate) fn with_writer<R>(&self, write: impl FnOnce(WriterBorrow<'_>) -> R) -> R {
            self.with_writer_output(&DetachedOutput, write)
        }

        /// Lends the same writer resources with an output service supplied by the test.
        fn with_writer_output<R>(
            &self,
            output: &dyn ScreenOutput,
            write: impl FnOnce(WriterBorrow<'_>) -> R,
        ) -> R {
            write(WriterBorrow::new(
                &self.screens,
                &self.emulator,
                &self.deadlines,
                output,
                self.history_clock(),
                None,
            ))
        }

        /// Lends parser inputs for parsers created without a pane owner.
        pub(crate) fn with_paneless_input<R>(&self, parse: impl FnOnce(InputBorrow<'_>) -> R) -> R {
            self.with_input_output(&DetachedOutput, parse)
        }

        /// Injects output for input scenarios that never query pane presentation.
        pub(crate) fn with_input_output<R>(
            &self,
            output: &dyn ScreenOutput,
            parse: impl FnOnce(InputBorrow<'_>) -> R,
        ) -> R {
            self.with_writer_output(output, |writer| {
                parse(InputBorrow::paneless(&self.emulator, writer, &self.process, &self.buffers))
            })
        }
    }

    impl Default for EmulatorFixture {
        fn default() -> Self {
            Self::new()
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

/// Parser fixtures for capturing terminal replies.
pub(crate) mod input {
    use soma_deadline::deadline_owner;

    use crate::emulator_state;

    /// Redirects parser replies into an in-memory test sink instead of the terminal.
    pub(crate) trait ReplyCapture {
        /// Enables capture with an empty sink, discarding any previously captured bytes.
        fn capture(&mut self);
        /// Drains captured bytes in reply order, leaving capture enabled for subsequent input.
        fn take_replies(&mut self) -> Vec<u8>;
    }

    /// Counts registrations directly from the parser store at a use-case boundary.
    /// Panics if a parser is currently being dispatched.
    pub(crate) fn parser_count(emulator: &emulator_state::EmulatorState) -> usize {
        let next = emulator.next_input_owner();
        (1..next)
            .filter(|&id| {
                emulator
                    .with_input_parser(deadline_owner::InputDeadlineOwner::new(id).unwrap(), |_| ())
                    .is_some()
            })
            .count()
    }

    #[cfg(test)]
    use crate::input as emulator_input;

    /// Registers a paneless parser whose replies remain available to the test.
    #[cfg(test)]
    pub(crate) fn capturing_parser(
        fixture: &super::fixture::EmulatorFixture,
        owner: emulator_input::parser::input_parser::InputOwner,
    ) -> emulator_input::parser::input_parser_handle::InputParserHandle {
        let handle = fixture.with_paneless_input(|input| {
            emulator_input::parser::input_parser_handle::InputParserHandle::new(input, owner)
        });
        fixture
            .emulator()
            .with_input_parser(handle.owner(), ReplyCapture::capture)
            .unwrap();
        handle
    }

    #[cfg(test)]
    pub(crate) mod corpus {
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
    pub(crate) mod fixtures {
        use super::super::fixture::EmulatorFixture;
        use super::{ReplyCapture, capturing_parser, parser_count};
        use crate::input::parser::input_parser::{InputOwner, InputParser};
        use crate::input::parser::input_parser_handle::InputParserHandle;
        use crate::input::parser::pane::input_parse_screen;
        use crate::input_borrow::InputBorrow;
        use crate::screen::screen::Screen;
        use crate::screen_write::target::{InitDrawingContext, WriterTarget};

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

/// Detached writer fixtures for this crate's rendering tests.
pub(crate) mod screen_write {
    use soma_kernel::cell::{Cell, CellFlags};

    use crate::screen::screen::Screen;
    use crate::screen_write::screen_writer::ScreenWriter;

    #[cfg(test)]
    pub(crate) fn default_cell() -> &'static Cell {
        use soma_kernel::cell;
        &cell::GRID_DEFAULT_CELL
    }

    /// Runs one detached write against a fresh screen and returns its cells.
    pub(crate) fn render(sx: u32, sy: u32, write: impl FnOnce(&mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
        let fixture = super::fixture::EmulatorFixture::new();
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
    pub(crate) fn row_bytes(row: &[Cell]) -> Vec<u8> {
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

/// Isolated grids used by this crate's storage and reader tests.
pub(crate) mod grid {
    use std::rc::Rc;

    use crate::grid::grid::Grid;

    /// Creates an isolated grid through the production constructor without a role root.
    pub(crate) fn standalone_grid(width: u32, height: u32, history_limit: u32) -> Grid {
        Grid::new(Rc::default(), Rc::default(), width, height, history_limit)
    }
}
