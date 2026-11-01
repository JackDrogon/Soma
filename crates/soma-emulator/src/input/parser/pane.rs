use soma_kernel::model_key::PaneKey;
use soma_kernel::option_choices::ExtendedKeys;
use soma_kernel::pane_id::PaneId;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use super::input_parser::{InputFlags, InputParser, Suspend};
use super::input_state::InputState;
use crate::input_borrow::InputBorrow;
use crate::input_effects::InputEffects;
use crate::pane_facts::PaneFacts;
use crate::screen_write::screen_writer::ScreenWriter;
use crate::screen_write::target::{InitDrawingContext, WriterTarget};
use crate::screen_write::writer_screen::WriterScreen;
use crate::writer_borrow::WriterBorrow;

/// Resets a pane's screen, cell and pending sequence without retaining a registry borrow across output.
///
/// # Panics
/// Panics if the pane or its parser is absent, or the parser is already being dispatched.
pub fn input_reset_pane(input: InputBorrow<'_>, pane: PaneKey) {
    let screens = input
        .writer()
        .screens();
    let owner = screens
        .with_pane(pane, |screens| screens.input_parser_owner())
        .flatten()
        .expect("reset pane parser is registered");
    let mode_active = input
        .writer()
        .pane()
        .expect("pane facts were supplied")
        .mode_active;
    let extended_keys = input
        .emulator()
        .settings()
        .extended_keys
        == ExtendedKeys::Always;
    // Step 1: reset the screen before clearing pending sequence state, as in input_reset().
    input
        .emulator()
        .with_input_parser(owner, |parser| {
            parser.reset_cell();
            let mut writer = input_pane_writer(input.writer(), pane, mode_active);
            writer.reset(extended_keys);
            writer.finish();
            parser.set_writer(writer.into_state());
            // Step 2: retire the old sequence only after screen output has finished.
            parser.clear(input);
            parser.set_state_without_handlers(InputState::Ground);
            parser.set_flags(InputFlags::empty());
        })
        .expect("reset parser is registered");
}

/// A writer on the pane's own screen; it only redraws the pane when no mode
/// covers it.
///
/// # Panics
/// Panics if the pane's base screen is absent or already taken by another writer.
fn input_pane_writer(writer: WriterBorrow<'_>, pane: PaneKey, mode_active: bool) -> ScreenWriter<'_> {
    if !mode_active {
        return ScreenWriter::start_moved(writer, pane);
    }
    let screen = writer
        .screens()
        .take_base(pane);
    ScreenWriter::start(
        writer,
        WriterScreen::Moved {
            store: writer.screens(),
            pane,
            screen: Some(screen),
        },
    )
}

/// Writes the parser half of `input_parse_buffer()` after the server commits and delivers activity.
/// The caller supplies identity and current model facts; no store borrow may be held.
/// On suspension, repair layout and call again even if all bytes were consumed: mode parameters may remain.
/// Effects are appended in sequence order and must be executed only after the whole batch returns.
///
/// # Panics
/// Panics if a live pane has no parser, or its parser is absent or already being dispatched.
pub fn input_parse_buffer(
    input: InputBorrow<'_>,
    pane: PaneKey,
    id: PaneId,
    bytes: &[u8],
    facts: PaneFacts,
    effects: &mut InputEffects,
) -> (usize, Option<Suspend>) {
    let input = input.for_pane(facts);
    let byte_count = bytes.len();
    // Step 1: resolve the parser after the caller has delivered activity and sampled the live mode.
    let Some(owner) = input
        .writer()
        .screens()
        .with_pane(pane, |screens| {
            screens
                .input_parser_owner()
                .expect("input pane has no parser")
        })
    else {
        return (bytes.len(), None);
    };
    let mode_active = facts.mode_active;
    input
        .emulator()
        .with_input_parser(owner, |parser| {
            let mut writer = input_pane_writer(input.writer(), pane, mode_active);
            writer.reuse_buffers(parser.writer_mut());
            soma_platform::log_debug!(
                "input_parse_buffer: %{} {}, {byte_count} bytes: {}",
                id.get(),
                LogBytes::new(
                    parser
                        .state()
                        .name()
                        .as_bytes()
                ),
                // C printed the bytes with `%.*s`, which stops at a NUL.
                LogBytes::new(c_string_bytes(bytes)),
            );
            // Step 2: parse after the original debug line, then finish and retain reusable writer buffers.
            let result = parser.parse(input, &mut writer, bytes, Some(facts), effects);
            writer.finish();
            parser.set_writer(writer.into_state());
            result
        })
        .expect("input parser is registered")
}

/// Port of `input_parse_screen()`: parses nonempty bytes into the supplied screen and finishes its writer.
/// Requires a paneless parser. The callback keeps its output route; empty bytes never start a writer.
///
/// # Panics
/// Panics in debug builds if paneless parsing produces an effect, or if writer/parser invariants fail.
pub fn input_parse_screen<'a>(
    input: InputBorrow<'a>,
    parser: &mut InputParser,
    screen: impl Into<WriterScreen<'a>>,
    callback: Option<InitDrawingContext>,
    target: WriterTarget,
    bytes: &[u8],
) {
    if bytes.is_empty() {
        return;
    }
    // Step 1: select the supplied screen and callback before dispatching any input actions.
    let mut writer = ScreenWriter::start_callback(input.writer(), screen, callback, target);
    let mut effects = InputEffects::new();
    let (_, suspend) = parser.parse(input, &mut writer, bytes, None, &mut effects);
    debug_assert!(suspend.is_none(), "paneless parser suspended");
    debug_assert!(effects.is_empty(), "paneless parser produced effects");
    // Step 2: finish output before retaining reusable writer buffers for the next parse.
    writer.finish();
    parser.set_writer(writer.into_state());
}

#[cfg(test)]
mod tests {
    mod screen_boundaries {
        use crate::input_effects::InputEffects;
        use crate::screen_write::screen_writer::ScreenWriter;
        use crate::test_fixtures::input::fixtures::ReplyFixture;

        /// Pane-only sequences on a detached screen leave the caller's effect buffer empty.
        #[test]
        fn paneless_bell_title_and_shell_marks_produce_no_effects() {
            use soma_runtime::runtime_startup;

            use crate::screen;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            // Exercise the public screen entry and its local empty-buffer assertion first.
            let bytes = b"\x07\x1b]2;title\x07\x1b]133;A\x07\x1b]133;C\x07\x1b]133;D;3\x07";
            fixture.parse(bytes);
            fixture.with_parser(|input, parser| {
                let mut screen = screen::screen::Screen::default();
                screen.init(
                    fixture
                        .fixture()
                        .screen_resources(),
                    20,
                    5,
                    0,
                );
                let mut effects = InputEffects::new();
                {
                    let mut writer = ScreenWriter::start(input.writer(), &mut screen);
                    parser.parse(input, &mut writer, bytes, None, &mut effects);
                    writer.finish();
                }
                assert!(effects.is_empty(), "paneless input leaked effects");
                screen.free();
            });
            fixture.free();
        }

        /// Given split alternate-screen sequences and cursor queries, when parsed,
        /// then each query sees the screen selected immediately before it.
        #[test]
        fn split_alternate_screen_preserves_cursor_reply_order() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"base\x1b[6n\x1b[?104");

            // When
            fixture.parse(b"9hALT\x1b[6n\x1b[?1049l\x1b[6n");

            // Then
            assert_eq!(fixture.replies(), b"\x1b[1;5R\x1b[1;8R\x1b[1;5R");
            assert!(
                fixture
                    .screen()
                    .saved_grid()
                    .is_none(),
                "alternate screen is still selected"
            );
            let cell = fixture
                .screen()
                .grid()
                .view_cell(0, 0);
            assert_eq!(
                cell.character
                    .as_bytes(),
                b"b"
            );
            fixture.free();
        }

        /// Given a UTF-8 lead byte split by reads, when parsing resumes,
        /// then the completed character precedes the cursor reply without losing bytes.
        #[test]
        fn split_utf8_finishes_before_a_cursor_query() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            fixture.parse(b"\xe4\xb8");

            // When
            fixture.parse(b"\x96\x1b[6n");

            // Then
            assert_eq!(fixture.replies(), b"\x1b[1;3R");
            assert_eq!(
                fixture
                    .screen()
                    .grid()
                    .view_cell(0, 0)
                    .character
                    .as_bytes(),
                "世".as_bytes()
            );
            fixture.free();
        }
    }

    mod input_allocation {
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;

        use crate::input::parser::input_parser::InputOwner;
        use crate::input::parser::input_parser_handle::InputParserHandle;
        use crate::input::parser::input_request::InputRequestKind;
        use crate::input::parser::reply_dispatch::ReplyDispatch;
        use crate::test_fixtures::fixture::EmulatorFixture;
        use crate::test_fixtures::input::parser_count;

        #[test]
        fn input_parser_unregisters_on_explicit_release() {
            let fixture = EmulatorFixture::new();
            let parser =
                fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let owner = parser.owner();
            let emulator = fixture.emulator();
            assert_eq!(emulator.with_input_parser(owner, |_| ()), Some(()));
            fixture.with_paneless_input(|input| parser.release(input));
            assert_eq!(parser_count(emulator), 0);
            assert_eq!(emulator.with_input_parser(owner, |_| ()), None);
        }

        #[test]
        fn input_request_queue_lifecycle_preserves_order_and_deadline_cleanup() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let fixture = EmulatorFixture::new();
            let handle =
                fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
            let owner = DeadlineOwner::Input(handle.owner());

            let emulator = fixture.emulator();
            emulator
                .with_input_parser(handle.owner(), |input| {
                    let first = fixture.with_paneless_input(|borrow| {
                        ReplyDispatch::new(borrow, input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE)
                    });
                    let middle = fixture.with_paneless_input(|borrow| {
                        ReplyDispatch::new(borrow, input).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                    });
                    let last = fixture.with_paneless_input(|borrow| {
                        ReplyDispatch::new(borrow, input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE)
                    });
                    assert_eq!(
                        input
                            .queue()
                            .len(),
                        3
                    );
                    assert_eq!(input.first_request_id(), Some(first));
                    let deadlines = fixture.deadlines();
                    assert!(deadlines.is_armed(owner, DeadlineKind::InputRequest));

                    fixture.with_paneless_input(|borrow| input.remove_request(borrow, middle));
                    assert_eq!(
                        input
                            .queue()
                            .len(),
                        2
                    );
                    assert_eq!(input.first_request_id(), Some(first));
                    assert!(
                        input
                            .request(last)
                            .request_type()
                            == InputRequestKind::INPUT_REQUEST_QUEUE
                    );

                    fixture.with_paneless_input(|borrow| input.remove_request(borrow, first));
                    fixture.with_paneless_input(|borrow| input.remove_request(borrow, last));
                    assert!(
                        input
                            .queue()
                            .is_empty()
                    );
                })
                .unwrap();
            fixture.with_paneless_input(|input| handle.release(input));
            assert_eq!(parser_count(emulator), 0);
            let DeadlineOwner::Input(input_owner) = owner else {
                unreachable!()
            };
            assert_eq!(emulator.with_input_parser(input_owner, |_| ()), None);
            let deadlines = fixture.deadlines();
            assert!(!deadlines.is_armed(owner, DeadlineKind::InputRequest));
        }
    }
    mod pending {
        use std::env;

        use soma_test_harness::child_test;

        use crate::input::parser::input_parser::InputOwner;
        use crate::input::parser::input_parser_handle::InputParserHandle;
        use crate::input::parser::pane::input_parse_screen;
        use crate::screen::screen::Screen;
        use crate::screen_write::target::WriterTarget;
        use crate::test_fixtures::fixture::EmulatorFixture;

        const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
        const PRESERVE_TEST: &str =
            "input::parser::pane::tests::pending::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
        const BORROW_TEST: &str =
            "input::parser::pane::tests::pending::capture_pending_borrows_the_parser_owned_prefix";

        struct ParserFixture {
            context: InputParserHandle,
            screen: Screen,
            fixture: EmulatorFixture,
        }

        impl ParserFixture {
            fn new() -> Self {
                let fixture = EmulatorFixture::new();
                let mut screen = Screen::default();
                screen.init(fixture.screen_resources(), 80, 24, 0);
                let context =
                    fixture.with_paneless_input(|input| InputParserHandle::new(input, InputOwner::default()));
                Self {
                    context,
                    screen,
                    fixture,
                }
            }

            fn parse(&mut self, bytes: &[u8]) {
                let emulator = self
                    .fixture
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            self.fixture
                                .with_paneless_input(|input| {
                                    input_parse_screen(
                                        input,
                                        parser,
                                        &mut self.screen,
                                        None,
                                        WriterTarget::Detached,
                                        bytes,
                                    )
                                });
                        },
                    )
                    .unwrap();
            }

            fn pending(&self) -> Vec<u8> {
                let emulator = self
                    .fixture
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            parser
                                .pending()
                                .to_vec()
                        },
                    )
                    .unwrap()
            }

            fn ground(&mut self) {
                let emulator = self
                    .fixture
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            self.fixture
                                .with_paneless_input(|input| parser.ground(input))
                        },
                    )
                    .unwrap();
            }
        }

        impl Drop for ParserFixture {
            fn drop(&mut self) {
                self.screen
                    .free();
            }
        }

        fn run_isolated(test: &str) -> bool {
            if env::var_os(CHILD_ENV).is_some() {
                return false;
            }

            child_test::run_isolated_child(CHILD_ENV, test);
            true
        }

        /// Given split sequences and UTF-8, when ground clears the prefix, then unfinished text still prints once.
        #[test]
        fn pending_bytes_preserve_split_escape_osc_and_truncated_utf8() {
            use soma_runtime::runtime_startup;
            if run_isolated(PRESERVE_TEST) {
                return;
            }
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();

            {
                let mut fixture = ParserFixture::new();
                fixture.parse(b"\x1b");
                assert_eq!(fixture.pending(), b"\x1b");
                fixture.parse(b"[31");
                assert_eq!(fixture.pending(), b"\x1b[31");
                fixture.ground();
                assert!(
                    fixture
                        .pending()
                        .is_empty()
                );
            }

            {
                let mut fixture = ParserFixture::new();
                fixture.parse(b"\x1b]0;");
                fixture.parse(b"split title");
                assert_eq!(fixture.pending(), b"\x1b]0;split title");
                fixture.ground();
                assert!(
                    fixture
                        .pending()
                        .is_empty()
                );
            }

            let mut fixture = ParserFixture::new();
            fixture.parse(b"\xf0");
            fixture.parse(b"\x9f");
            assert!(
                fixture
                    .pending()
                    .is_empty()
            );
            fixture.ground();
            assert!(
                fixture
                    .pending()
                    .is_empty()
            );
            assert_eq!(
                fixture
                    .screen
                    .cursor_x(),
                0,
                "unfinished UTF-8 printed before completion"
            );
            fixture.parse(b"X");
            let grid = fixture
                .screen
                .grid();
            assert_eq!(
                grid.cell(0, 0)
                    .character
                    .as_bytes(),
                b"\xef\xbf\xbd",
                "unfinished UTF-8 was lost"
            );
            assert_eq!(
                grid.cell(1, 0)
                    .character
                    .as_bytes(),
                b"X",
                "following byte was lost"
            );
            assert_eq!(
                fixture
                    .screen
                    .cursor_x(),
                2,
                "unfinished UTF-8 printed more than once"
            );
        }

        #[test]
        fn capture_pending_borrows_the_parser_owned_prefix() {
            use soma_runtime::runtime_startup;
            if run_isolated(BORROW_TEST) {
                return;
            }
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ParserFixture::new();
            fixture.parse(b"\x1b]52;c;truncated");

            let emulator = fixture
                .fixture
                .emulator();
            emulator
                .with_input_parser(
                    fixture
                        .context
                        .owner(),
                    |parser| {
                        let first = parser.pending();
                        assert_eq!(first, b"\x1b]52;c;truncated");
                        assert_eq!(
                            first.as_ptr(),
                            parser
                                .pending()
                                .as_ptr()
                        );
                    },
                )
                .unwrap();
        }
    }
}
