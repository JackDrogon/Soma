//! Shared emulator fixtures for input parsing, screen writing and isolated grids.

pub(crate) mod input {
    /// Completes sparse fixture option stores, then uses the real maintenance path after direct test edits.
    /// Production commits use `OptionChanges::push`; tests never refresh inside parsing or writing.
    pub(crate) fn refresh_settings(core: &crate::app::core::CoreState) {
        use crate::config::options::{OPTIONS_TABLE, OptionEffects, OptionOwner, OptionScope};
        let mux = core.mux_borrow();
        // Step 1: sparse fixtures install only the options their original behavior test needed.
        for definition in OPTIONS_TABLE {
            if !definition
                .effects
                .contains(OptionEffects::EMULATOR_SETTINGS)
            {
                continue;
            }
            let (owner, store) = if definition
                .scope
                .contains(OptionScope::SERVER)
            {
                (
                    OptionOwner::Global,
                    mux.globals()
                        .global_options(),
                )
            } else {
                (
                    OptionOwner::GlobalWindow,
                    mux.globals()
                        .global_window_options(),
                )
            };
            let missing = core
                .options(owner)
                .with_entry(
                    definition
                        .name
                        .as_bytes(),
                    |entry| entry.is_none(),
                );
            if missing {
                store
                    .borrow_mut()
                    .set_default(definition, None);
            }
        }
        // Step 2: publish through the same global and per-pane fan-out as a production option commit.
        crate::server::option_changes::OptionChanges::new(core.server_borrow()).refresh_emulator_settings();
    }

    /// Test output fixtures may flush collected input through their own `ScreenOutput` implementation.
    pub(crate) trait PendingInput {
        fn parse_collecting(
            &mut self,
            input: crate::emulator::input_borrow::InputBorrow<'_>,
            writer: &mut crate::emulator::screen_write::ScreenWriter<'_>,
            bytes: &[u8],
        );
    }

    pub(crate) trait ReplyCapture {
        fn capture(&mut self);
        fn take_replies(&mut self) -> Vec<u8>;
    }

    /// Registers a parser whose replies are retained for deterministic byte assertions.
    ///
    /// # Panics
    /// Panics if registration identities or deadline orders are exhausted.
    pub(crate) fn reply_parser(
        core: &crate::app::core::CoreState,
        owner: crate::emulator::input::InputOwner,
    ) -> crate::emulator::input::InputParserHandle {
        let handle = core
            .server_borrow()
            .with_input(None, |input| crate::emulator::input::InputParserHandle::new(input, owner));
        let emulator = core
            .ui_borrow()
            .emulator();
        emulator
            .with_input_parser(handle.owner(), ReplyCapture::capture)
            .unwrap();
        handle
    }

    /// Counts live parser registrations, including owners no longer held by a pane or mode.
    ///
    /// # Panics
    /// Panics if a parser is currently being dispatched; call only at use-case boundaries.
    pub(crate) fn registered_parser_count(core: &crate::app::core::CoreState) -> usize {
        core.server_borrow()
            .with_input(None, |input| parser_count(input.emulator()))
    }

    /// Counts registrations directly from the parser store at a use-case boundary.
    /// Panics if a parser is currently being dispatched.
    pub(crate) fn parser_count(emulator: &crate::emulator::emulator_state::EmulatorState) -> usize {
        let next = emulator.next_input_owner();
        (1..next)
            .filter(|&id| {
                emulator
                    .with_input_parser(crate::runtime::InputDeadlineOwner::new(id).unwrap(), |_| ())
                    .is_some()
            })
            .count()
    }
    pub(in crate::emulator) use corpus::{CorpusDigest, each_concatenation, each_sequence, each_string};
    pub(crate) use fixtures::{PaneFixture, ReplyFixture};

    #[cfg(test)]
    mod corpus {
        //! Edge tables and full-corpus digests frozen from the replaced C-shaped
        //! parsers on Linux x86_64 GNU. Corpus order and output framing are part
        //! of each digest; hostile inputs also exercise the integrated parser.

        use std::fmt::Debug;

        /// Newline-delimited Debug outputs retain every result in the frozen corpus.
        pub(in crate::emulator) struct CorpusDigest {
            hash: u64,
            cases: usize,
        }

        impl CorpusDigest {
            pub(in crate::emulator) fn new() -> Self {
                Self {
                    hash: 0xcbf2_9ce4_8422_2325,
                    cases: 0,
                }
            }

            pub(in crate::emulator) fn record(&mut self, output: impl Debug) {
                for byte in format!("{output:?}\n").bytes() {
                    // FNV-1a multiplication is modular by definition.
                    self.hash = (self.hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
                }
                self.cases += 1;
            }

            pub(in crate::emulator) fn assert_frozen(self, cases: usize, hash: u64) {
                assert_eq!((self.cases, self.hash), (cases, hash), "frozen C oracle corpus");
            }
        }

        /// Calls `visit` with every sequence of up to `max_length` indexes
        /// below `count`, the empty one included.
        pub(in crate::emulator) fn each_sequence(
            count: usize,
            max_length: usize,
            visit: &mut impl FnMut(&[usize]),
        ) {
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
        pub(in crate::emulator) fn each_string(
            alphabet: &[u8],
            max_length: usize,
            visit: &mut impl FnMut(&[u8]),
        ) {
            each_sequence(alphabet.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .map(|&index| alphabet[index])
                    .collect();
                visit(&text);
            });
        }

        /// Every concatenation of up to `max_length` tokens.
        pub(in crate::emulator) fn each_concatenation(
            tokens: &[&[u8]],
            max_length: usize,
            visit: &mut impl FnMut(&[u8]),
        ) {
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
        use crate::app::CoreOwner;
        use crate::app::core::CoreState;
        use crate::app::role::server::tests::message::MessageFixture;
        use crate::config::options::OptionDef;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_write::{InitDrawingContext, WriterTarget};

        use crate::emulator::input::{InputOwner, InputParser, InputParserHandle, input_parse_screen};

        pub(crate) mod pane_fixture {
            use super::*;
            use crate::client::test_support::register_test_client_with_flags_and_session;
            use crate::config::options::{OPTIONS_TABLE, OptionScope};
            use crate::emulator::test_support::screen_write::ScreenOptions;
            use crate::kernel::client_flags::ClientFlags;
            use crate::kernel::geometry::Size;
            use crate::kernel::model_key::{ClientKey, PaneKey};
            use crate::mux::session::SessionInit;
            use crate::server::terminal_viewport;
            use crate::tty::term::TermCaps;
            use crate::tty::test_support;
            use std::fs::{File, OpenOptions};
            use std::io::{Read, Seek, SeekFrom, Write};

            /// A real pane, layout and attached clients with deterministic terminal capabilities.
            pub(crate) struct PaneFixture {
                options: ScreenOptions,
                pane: PaneKey,
                clients: Vec<ClientKey>,
                output: Vec<File>,
            }

            impl PaneFixture {
                pub(crate) fn new(client_count: usize) -> Self {
                    let options = ScreenOptions::install();
                    let core = options.core();
                    let mux = core.mux_borrow();
                    let globals = mux.globals();
                    let server = core.server_borrow();
                    for definition in OPTIONS_TABLE {
                        // Command defaults parse aliases and would re-enter the borrowed option store.
                        if definition
                            .kind
                            .is_command()
                        {
                            continue;
                        }
                        let store = if definition
                            .scope
                            .contains(OptionScope::SERVER)
                        {
                            globals.global_options()
                        } else if definition
                            .scope
                            .contains(OptionScope::SESSION)
                        {
                            globals.global_session_options()
                        } else {
                            globals.global_window_options()
                        };
                        store
                            .borrow_mut()
                            .set_default(definition, None);
                    }
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_number(b"status", 0);
                    let window = crate::server::window_lifecycle::create_window(server, 20, 5, 0, 0);
                    let pane = crate::server::pane_create::add_pane(server, window, None, 0, Default::default());
                    crate::server::layout_fix::init(server, window, pane);
                    let session = crate::server::session_lifecycle::create_session(
                        server,
                        SessionInit {
                            prefix: None,
                            name: Some(b"input-fixture"),
                            cwd: None,
                            environment: Box::default(),
                            options: Box::new(crate::config::options::OptionStore::new(Some(
                                OptionScope::SESSION,
                            ))),
                            termios: None,
                        },
                    );
                    let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                    let clients: Vec<_> = (0..client_count)
                        .map(|_| {
                            let key = register_test_client_with_flags_and_session(
                                core,
                                b"input-fixture",
                                ClientFlags::TERMINAL,
                                Some(session),
                            );
                            let mut term = Box::new(TermCaps::new(b"test", None));
                            for capability in [
                                b"cup=C%i%p1%d;%p2%d;".as_slice(),
                                b"el=E",
                                b"sgr0=Z",
                                b"setaf=F%p1%d;",
                                b"Sync=S%p1%d;",
                                b"smcup=A",
                                b"rmcup=a",
                            ] {
                                term.apply(capability, false);
                            }
                            core.client_borrow()
                                .with_clients_mut(|clients| {
                                    let client = clients
                                        .client_mut(key)
                                        .unwrap();
                                    let tty = client.tty_mut();
                                    tty.set_size(
                                        Size {
                                            width: 20,
                                            height: 5,
                                        },
                                        tty.cell_pixels(),
                                    );
                                    tty.install_term(term);
                                });
                            // The viewport covers the whole terminal; the redraw it requests has already run.
                            terminal_viewport::update_client(server, key);
                            core.client_borrow()
                                .with_clients_mut(|clients| {
                                    clients
                                        .client_mut(key)
                                        .unwrap()
                                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                                });
                            key
                        })
                        .collect();
                    let parser =
                        crate::emulator::test_support::input::reply_parser(core, InputOwner::Pane(pane));
                    mux.with_registry_and_screens_mut(|registry, screens| {
                        let previous = screens
                            .get_mut(pane)
                            .unwrap()
                            .install_input_parser(parser);
                        assert!(previous.is_none());
                        let pane = registry
                            .pane_mut(pane)
                            .unwrap();
                        screens
                            .get_mut(pane.model_key())
                            .unwrap()
                            .remove_flags(crate::emulator::pane_screens::ScreenFlags::REDRAW);
                    });
                    let directory = std::path::Path::new(env!("SOMA_REPO_ROOT")).join("_ref/tmp");
                    std::fs::create_dir_all(&directory).expect("TTY fixture output directory");
                    let output = (0..client_count)
                        .map(|index| {
                            let path = directory.join(format!("pane-tty-{}-{index}.log", std::process::id()));
                            let mut options = OpenOptions::new();
                            options
                                .create_new(true)
                                .read(true)
                                .write(true);
                            let file = options
                                .open(&path)
                                .expect("TTY fixture output file");
                            std::fs::remove_file(path).expect("unlink owned TTY fixture output");
                            file
                        })
                        .collect();
                    Self {
                        options,
                        pane,
                        clients,
                        output,
                    }
                }

                pub(crate) fn core(&self) -> &CoreOwner {
                    self.options
                        .core()
                }
                pub(crate) fn pane(&self) -> PaneKey {
                    self.pane
                }

                pub(crate) fn parse(&self, bytes: &[u8]) {
                    crate::server::pane_input::parse_buffer(
                        self.core()
                            .server_borrow(),
                        self.pane,
                        bytes,
                    );
                }

                pub(crate) fn replies(&self) -> Vec<u8> {
                    let core = self.core();
                    let owner = core
                        .mux_borrow()
                        .with_registry_and_screens(|_, screens| {
                            screens
                                .get(self.pane)
                                .unwrap()
                                .input_parser_owner()
                                .unwrap()
                        });
                    let emulator = core
                        .ui_borrow()
                        .emulator();
                    emulator
                        .with_input_parser(
                            owner,
                            crate::emulator::test_support::input::ReplyCapture::take_replies,
                        )
                        .unwrap()
                }

                pub(crate) fn tty_bytes(&self, index: usize) -> Vec<u8> {
                    let written = test_support::tty_bytes(self.core(), self.clients[index]);
                    // Preserve the fixture's cumulative transcript even though the real transport drains its queue.
                    let mut output = &self.output[index];
                    output
                        .seek(SeekFrom::End(0))
                        .expect("append TTY transcript");
                    output
                        .write_all(&written)
                        .expect("record written TTY bytes");
                    output
                        .rewind()
                        .expect("rewind TTY transcript");
                    let mut bytes = Vec::new();
                    output
                        .read_to_end(&mut bytes)
                        .expect("read TTY transcript");
                    bytes
                }
            }

            impl Drop for PaneFixture {
                fn drop(&mut self) {
                    let core = self
                        .options
                        .core();
                    let before = super::super::registered_parser_count(core);
                    let parser = core
                        .mux_borrow()
                        .with_registry_and_screens_mut(|_, screens| {
                            screens
                                .get_mut(self.pane)
                                .unwrap()
                                .take_input_parser()
                        });
                    let expected = before - usize::from(parser.is_some());
                    if let Some(parser) = parser {
                        core.server_borrow()
                            .with_input(Some(self.pane), |input| parser.release(input));
                    }
                    assert_eq!(super::super::registered_parser_count(core), expected);
                    for &client in &self.clients {
                        let owner = core
                            .client_borrow()
                            .with_clients_mut(|clients| {
                                assert!(clients.detach_client(client));
                                assert_eq!(clients.unpin_client(client), Ok(0));
                                clients
                                    .remove_client(client)
                                    .unwrap()
                            });
                        drop(owner);
                    }
                }
            }
        }

        pub(crate) use pane_fixture::PaneFixture;

        /// A paneless parser whose replies remain available to the test.
        pub(crate) struct ReplyFixture {
            context: InputParserHandle,
            screen: Screen,
            /// Exclusive use of the process-wide server options every screen reads.
            _options: MessageFixture,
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
                let options = MessageFixture::new(1000);
                let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
                let globals = options
                    .core()
                    .mux_borrow()
                    .globals();
                let global_options = globals.global_options();
                global_options
                    .borrow_mut()
                    .set_default(definition, None);

                let mut screen = Screen::default();
                screen.init(
                    options
                        .core()
                        .ui_borrow()
                        .screen_resources(),
                    80,
                    24,
                    0,
                );
                let context =
                    crate::emulator::test_support::input::reply_parser(options.core(), InputOwner::default());
                Self {
                    context,
                    screen,
                    _options: options,
                }
            }

            pub(crate) fn parse(&mut self, bytes: &[u8]) {
                self.parse_with_callback(bytes, None);
            }

            pub(crate) fn core(&self) -> &CoreOwner {
                self._options
                    .core()
            }

            pub(crate) fn parse_with_callback(&mut self, bytes: &[u8], callback: Option<InitDrawingContext>) {
                let core = self
                    ._options
                    .core();
                let emulator = core
                    .ui_borrow()
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            core.server_borrow()
                                .with_input(None, |input| {
                                    input_parse_screen(
                                        input,
                                        parser,
                                        &mut self.screen,
                                        callback,
                                        WriterTarget::Detached,
                                        bytes,
                                    )
                                });
                        },
                    )
                    .unwrap();
            }

            /// Returns the replies so far and clears the sink for the next step.
            pub(crate) fn replies(&mut self) -> Vec<u8> {
                let emulator = self
                    .core()
                    .ui_borrow()
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        crate::emulator::test_support::input::ReplyCapture::take_replies,
                    )
                    .unwrap()
            }

            pub(crate) fn with_parser<R>(&self, access: impl FnOnce(&CoreState, &mut InputParser) -> R) -> R {
                let core = self.core();
                let emulator = core
                    .ui_borrow()
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| access(core, parser),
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
                    _options,
                } = self;
                let core = _options.core();
                core.server_borrow()
                    .with_input(None, |input| context.release(input));
                assert_eq!(super::registered_parser_count(core), 0);
                screen.free();
            }
        }
    }
}

pub(crate) mod screen_write {
    use crate::app::role::server::tests::message::MessageFixture;
    use crate::config::options::OptionDef;
    use crate::emulator::screen::Screen;
    use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};

    use crate::emulator::screen_write::ScreenWriter;

    /// Exclusive use of the process-wide message log needed by screen tests.
    pub(crate) struct ScreenOptions {
        _log: MessageFixture,
    }

    impl ScreenOptions {
        pub(crate) fn install() -> Self {
            let log = MessageFixture::new(1000);
            let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
            let globals = log
                .core()
                .mux_borrow()
                .globals();
            let global_options = globals.global_options();
            global_options
                .borrow_mut()
                .set_default(definition, None);
            Self {
                _log: log,
            }
        }

        pub(crate) fn core(&self) -> &crate::app::CoreOwner {
            self._log
                .core()
        }
    }

    pub(crate) fn default_cell() -> &'static Cell {
        &GRID_DEFAULT_CELL
    }

    /// Runs one write against a fresh screen and returns its cells.
    pub(crate) fn render(sx: u32, sy: u32, write: impl FnOnce(&mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
        render_with_core(sx, sy, |_, writer| write(writer))
    }

    /// Lends fixture inputs explicitly to drawing tests that need more than screen writing.
    pub(crate) fn render_with_core(
        sx: u32,
        sy: u32,
        write: impl FnOnce(&crate::app::core::CoreState, &mut ScreenWriter<'_>),
    ) -> Vec<Vec<Cell>> {
        let _options = ScreenOptions::install();
        let mut screen = Screen::default();
        screen.init(
            _options
                .core()
                .ui_borrow()
                .screen_resources(),
            sx,
            sy,
            0,
        );
        _options
            .core()
            .ui_borrow()
            .with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut screen);
                write(_options.core(), &mut writer);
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

pub(crate) mod grid {
    use crate::emulator::grid::Grid;
    use std::rc::Rc;

    /// Creates an isolated grid through the production constructor without a role root.
    pub(crate) fn standalone_grid(width: u32, height: u32, history_limit: u32) -> Grid {
        Grid::new(Rc::default(), Rc::default(), width, height, history_limit)
    }
}
