use super::InputParser;
use super::input_parser::{InputFlags, Suspend};
use super::input_state::InputState;
use crate::emulator::input::{InitDrawingContext, ScreenWriter, WriterTarget};
use crate::emulator::input_borrow::InputBorrow;
use crate::emulator::input_effects::InputEffects;
use crate::emulator::pane_facts::PaneFacts;
use crate::emulator::screen_write::WriterScreen;
use crate::emulator::writer_borrow::WriterBorrow;
use crate::kernel::model_key::PaneKey;
use crate::kernel::pane_id::PaneId;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;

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
        == crate::kernel::option_choices::ExtendedKeys::Always;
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
            crate::log_debug!(
                "input_parse_buffer: %{} {}, {byte_count} bytes: {}",
                id.get(),
                LogBytes::new(
                    parser
                        .state()
                        .name()
                        .to_bytes()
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
    mod batch_effects {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::events::Events;
        use crate::events::probe;
        use crate::events::probe::EventContext;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::WindowKey;
        use crate::kernel::target::ResolvedTarget;
        use crate::mux::SessionChoice;
        use crate::mux::window::WindowFlags;
        use std::cell::RefCell;
        use std::collections::BTreeMap;
        use std::rc::Rc;

        /// Copies public payload bytes without retaining pins beyond the sink invocation.
        fn payload(context: &EventContext<'_>) -> BTreeMap<Vec<u8>, Vec<u8>> {
            let server = context.server();
            let mut values = BTreeMap::new();
            for field in context
                .data()
                .public_fields()
            {
                values.insert(
                    field
                        .name()
                        .to_vec(),
                    field
                        .render(server.events())
                        .into_owned(),
                );
            }
            values
        }

        fn window(fixture: &PaneFixture) -> WindowKey {
            fixture
                .core()
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap()
                })
        }

        /// Both invalidation routes must leave attached clients' border and status damage pending.
        fn assert_redraw(fixture: &PaneFixture) {
            fixture
                .core()
                .client_borrow()
                .with_clients(|clients| {
                    for key in clients.client_keys() {
                        let flags = clients
                            .client(key)
                            .unwrap()
                            .flags();
                        assert_eq!(
                            flags & ClientFlags::ALL_REDRAW,
                            ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS
                        );
                    }
                });
        }

        /// Two accepted titles in one read retain distinct payloads and the original resolved target.
        #[test]
        fn titles_keep_batch_order_and_target() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active_key(Some(fixture.pane()));
                });
            let expected = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .targets()
                        .pane_target(fixture.pane(), SessionChoice::MostRecent)
                        .unwrap()
                });
            let observed = Rc::new(RefCell::new(Vec::new()));
            let received = Rc::clone(&observed);
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            let sink = events.add_sink(
                b"pane-title-changed",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let mut target = ResolvedTarget::EMPTY;
                    assert!(
                        context
                            .data()
                            .get_target(mux, &mut target)
                    );
                    received
                        .borrow_mut()
                        .push((payload(context)[b"new_title".as_slice()].clone(), target));
                }),
            );
            fixture.parse(b"\x1b]2;one\x07\x1b]2;two\x07");
            assert_eq!(*observed.borrow(), [(b"one".to_vec(), expected), (b"two".to_vec(), expected)]);
            events.remove_sink(sink);
        }

        /// Start and finish in one read preserve their own timing/status facts, not the final command state.
        #[test]
        fn commands_keep_batch_order_and_sampled_facts() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let observed = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            for name in [b"pane-command-started".as_slice(), b"pane-command-finished"] {
                let received = Rc::clone(&observed);
                sinks.push(events.add_sink(
                    name,
                    probe::sink(move |context| {
                        received
                            .borrow_mut()
                            .push(payload(context))
                    }),
                ));
            }
            fixture.parse(b"\x1b]133;C\x07\x1b]133;D;3\x07");
            let values = observed.borrow();
            assert_eq!(values.len(), 2);
            let (started, finished) = (&values[0], &values[1]);
            assert_eq!(started[b"event".as_slice()], b"pane-command-started");
            assert_eq!(finished[b"event".as_slice()], b"pane-command-finished");
            assert!(!started.contains_key(b"command_status".as_slice()));
            assert!(!started.contains_key(b"command_end_time".as_slice()));
            assert_eq!(finished[b"command_status".as_slice()], b"3");
            let start = String::from_utf8(started[b"command_start_time".as_slice()].clone())
                .unwrap()
                .parse::<i64>()
                .unwrap();
            let end = String::from_utf8(finished[b"command_end_time".as_slice()].clone())
                .unwrap()
                .parse::<i64>()
                .unwrap();
            assert!(start > 0 && end >= start);
            assert_eq!(started[b"command_start_time".as_slice()], finished[b"command_start_time".as_slice()]);
            assert_eq!(
                finished[b"command_duration".as_slice()],
                (end - start)
                    .to_string()
                    .as_bytes()
            );
            assert!(started.contains_key(b"command_duration".as_slice()), "running duration was omitted");
            let mut tree = crate::format::FormatTree::new(
                core.format_borrow(),
                None,
                None,
                crate::format::FormatTag::None,
                crate::format::FormatFlags::empty(),
            );
            tree.defaults(None, None, None, Some(fixture.pane()));
            assert_eq!(tree.expand(b"#{pane_command_running}:#{pane_command_status}"), b"0:3");
            assert_eq!(tree.expand(b"#{pane_command_duration}"), finished[b"command_duration".as_slice()]);
            drop(values);
            for sink in sinks {
                events.remove_sink(sink);
            }
        }

        /// Bell delivery precedes queueing, which precedes the next title notice in the same read.
        #[test]
        fn bell_queue_precedes_following_title() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let window = window(&fixture);
            let observed = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            for name in [b"pane-bell".as_slice(), b"pane-title-changed"] {
                let received = Rc::clone(&observed);
                sinks.push(events.add_sink(
                    name,
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        let bell = mux.with_registry(|registry| {
                            let window = registry
                                .window(window)
                                .unwrap();
                            (
                                window
                                    .flags()
                                    .contains(WindowFlags::BELL),
                                window.alerts_queued(),
                            )
                        });
                        received
                            .borrow_mut()
                            .push((
                                context
                                    .name()
                                    .to_vec(),
                                bell,
                            ));
                    }),
                ));
            }
            fixture.parse(b"\x07\x1b]2;title\x07");
            assert_eq!(
                *observed.borrow(),
                [(b"pane-bell".to_vec(), (false, false)), (b"pane-title-changed".to_vec(), (true, true))]
            );
            for sink in sinks {
                events.remove_sink(sink);
            }
        }

        /// Legacy names and the empty reset preserve rename payload order and final redraw flags.
        #[test]
        fn rename_and_empty_reset_follow_automatic_rename() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for automatic in [0, 1] {
                let fixture = PaneFixture::new(1);
                let core = fixture.core();
                let window = window(&fixture);
                let mux = core.mux_borrow();
                let options = mux
                    .globals()
                    .global_window_options();
                options
                    .borrow_mut()
                    .set_number(b"allow-rename", 1);
                options
                    .borrow_mut()
                    .set_number(b"automatic-rename", automatic);
                crate::emulator::test_support::input::refresh_settings(core);
                let initial = mux.with_registry(|registry| {
                    registry
                        .window(window)
                        .unwrap()
                        .name()
                        .to_vec()
                });
                let observed = Rc::new(RefCell::new(Vec::new()));
                let received = Rc::clone(&observed);
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let sink = events.add_sink(
                    b"window-renamed",
                    probe::sink(move |context| {
                        let values = payload(context);
                        received
                            .borrow_mut()
                            .push((
                                values[b"old_name".as_slice()].clone(),
                                values[b"new_name".as_slice()].clone(),
                            ));
                    }),
                );
                fixture.parse(b"\x1bkfirst\x1b\\\x1bksecond\x1b\\\x1bk\x1b\\");
                let mut expected = vec![(initial, b"first".to_vec()), (b"first".to_vec(), b"second".to_vec())];
                let final_name = if automatic == 0 {
                    expected.push((b"second".to_vec(), Vec::new()));
                    b"".as_slice()
                } else {
                    b"second".as_slice()
                };
                assert_eq!(*observed.borrow(), expected);
                mux.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .window(window)
                            .unwrap()
                            .name(),
                        final_name
                    )
                });
                assert_redraw(&fixture);
                events.remove_sink(sink);
            }
        }

        /// Path changes and title-stack restoration both damage borders and status by the batch boundary.
        #[test]
        fn path_and_title_pop_request_redraw() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for bytes in [b"\x1b]7;file://host/path\x07".as_slice(), b"\x1b[22;2t\x1b[23;2t"] {
                let fixture = PaneFixture::new(1);
                fixture.parse(bytes);
                assert_redraw(&fixture);
            }
        }
    }

    mod live_screen {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::events::Events;
        use crate::events::probe;
        use crate::mux::window::PaneFlags;

        /// Activity delivery sees generation, window activity and flags committed before parsing, without borrows.
        #[test]
        fn generation_commits_before_reentrant_activity_notification() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let key = fixture.pane();
            let before = core
                .mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .pane(key)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    registry
                        .window(window)
                        .unwrap()
                        .activity_time()
                });
            let observed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let notifications = std::rc::Rc::clone(&observed);
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            let sink = events.add_sink(
                b"pane-activity",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let generation = mux
                        .with_pane_process(key, |record| {
                            record
                                .io()
                                .output_generation()
                        })
                        .unwrap();
                    let (cursor, flags) = mux.with_registry_and_screens(|registry, screens| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        let window = registry
                            .window(
                                pane.window_key()
                                    .unwrap(),
                            )
                            .unwrap();
                        assert!(window.activity_time() > before, "window activity was not committed");
                        let screen = screens
                            .get(key)
                            .unwrap()
                            .base();
                        (screen.cursor(), pane.flags())
                    });
                    notifications
                        .borrow_mut()
                        .push((generation, cursor.x, flags & activity_flags()));
                }),
            );
            fixture.parse(b"");
            fixture.parse(b"A");
            assert!(crate::command::interaction::mode::entry::ModeEntry::new(core.command_borrow()).set_pane(
                key,
                None,
                &crate::ui::mode::copy::WINDOW_VIEW_MODE,
                None,
                None,
                None
            ));
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .remove_flags(activity_flags())
                });
            fixture.parse(b"B");
            fixture.parse(b"C");
            assert_eq!(
                *observed.borrow(),
                [(1, 0, PaneFlags::ACTIVITY | PaneFlags::CHANGED), (2, 1, activity_flags()),]
            );
            events.remove_sink(sink);
        }

        /// Flags that must be committed before the synchronous activity notice.
        fn activity_flags() -> PaneFlags {
            PaneFlags::ACTIVITY | PaneFlags::CHANGED | PaneFlags::UNSEENCHANGES
        }

        /// A style whose formatted colour changes when parsing advances the cursor.
        fn set_style(fixture: &PaneFixture, style: &[u8]) {
            let screens = fixture
                .core()
                .mux_borrow()
                .screens();
            fixture
                .core()
                .mux_borrow()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"window-style", style, false);
                    screens.mark_style_changed(pane.model_key(), false);
                });
        }

        /// Given a cursor-dependent foreground, when queried before and after text, then replies use live style.
        #[test]
        fn colour_query_reads_live_style() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let style = b"fg=#{?#{==:#{cursor_x},1},colour2,colour1}";
            const GOLDEN_FG1: &[u8] = b"\x1b]10;rgb:8080/0000/0000\x1b\\";
            const GOLDEN_FG2: &[u8] = b"\x1b]10;rgb:0000/8080/0000\x1b\\";
            set_style(&fixture, style);

            // When / Then
            fixture.parse(b"\x1b]10;?\x1b\\");
            assert_eq!(fixture.replies(), GOLDEN_FG1, "query at cursor zero");
            fixture.parse(b"A");
            set_style(&fixture, style);
            fixture.parse(b"\x1b]10;?\x1b\\");
            assert_eq!(fixture.replies(), GOLDEN_FG2, "query at cursor one");
        }

        /// Given a cursor-dependent background, when the theme is queried, then replies follow the current screen.
        #[test]
        fn theme_report_follows_live_style() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let style = b"bg=#{?#{==:#{cursor_x},1},white,black}";
            set_style(&fixture, style);

            // When / Then
            fixture.parse(b"\x1b[?996n");
            assert_eq!(fixture.replies(), b"\x1b[?997;1n", "dark background");
            fixture.parse(b"A");
            set_style(&fixture, style);
            fixture.parse(b"\x1b[?996n");
            assert_eq!(fixture.replies(), b"\x1b[?997;2n", "light background");
        }

        /// Given a title subscriber, when OSC changes the title, then the subscriber sees the pane's screen.
        #[test]
        fn title_sink_reads_the_pane_screen() {
            use std::cell::RefCell;
            use std::rc::Rc;
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let titles = Rc::new(RefCell::new(Vec::new()));
            let observed = Rc::clone(&titles);
            let pane = fixture.pane();
            let dispatch = fixture
                .core()
                .events_borrow()
                .dispatch();
            let events = Events::new(dispatch);
            let sink = events.add_sink(
                b"pane-title-changed",
                probe::sink(move |context| {
                    let server = context.server();
                    let title = server
                        .visible_screens()
                        .read(pane, |screen| {
                            screen
                                .title()
                                .to_vec()
                        })
                        .unwrap();
                    observed
                        .borrow_mut()
                        .push(title);
                }),
            );

            // When
            fixture.parse(b"\x1b]2;t\x1b\\");

            // Then
            assert_eq!(*titles.borrow(), [b"t".to_vec()], "subscriber read a stale title");
            events.remove_sink(sink);
        }
    }

    mod hot_path {
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;
        use crate::server::terminal_viewport;

        /// A single attached client on an 80x24 pane, warmed with the same workload once.
        fn parse_twice(bytes: &[u8], expected_allocations: u64) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let size = Size {
                width: 80,
                height: 24,
            };
            crate::server::layout_fix::resize_pane(core.server_borrow(), fixture.pane(), size);
            let window = core
                .client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let window = models
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap();
                    models
                        .window_mut(window)
                        .unwrap()
                        .resize_geometry(80, 24);
                    let client_keys = clients.client_keys();
                    assert_eq!(client_keys.len(), 1, "hot path must have one client");
                    let client = clients
                        .client_mut(client_keys[0])
                        .unwrap();
                    let tty = client.tty_mut();
                    tty.set_size(size, tty.cell_pixels());
                    window
                });
            terminal_viewport::update_window(core.server_borrow(), window);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let client_keys = clients.client_keys();
                    clients
                        .client_mut(client_keys[0])
                        .unwrap()
                        .apply_flags(
                            ClientFlags::empty(),
                            ClientFlags::REDRAW_WINDOW | ClientFlags::REDRAW_STATUS,
                        );
                });
            fixture.parse(bytes);

            // When
            use crate::process::test_support::allocation_stats;
            let allocations_before = allocation_stats::count();
            fixture.parse(bytes);
            let allocations = allocation_stats::count() - allocations_before;

            // Then
            assert_eq!(allocations, expected_allocations, "warmed parse allocation count");
            core.mux_borrow()
                .with_registry_and_pane_process(|registry, processes| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.size(),
                        Size {
                            width: 80,
                            height: 24
                        },
                        "workload changed pane size"
                    );
                    let io = processes
                        .get(fixture.pane())
                        .unwrap()
                        .io();
                    assert_eq!(io.output_generation(), 2, "workload was not parsed twice");
                });
        }

        /// Given 4096 ASCII bytes with CRLF after every 80 letters, when warmed, then parsing stays bounded.
        #[test]
        fn ascii() {
            // Given
            let bytes: Vec<u8> = (0..4096)
                .map(|index| match index % 82 {
                    80 => b'\r',
                    81 => b'\n',
                    _ => b'a' + ((index - index / 82 * 2) % 26) as u8,
                })
                .collect();
            // Incremental output grows the undrained client backlog once after warming.
            parse_twice(&bytes, 51);
        }

        /// Given 1024 wide characters, when warmed, then UTF-8 parsing stays bounded.
        #[test]
        fn utf8() {
            // Given
            let bytes = "世"
                .repeat(1024)
                .into_bytes();
            parse_twice(&bytes, 227);
        }

        /// Given 1024 SGR changes followed by X, when warmed, then attribute parsing stays bounded.
        #[test]
        fn sgr() {
            // Given
            let mut bytes = Vec::with_capacity(1024 * 6);
            for index in 0..1024 {
                bytes.extend_from_slice(b"\x1b[3");
                bytes.push(b'0' + (index % 8) as u8);
                bytes.extend_from_slice(b"mX");
            }
            parse_twice(&bytes, 1165);
        }

        /// Given 200 lines, when warmed, then scrolling stays bounded.
        #[test]
        fn scroll() {
            // Given
            let bytes = b"line\r\n".repeat(200);
            // Incremental output grows the undrained client backlog once after warming.
            parse_twice(&bytes, 201);
        }
    }

    mod pane_boundaries {
        use super::super::*;
        use crate::emulator::input::InputOwner;
        use crate::emulator::pane_screens::ScreenFlags;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen::ScreenMode;
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::colour::{Colour, ColourPalette};
        use crate::kernel::geometry::Point;
        use crate::mux::window::{PaneFlags, Panes};
        use crate::runtime::{DeadlineKind, DeadlineOwner};
        use crate::server::option_changes::OptionChanges;
        use crate::tty::TtyFlags;
        use jiff::Timestamp;

        const GOLDEN_SYNC_HOLD: &[u8] = b"";
        const GOLDEN_SYNC_END: &[u8] = b"S1;ZC1;1;ABE";
        // Leaving the alternate screen only damages the window, so the dirty row is redrawn when the
        // update ends and the following text is written directly.
        const GOLDEN_SYNC_ALT: &[u8] = b"S1;ZC1;1;EY";

        /// A 20x5 pane whose always-visible scrollbar reserves columns through option changes.
        fn enable_scrollbars(fixture: &PaneFixture) -> u32 {
            let core = fixture.core();
            let mux = core.mux_borrow();
            let options = mux
                .globals()
                .global_window_options();
            options
                .borrow_mut()
                .set_number(b"pane-scrollbars", 2);
            OptionChanges::new(core.server_borrow()).push(b"pane-scrollbars");
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                mux.screens()
                    .remove_flags(pane.model_key(), ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);
                pane.size()
                    .width
            })
        }

        /// Given a reserved scrollbar, when alternate screen enters and exits, then its columns follow the screen.
        #[test]
        fn alternate_screen_drops_scrollbar_reservation() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let reserved_width = enable_scrollbars(&fixture);
            assert!(reserved_width < 20, "scrollbar did not reserve columns: {reserved_width}");

            // When / Then
            fixture.parse(b"\x1b[?1049h");
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|registry, screens| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.size()
                            .width,
                        20,
                        "alternate screen still reserves the scrollbar"
                    );
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.base()
                            .grid()
                            .width(),
                        20,
                        "alternate grid was not resized"
                    );
                    assert!(
                        pane.base()
                            .saved_grid()
                            .is_some(),
                        "base grid was not saved"
                    );
                });
            fixture.parse(b"\x1b[?1049l");
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|registry, screens| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.size()
                            .width,
                        reserved_width,
                        "scrollbar reservation was not restored"
                    );
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.base()
                            .grid()
                            .width(),
                        reserved_width,
                        "base grid was not resized"
                    );
                    assert!(
                        pane.base()
                            .saved_grid()
                            .is_none(),
                        "alternate screen did not exit"
                    );
                });
        }

        /// Later writes and geometry replies in one read must use each repaired scrollbar reservation.
        #[test]
        fn alternate_repairs_geometry_before_later_same_batch_writes() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let width = enable_scrollbars(&fixture);

            fixture.parse(b"\x1b[?1049h\x1b[999CX\x1b[6n\x1b[18t\x1b[?1049l\x1b[999CY\x1b[6n\x1b[18t");

            assert_eq!(
                fixture.replies(),
                format!("\x1b[1;21R\x1b[8;5;20t\x1b[1;{}R\x1b[8;5;{width}t", width + 1).as_bytes()
            );
            let core = fixture.core();
            core.mux_borrow()
                .with_registry_and_screens(|registry, screens| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let screen = screens
                        .get(fixture.pane())
                        .unwrap()
                        .base();
                    assert_eq!(
                        pane.size()
                            .width,
                        width
                    );
                    assert_eq!(
                        screen
                            .grid()
                            .width(),
                        width
                    );
                    assert_eq!(
                        screen
                            .grid()
                            .view_cell(width - 1, 0)
                            .character
                            .as_bytes(),
                        b"Y"
                    );
                });
            core.client_borrow()
                .with_clients(|clients| {
                    for key in clients.client_keys() {
                        assert!(
                            clients
                                .client(key)
                                .unwrap()
                                .flags()
                                .contains(
                                    crate::kernel::client_flags::ClientFlags::REDRAW_BORDERS
                                        | crate::kernel::client_flags::ClientFlags::REDRAW_WINDOW
                                )
                        );
                    }
                });
        }

        /// Parameters after alternate entry must observe layout's sync-end before enabling sync again.
        #[test]
        fn alternate_repair_precedes_later_modes_in_the_same_sequence() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for (sequence, syncing) in
                [(b"\x1b[?1049;2026h".as_slice(), true), (b"\x1b[?2026;1049h".as_slice(), false)]
            {
                let fixture = PaneFixture::new(1);
                enable_scrollbars(&fixture);
                fixture.parse(sequence);
                let screens = fixture
                    .core()
                    .mux_borrow()
                    .screens();
                screens
                    .with_pane(fixture.pane(), |screens| {
                        assert_eq!(
                            screens
                                .base()
                                .mode()
                                .contains(ScreenMode::SYNC),
                            syncing
                        );
                        assert_eq!(
                            screens
                                .base()
                                .grid()
                                .width(),
                            20
                        );
                    })
                    .unwrap();
            }
        }

        /// Entry consumes a queued resize once; a later off/on pair without geometry changes sends nothing.
        #[test]
        fn alternate_entry_consumes_pending_resize_once() {
            use crate::process::PaneResize;
            use crate::runtime::test_support::pending_endpoint;
            use rustix::termios::{Winsize, tcgetwinsize, tcsetwinsize};

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let pty = crate::platform::pty::open_pty(
                None,
                Some(Winsize {
                    ws_col: 80,
                    ws_row: 24,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                }),
            )
            .unwrap();
            let (master, slave) = pty.into_parts();
            mux.with_pane_process_mut(fixture.pane(), |record| {
                record
                    .io_mut()
                    .install_endpoint(*pending_endpoint(master, true, true));
                record
                    .io_mut()
                    .queue_resize(PaneResize::new(20, 5, 80, 24));
            });
            mux.deadlines()
                .arm(
                    DeadlineOwner::Pane(fixture.pane()),
                    DeadlineKind::PaneResize,
                    mux.deadlines()
                        .new_deadline_order(),
                    tokio::time::Instant::now() + std::time::Duration::from_secs(60),
                );
            fixture.parse(b"\x1b[?1049hX\x1b[6n");
            let size = tcgetwinsize(&slave).unwrap();
            assert_eq!((size.ws_col, size.ws_row), (20, 5));
            assert_eq!(fixture.replies(), b"\x1b[1;2R");
            assert_eq!(
                mux.with_pane_process(fixture.pane(), |record| record
                    .io()
                    .has_pending_resizes()),
                Some(false)
            );
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneResize)
            );

            // An external size change makes a duplicate ioctl observable without instrumenting production IO.
            tcsetwinsize(
                &slave,
                Winsize {
                    ws_col: 79,
                    ws_row: 23,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                },
            )
            .unwrap();
            fixture.parse(b"\x1b[?1049lY\x1b[?1049hZ");
            let size = tcgetwinsize(&slave).unwrap();
            assert_eq!((size.ws_col, size.ws_row), (79, 23));
        }

        /// A scroll followed by a title in one read leaves both scrollbar and window/status damage pending.
        #[test]
        fn writer_scrollbar_and_window_damage_precede_batch_completion() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            enable_scrollbars(&fixture);
            fixture
                .core()
                .client_borrow()
                .with_clients_mut(|clients| {
                    for key in clients.client_keys() {
                        clients
                            .client_mut(key)
                            .unwrap()
                            .apply_flags(
                                crate::kernel::client_flags::ClientFlags::empty(),
                                crate::kernel::client_flags::ClientFlags::ALL_REDRAW,
                            );
                    }
                });
            fixture.parse(b"l1\r\nl2\r\nl3\r\nl4\r\nl5\r\nl6\r\n\x1b]2;scrolled\x07");
            let core = fixture.core();
            let screens = core
                .mux_borrow()
                .screens();
            assert!(
                screens
                    .flags(fixture.pane())
                    .contains(ScreenFlags::REDRAWSCROLLBAR)
            );
            core.client_borrow()
                .with_clients(|clients| {
                    for key in clients.client_keys() {
                        use crate::kernel::client_flags::ClientFlags;
                        assert_eq!(
                            clients
                                .client(key)
                                .unwrap()
                                .flags()
                                & ClientFlags::ALL_REDRAW,
                            ClientFlags::REDRAW_BORDERS | ClientFlags::REDRAW_STATUS
                        );
                    }
                });
        }

        /// A visible auto-hide overlay needs a full redraw, not a separate scrollbar redraw, after scrolling.
        #[test]
        fn scroll_with_overlay_scrollbar_sets_only_full_redraw() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let options = mux
                .globals()
                .global_window_options();
            options
                .borrow_mut()
                .set_number(b"pane-scrollbars", 3);
            OptionChanges::new(core.server_borrow()).push(b"pane-scrollbars");
            let mut fx = crate::mux::MuxEffects::new();
            Panes::new(mux).show_scrollbar(fixture.pane(), false, &mut fx);
            crate::server::mux_effects::flush(core.server_borrow(), &mut fx);
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert!(
                    pane.scrollbar_facts()
                        .visible
                );
            });
            mux.screens()
                .remove_flags(fixture.pane(), ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);

            fixture.parse(b"l1\r\nl2\r\nl3\r\nl4\r\nl5\r\nl6\r\n");

            assert_eq!(
                mux.screens()
                    .flags(fixture.pane()),
                ScreenFlags::REDRAW
            );
        }

        /// Given six lines on a five-row pane with a scrollbar, when scrolled, then rows and scrollbar redraw agree.
        #[test]
        fn scroll_with_scrollbars_redraws_the_scrollbar() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            enable_scrollbars(&fixture);

            // When
            fixture.parse(b"l1\r\nl2\r\nl3\r\nl4\r\nl5\r\nl6\r\n");

            // Then
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|registry, screens| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let grid = screens
                        .get(fixture.pane())
                        .unwrap()
                        .base()
                        .grid();
                    let rows: Vec<Vec<u8>> = (0..5)
                        .map(|y| {
                            (0..2)
                                .flat_map(|x| {
                                    grid.view_cell(x, y)
                                        .character
                                        .as_bytes()
                                        .to_vec()
                                })
                                .collect()
                        })
                        .collect();
                    assert_eq!(rows, [b"l3", b"l4", b"l5", b"l6", b"  "], "scrolled rows changed");
                    assert_eq!(
                        pane.flags(),
                        PaneFlags::ACTIVITY | PaneFlags::CHANGED,
                        "scrollbar redraw flags changed"
                    );
                    assert_eq!(
                        screens
                            .get(fixture.pane())
                            .unwrap()
                            .flags(),
                        ScreenFlags::REDRAWSCROLLBAR,
                        "scrollbar screen flags changed"
                    );
                });
        }

        /// Given styled output and a hidden cursor, when the pane is reset, then screen and parser return to ground.
        #[test]
        fn reset_pane_clears_screen_and_modes() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b[31mX\x1b[?25l");

            // When
            fixture
                .core()
                .server_borrow()
                .with_input(Some(fixture.pane()), |input| input_reset_pane(input, fixture.pane()));

            // Then
            let owner = fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!(screen.cursor(), Point::default(), "cursor was not reset");
                    assert_eq!(
                        screen
                            .grid()
                            .view_cell(0, 0)
                            .character
                            .as_bytes(),
                        b" ",
                        "cell was not cleared"
                    );
                    assert_eq!(
                        screen.mode(),
                        ScreenMode::CURSOR | ScreenMode::WRAP,
                        "screen modes were not reset"
                    );
                    pane.input_parser_owner()
                        .unwrap()
                });
            let emulator = fixture
                .core()
                .ui_borrow()
                .emulator();
            emulator
                .with_input_parser(owner, |parser| {
                    assert_eq!(parser.state(), InputState::Ground, "parser did not return to ground");
                })
                .unwrap();
        }

        /// Given pane and paneless palette owners, when OSC 4 sets a colour, then it reaches the owner's palette.
        #[test]
        fn osc4_sets_owner_palette() {
            use std::cell::RefCell;
            use std::rc::Rc;
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let bytes = b"\x1b]4;1;rgb:ff/00/00\x1b\\";

            // When / Then
            fixture.parse(bytes);
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    assert_eq!(
                        screens
                            .get(fixture.pane())
                            .unwrap()
                            .colour_palette()
                            .get(Colour::Palette(1)),
                        Some(Colour::Rgb(0xff, 0, 0)),
                        "pane palette did not receive OSC 4"
                    );
                });
            let core = fixture.core();
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            let mut screen = Screen::default();
            screen.init(
                core.ui_borrow()
                    .screen_resources(),
                20,
                5,
                0,
            );
            let parser = crate::emulator::test_support::input::reply_parser(
                core,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                },
            );
            let emulator = core
                .ui_borrow()
                .emulator();
            emulator
                .with_input_parser(parser.owner(), |parser| {
                    core.server_borrow()
                        .with_input(None, |input| {
                            input_parse_screen(input, parser, &mut screen, None, WriterTarget::Detached, bytes)
                        });
                })
                .unwrap();
            assert_eq!(
                palette
                    .borrow()
                    .get(Colour::Palette(1)),
                Some(Colour::Rgb(0xff, 0, 0)),
                "paneless palette did not receive OSC 4"
            );
            core.server_borrow()
                .with_input(None, |input| parser.release(input));
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(core), 1);
        }

        /// Given a registered pane, when input initializes inside its borrow, then it never re-enters the registry.
        #[test]
        fn init_inside_registry_borrow() {
            // Given
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let mux = core.mux_borrow();
            let ui = core.ui_borrow();
            let server = core.server_borrow();
            let parser = mux.with_registry_and_screens_mut(|_, screens| {
                screens
                    .get_mut(pane)
                    .unwrap()
                    .take_input_parser()
            });
            let old_owner = parser
                .as_ref()
                .unwrap()
                .owner();
            server.with_input(None, |input| {
                parser
                    .unwrap()
                    .release(input)
            });
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(core), 0);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(old_owner, |_| ()),
                None,
                "old parser registration leaked"
            );
            // When
            let previous = server.with_input(None, |input| {
                mux.with_registry_and_pane_process_and_screens_mut(|registry, processes, screens| {
                    registry
                        .pane_mut(pane)
                        .unwrap()
                        .set_event(
                            input,
                            processes
                                .get_mut(pane)
                                .unwrap()
                                .io_mut(),
                            screens
                                .get_mut(pane)
                                .unwrap(),
                            None,
                        )
                })
            });
            assert!(previous.is_none());
            // Then
            let parser = mux.with_registry_and_screens_mut(|_, screens| {
                screens
                    .get_mut(pane)
                    .unwrap()
                    .take_input_parser()
            });
            let owner = parser
                .as_ref()
                .unwrap()
                .owner();
            assert_eq!(
                ui.emulator()
                    .with_input_parser(owner, |_| ()),
                Some(()),
                "parser was not registered"
            );
            server.with_input(None, |input| {
                parser
                    .unwrap()
                    .release(input)
            });
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(core), 0);
            assert_eq!(
                ui.emulator()
                    .with_input_parser(owner, |_| ()),
                None,
                "parser registration leaked"
            );
        }

        /// Given synchronized output, when queried, then replies continue while rows stay held.
        #[test]
        fn sync_holds_rows_and_answers_queries() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            // When
            fixture.parse(b"\x1b[?2026hA\x1b[6nB");
            // Then
            assert_eq!(fixture.replies(), b"\x1b[1;2R", "cursor reply during sync");
            let mux = fixture
                .core()
                .mux_borrow();
            mux.with_registry_and_screens_mut(|_, screens| {
                let pane = screens
                    .get_mut(fixture.pane())
                    .unwrap();
                assert!(
                    pane.base()
                        .mode()
                        .contains(ScreenMode::SYNC),
                    "sync mode lost"
                );
                assert!(pane.sync_dirty_rows_mut()[0], "printed row was not held");
            });
            assert_eq!(fixture.tty_bytes(0), GOLDEN_SYNC_HOLD, "sync hold TTY changed");
            // When
            fixture.parse(b"\x1b[?2026l");
            // Then
            mux.with_registry_and_screens_mut(|_, screens| {
                let pane = screens
                    .get_mut(fixture.pane())
                    .unwrap();
                assert!(
                    !pane
                        .base()
                        .mode()
                        .contains(ScreenMode::SYNC),
                    "sync mode retained"
                );
                assert!(
                    pane.sync_dirty_rows_mut()
                        .is_empty(),
                    "dirty rows retained"
                );
            });
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneSynchronizedOutput),
                "sync deadline retained"
            );
            assert_eq!(fixture.tty_bytes(0), GOLDEN_SYNC_END, "sync end TTY changed");
        }

        /// Given mixed private-mode parameters, when parsed, then alternate and sync transitions follow their order.
        #[test]
        fn sync_and_alternate_follow_parameter_order() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            // When
            fixture.parse(b"\x1b[?2026;1049hX\x1b[6n");
            // Then
            assert_eq!(fixture.replies(), b"\x1b[1;2R", "alternate cursor reply");
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    assert!(
                        pane.base()
                            .mode()
                            .contains(ScreenMode::SYNC),
                        "sync mode lost"
                    );
                    assert!(
                        pane.base()
                            .saved_grid()
                            .is_some(),
                        "alternate screen not selected"
                    );
                });
            // When
            fixture.parse(b"\x1b[?1049;2026lY");
            // Then
            fixture
                .core()
                .mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    let pane = screens
                        .get_mut(fixture.pane())
                        .unwrap();
                    assert!(
                        pane.base()
                            .saved_grid()
                            .is_none(),
                        "alternate screen retained"
                    );
                    assert!(
                        !pane
                            .base()
                            .mode()
                            .contains(ScreenMode::SYNC),
                        "sync mode retained"
                    );
                    assert!(
                        pane.sync_dirty_rows_mut()
                            .is_empty(),
                        "dirty rows retained"
                    );
                });
            assert_eq!(fixture.tty_bytes(0), GOLDEN_SYNC_ALT, "alternate sync TTY changed");
        }

        /// Given two clients showing a pane, when it queries a colour, then only the most recent client is asked.
        #[test]
        fn palette_query_goes_to_most_recent_client() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(2);
            let core = fixture.core();
            let clients = core.client_borrow();
            let client_keys = clients.with_clients(|clients| clients.client_keys());
            clients.with_clients_mut(|clients| {
                for (index, &key) in client_keys
                    .iter()
                    .enumerate()
                {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    client.touch_activity(Timestamp::from_second(index as i64 + 1).unwrap());
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED);
                }
            });

            // When
            fixture.parse(b"\x1b]4;1;?\x1b\\");

            // Then
            assert_eq!(fixture.tty_bytes(0), b"", "older client received the query");
            assert_eq!(fixture.tty_bytes(1), b"\x1b]4;1;?\x1b\\", "recent client query changed");
            assert_eq!(
                clients.with_clients(|clients| clients
                    .client(client_keys[1])
                    .unwrap()
                    .input_requests()
                    .len()),
                1,
                "query was not linked to the recent client"
            );
        }
    }

    mod screen_boundaries {
        use crate::emulator::input_effects::InputEffects;
        use crate::emulator::screen_write::ScreenWriter;
        use crate::emulator::test_support::input::ReplyFixture;

        /// Pane-only sequences on a detached screen leave the caller's effect buffer empty.
        #[test]
        fn paneless_bell_title_and_shell_marks_produce_no_effects() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ReplyFixture::new();
            // Exercise the public screen entry and its local empty-buffer assertion first.
            let bytes = b"\x07\x1b]2;title\x07\x1b]133;A\x07\x1b]133;C\x07\x1b]133;D;3\x07";
            fixture.parse(bytes);
            fixture.with_parser(|core, parser| {
                let mut screen = crate::emulator::screen::Screen::default();
                screen.init(
                    core.ui_borrow()
                        .screen_resources(),
                    20,
                    5,
                    0,
                );
                let mut effects = InputEffects::new();
                core.ui_borrow()
                    .with_writer(|borrow| {
                        let mut writer = ScreenWriter::start(borrow, &mut screen);
                        core.server_borrow()
                            .with_input(None, |input| {
                                parser.parse(input, &mut writer, bytes, None, &mut effects)
                            });
                        writer.finish();
                    });
                assert!(effects.is_empty(), "paneless input leaked effects");
                screen.free();
            });
            fixture.free();
        }

        /// Given split alternate-screen sequences and cursor queries, when parsed,
        /// then each query sees the screen selected immediately before it.
        #[test]
        fn split_alternate_screen_preserves_cursor_reply_order() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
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
        use crate::emulator::input::parser::reply_dispatch::ReplyDispatch;
        use crate::runtime::{DeadlineKind, DeadlineOwner};

        use crate::emulator::input::{InputOwner, InputParserHandle, InputRequestKind};

        #[test]
        fn input_parser_unregisters_on_explicit_release() {
            let core = crate::app::core::test_support::test_core();
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            let owner = parser.owner();
            let emulator = core
                .ui_borrow()
                .emulator();
            assert_eq!(emulator.with_input_parser(owner, |_| ()), Some(()));
            core.server_borrow()
                .with_input(None, |input| parser.release(input));
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 0);
            assert_eq!(emulator.with_input_parser(owner, |_| ()), None);
        }

        #[test]
        fn input_request_queue_lifecycle_preserves_order_and_deadline_cleanup() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let server = core.server_borrow();
            let handle = server.with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            let owner = DeadlineOwner::Input(handle.owner());

            let emulator = core
                .ui_borrow()
                .emulator();
            emulator
                .with_input_parser(handle.owner(), |input| {
                    let first = server.with_input(None, |borrow| {
                        ReplyDispatch::new(borrow, input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE)
                    });
                    let middle = server.with_input(None, |borrow| {
                        ReplyDispatch::new(borrow, input).make_request(InputRequestKind::INPUT_REQUEST_PALETTE)
                    });
                    let last = server.with_input(None, |borrow| {
                        ReplyDispatch::new(borrow, input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE)
                    });
                    assert_eq!(
                        input
                            .queue()
                            .len(),
                        3
                    );
                    assert_eq!(input.first_request_id(), Some(first));
                    let deadlines = core
                        .mux_borrow()
                        .deadlines();
                    assert!(deadlines.is_armed(owner, DeadlineKind::InputRequest));

                    server.with_input(None, |borrow| input.remove_request(borrow, middle));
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

                    server.with_input(None, |borrow| input.remove_request(borrow, first));
                    server.with_input(None, |borrow| input.remove_request(borrow, last));
                    assert!(
                        input
                            .queue()
                            .is_empty()
                    );
                })
                .unwrap();
            server.with_input(None, |input| handle.release(input));
            assert_eq!(crate::emulator::test_support::input::registered_parser_count(&core), 0);
            let DeadlineOwner::Input(input_owner) = owner else {
                unreachable!()
            };
            assert_eq!(emulator.with_input_parser(input_owner, |_| ()), None);
            let deadlines = core
                .mux_borrow()
                .deadlines();
            assert!(!deadlines.is_armed(owner, DeadlineKind::InputRequest));
        }
    }
    mod pending {
        use std::path::Path;
        use std::process::Command;

        use crate::app::CoreOwner;
        use crate::config::options::OptionDef;
        use crate::emulator::input::InputParserHandle;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_write::WriterTarget;

        use crate::emulator::input::{InputOwner, input_parse_screen};

        const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
        const PRESERVE_TEST: &str = "emulator::input::parser::pane::tests::pending::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
        const BORROW_TEST: &str =
            "emulator::input::parser::pane::tests::pending::capture_pending_borrows_the_parser_owned_prefix";

        struct ParserFixture {
            context: InputParserHandle,
            screen: Screen,
            _core: CoreOwner,
        }

        impl ParserFixture {
            fn new() -> Self {
                let core = crate::app::core::test_support::test_core();
                {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let mut global_options = globals
                        .global_options()
                        .borrow_mut();
                    let definition = OptionDef::find(b"extended-keys").expect("extended-keys is in the schema");
                    global_options.set_default(definition, None);
                }

                let mut screen = Screen::default();
                screen.init(
                    core.ui_borrow()
                        .screen_resources(),
                    80,
                    24,
                    0,
                );
                let context = core
                    .server_borrow()
                    .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
                Self {
                    context,
                    screen,
                    _core: core,
                }
            }

            fn parse(&mut self, bytes: &[u8]) {
                let emulator = self
                    ._core
                    .ui_borrow()
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            self._core
                                .server_borrow()
                                .with_input(None, |input| {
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
                    ._core
                    .ui_borrow()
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
                    ._core
                    .ui_borrow()
                    .emulator();
                emulator
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            self._core
                                .server_borrow()
                                .with_input(None, |input| parser.ground(input))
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
            if std::env::var_os(CHILD_ENV).is_some() {
                return false;
            }

            let root = Path::new(env!("SOMA_REPO_ROOT"));
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=1s",
                    "5s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    CHILD_ENV,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated pending-parser child");
            assert!(status.success(), "isolated pending-parser child failed: {status}");
            true
        }

        /// Given split sequences and UTF-8, when ground clears the prefix, then unfinished text still prints once.
        #[test]
        fn pending_bytes_preserve_split_escape_osc_and_truncated_utf8() {
            if run_isolated(PRESERVE_TEST) {
                return;
            }
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            if run_isolated(BORROW_TEST) {
                return;
            }
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = ParserFixture::new();
            fixture.parse(b"\x1b]52;c;truncated");

            let emulator = fixture
                ._core
                .ui_borrow()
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
