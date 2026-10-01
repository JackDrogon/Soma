#![allow(unsafe_code)]

use super::*;

pub fn input_take_replies(parser: &mut InputParser) -> Vec<u8> {
    parser.take_replies()
}

/// Resets a pane's screen, cell and pending sequence without retaining a registry borrow across output.
pub(crate) fn input_reset_pane(core: &CoreState, pane: PaneKey) {
    let (owner, screen) = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane)
            .expect("reset pane is registered");
        let owner = pane
            .parser_mut()
            .expect("input pane has no parser")
            .deadline_state()
            .owner;
        (owner, ptr::from_mut(&mut pane.base))
    });
    let extended_keys = core
        .options(OptionOwner::Global)
        .number(b"extended-keys")
        == 2;
    core.with_input_parser(owner, |parser| {
        parser.reset_cell();
        // SAFETY: the registered pane owns this disjoint screen field throughout the synchronous reset.
        // No registry or whole-pane borrow survives into writer dispatch.
        let screen = unsafe { &mut *screen };
        let state = input_pane_writer_state(core, pane, screen);
        let mut writer = ScreenWriter::resume(core, screen, state);
        writer.reset(extended_keys);
        writer.finish();
        parser.writer = writer.into_state();
        parser.clear();
        parser.state = InputState::Ground;
        parser.flags = InputFlags::empty();
    })
    .expect("reset parser is registered");
}

/// A writer on the pane's own screen; it only redraws the pane when no mode
/// covers it.
pub(super) fn input_pane_writer_state(core: &CoreState, pane: PaneKey, screen: &mut Screen) -> WriterState {
    let mode_active = core.with_registry(|registry| {
        registry
            .pane(pane)
            .expect("writer pane is registered")
            .current_mode_id()
            .is_some()
    });
    if !mode_active {
        ScreenWriter::start_pane(core, pane, screen).into_state()
    } else {
        ScreenWriter::start(core, screen).into_state()
    }
}

/// The bytes of the sequence in progress, received since the parser was last
/// in the ground state.
pub(crate) fn input_pending(parser: &InputParser) -> &[u8] {
    parser
        .since_ground
        .as_bytes()
}

/// Parses the output the pane has received since the last call.
pub(crate) fn input_parse_pane(core: &CoreState, pane: PaneKey) {
    // SAFETY: ingress storage is not drained during this synchronous parse; no registry or pane
    // borrow crosses parsing. Offset advancement re-resolves the owner after dispatch.
    unsafe {
        let (bytes, length) = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane)
                .expect("input pane is registered");
            let bytes = pane.new_data(pane.offset);
            let (bytes, length) = (bytes.as_ptr(), bytes.len());
            if length != 0 {
                pane.last_output_time = time(ptr::null_mut());
            }
            (bytes, length)
        });
        input_parse_buffer(core, pane, std::slice::from_raw_parts(bytes, length));
        core.with_registry_mut(|registry| {
            if let Some(pane) = registry.pane_mut(pane) {
                let unread = pane.unread_len(pane.offset);
                pane.offset
                    .advance(unread, length);
            }
        });
    }
}

/// Parses `bytes` into the pane's screen.
pub(crate) fn input_parse_buffer(core: &CoreState, pane: PaneKey, bytes: &[u8]) {
    let byte_count = bytes.len();
    if byte_count == 0 {
        return;
    }
    let window = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane)
            .expect("input pane is registered");
        pane.output_generation += 1;
        pane.window_key()
            .expect("activity window key")
    });
    window_update_activity(core, window);
    let notify = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane)
            .expect("active input pane is registered");
        let notify = !pane
            .flags
            .contains(PaneFlags::ACTIVITY);
        pane.flags
            .insert(PaneFlags::ACTIVITY | PaneFlags::CHANGED);
        if pane
            .current_mode_id()
            .is_some()
        {
            pane.flags
                .insert(PaneFlags::UNSEENCHANGES);
        }
        notify
    });
    if notify {
        Events::new(core).fire(Notification::PaneActivity(NotificationData::for_pane_key(core, pane)));
    }

    // Only the disjoint screen/parser fields survive the legacy inline writer boundary.
    let Some((screen, parser, id)) = core.with_registry_mut(|registry| {
        let pane = registry.pane_mut(pane)?;
        let screen = ptr::from_mut(&mut pane.base);
        let id = pane.id;
        let parser = ptr::from_mut(
            pane.parser_mut()
                .expect("input pane has no parser"),
        );
        Some((screen, parser, id))
    }) else {
        return;
    };
    // SAFETY: both fields have stable pane-owned addresses and are exclusively edited by this
    // synchronous parser turn. Dispatch may read the screen; no whole-pane borrow crosses it.
    let (screen, parser) = unsafe { (&mut *screen, &mut *parser) };
    let state = input_pane_writer_state(core, pane, screen);
    let mut writer = ScreenWriter::resume(core, screen, state);
    crate::log_debug!(
        "input_parse_buffer: %{} {}, {byte_count} bytes: {}",
        id.get(),
        LogBytes(
            parser
                .state
                .name()
                .to_bytes()
        ),
        // C printed the bytes with `%.*s`, which stops at a NUL.
        LogBytes(c_string_bytes(bytes)),
    );
    parser.parse(&mut writer, bytes);
    writer.finish();
    parser.writer = writer.into_state();
}
/// Parses `bytes` into `screen`, redrawing through `callback`.
pub(crate) fn input_parse_screen(
    core: &CoreState,
    parser: &mut InputParser,
    screen: &mut Screen,
    callback: Option<InitTtyContext>,
    target: WriterTarget,
    bytes: &[u8],
) {
    if bytes.is_empty() {
        return;
    }
    let mut writer = ScreenWriter::start_callback(core, screen, callback, target);
    parser.parse(&mut writer, bytes);
    writer.finish();
    parser.writer = writer.into_state();
}

#[cfg(test)]
mod tests {
    mod hot_path {
        use crate::terminal::input::test_support::PaneFixture;

        /// A single attached client on an 80x24 pane, warmed with the same workload once.
        fn parse_twice(bytes: &[u8], expected_allocations: u64, expected_registry: u64) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                pane.sx = 80;
                pane.sy = 24;
                pane.base_mut()
                    .resize(80, 24, true);
                let window = pane
                    .window_key()
                    .unwrap();
                registry
                    .window_mut(window)
                    .unwrap()
                    .resize_geometry(80, 24);
                let clients = registry.client_keys();
                assert_eq!(clients.len(), 1, "hot path must have one client");
                let client = registry
                    .client_mut(clients[0])
                    .unwrap();
                client
                    .tty
                    .width = 80;
                client
                    .tty
                    .height = 24;
                client
                    .tty
                    .offset_width = 80;
                client
                    .tty
                    .offset_height = 24;
            });
            fixture.parse(bytes);

            // When
            let allocations_before = crate::process::tests::allocation_stats::count();
            let registry_before = core.registry_accesses();
            fixture.parse(bytes);
            let allocations = crate::process::tests::allocation_stats::count() - allocations_before;
            let registry_accesses = core.registry_accesses() - registry_before;

            // Then
            assert_eq!(allocations, expected_allocations, "warmed parse allocation count");
            assert_eq!(registry_accesses, expected_registry, "warmed parse registry access count");
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert_eq!((pane.sx, pane.sy), (80, 24), "workload changed pane size");
                assert_eq!(pane.output_generation, 2, "workload was not parsed twice");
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
            parse_twice(&bytes, 50, 112);
        }

        /// Given 1024 wide characters, when warmed, then UTF-8 parsing stays bounded.
        #[test]
        fn utf8() {
            // Given
            let bytes = "世"
                .repeat(1024)
                .into_bytes();
            parse_twice(&bytes, 2275, 10307);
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
            parse_twice(&bytes, 5294, 8329);
        }

        /// Given 200 lines, when warmed, then scrolling stays bounded.
        #[test]
        fn scroll() {
            // Given
            let bytes = b"line\r\n".repeat(200);
            parse_twice(&bytes, 200, 411);
        }
    }

    mod pane_boundaries {
        use super::super::*;
        use crate::terminal::input::test_support::PaneFixture;

        const GOLDEN_SYNC_HOLD: &[u8] = b"";
        const GOLDEN_SYNC_END: &[u8] = b"S1;ZC1;1;ABE";
        const GOLDEN_SYNC_ALT: &[u8] = b"S1;";

        /// Given styled output and a hidden cursor, when the pane is reset, then screen and parser return to ground.
        #[test]
        fn reset_pane_clears_screen_and_modes() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b[31mX\x1b[?25l");

            // When
            input_reset_pane(fixture.core(), fixture.pane());

            // Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!((screen.cursor_x, screen.cursor_y), (0, 0), "cursor was not reset");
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
                        screen.mode,
                        ScreenMode::CURSOR | ScreenMode::WRAP,
                        "screen modes were not reset"
                    );
                    assert_eq!(
                        pane.ictx
                            .as_ref()
                            .unwrap()
                            .state,
                        InputState::Ground,
                        "parser did not return to ground"
                    );
                });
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
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .pane(fixture.pane())
                            .unwrap()
                            .palette
                            .get(Colour::Palette(1)),
                        Some(Colour::Rgb(0xff, 0, 0)),
                        "pane palette did not receive OSC 4"
                    );
                });
            let core = fixture.core();
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            let mut screen = Screen::default();
            screen.init(core, 20, 5, 0);
            let mut parser = InputParser::new_bytes(
                core,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                    client: None,
                },
            );
            input_parse_screen(core, &mut parser, &mut screen, None, WriterTarget::Detached, bytes);
            assert_eq!(
                palette
                    .borrow()
                    .get(Colour::Palette(1)),
                Some(Colour::Rgb(0xff, 0, 0)),
                "paneless palette did not receive OSC 4"
            );
        }

        /// Given a registered pane, when input initializes inside its borrow, then it never re-enters the registry.
        #[test]
        fn init_inside_registry_borrow() {
            // Given
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                let key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("input fixture"));
                registry
                    .pane_mut(key)
                    .unwrap()
                    .key = Some(key);
                key
            });
            // When
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .set_event(&core, None)
            });
            // Then
            assert_eq!(core.input_context_count(), 1, "parser was not registered once");
            let parser = core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .ictx
                    .take()
            });
            drop(parser);
            assert_eq!(core.input_context_count(), 0, "parser registration leaked");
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
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        pane.base()
                            .mode
                            .contains(ScreenMode::SYNC),
                        "sync mode lost"
                    );
                    assert!(pane.sync_dirty[0], "printed row was not held");
                });
            assert_eq!(fixture.tty_bytes(0), GOLDEN_SYNC_HOLD, "sync hold TTY changed");
            // When
            fixture.parse(b"\x1b[?2026l");
            // Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        !pane
                            .base()
                            .mode
                            .contains(ScreenMode::SYNC),
                        "sync mode retained"
                    );
                    assert!(
                        pane.sync_dirty
                            .is_empty(),
                        "dirty rows retained"
                    );
                });
            assert!(
                !fixture
                    .core()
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
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        pane.base()
                            .mode
                            .contains(ScreenMode::SYNC),
                        "sync mode lost"
                    );
                    assert!(
                        pane.base()
                            .saved_grid
                            .is_some(),
                        "alternate screen not selected"
                    );
                });
            // When
            fixture.parse(b"\x1b[?1049;2026lY");
            // Then
            fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        pane.base()
                            .saved_grid
                            .is_none(),
                        "alternate screen retained"
                    );
                    assert!(
                        !pane
                            .base()
                            .mode
                            .contains(ScreenMode::SYNC),
                        "sync mode retained"
                    );
                    assert!(
                        pane.sync_dirty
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
            let clients = core.with_registry(|registry| registry.client_keys());
            core.with_registry_mut(|registry| {
                for (index, &key) in clients
                    .iter()
                    .enumerate()
                {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client
                        .activity_time
                        .tv_sec = index as i64 + 1;
                    client
                        .activity_time
                        .tv_usec = 0;
                    client
                        .tty
                        .flags
                        .insert(TtyFlags::STARTED);
                }
            });

            // When
            fixture.parse(b"\x1b]4;1;?\x1b\\");

            // Then
            assert_eq!(fixture.tty_bytes(0), b"", "older client received the query");
            assert_eq!(fixture.tty_bytes(1), b"\x1b]4;1;?\x1b\\", "recent client query changed");
            assert_eq!(
                core.with_registry(|registry| registry
                    .client(clients[1])
                    .unwrap()
                    .input_requests
                    .len()),
                1,
                "query was not linked to the recent client"
            );
        }
    }

    mod screen_boundaries {
        use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
        use crate::terminal::input::test_support::ReplyFixture;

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
                    .screen
                    .saved_grid
                    .is_none(),
                "alternate screen is still selected"
            );
            let cell = fixture
                .screen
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
            // SAFETY: the fixture holds the process-wide options/locale test guard.
            assert!(!unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) }.is_null());
            fixture.parse(b"\xe4\xb8");

            // When
            fixture.parse(b"\x96\x1b[6n");

            // Then
            assert_eq!(fixture.replies(), b"\x1b[1;3R");
            assert_eq!(
                fixture
                    .screen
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
        use super::super::ReplyDispatch;
        use std::process::Command;

        use crate::app::log::{log_add_level, log_open};
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::{InputOwner, InputParser, InputRequestKind};

        const INPUT_ALLOC_FAILURE_CHILD_ENV: &str = "SOMA_INPUT_ALLOC_FAILURE_CHILD";
        const INPUT_ALLOC_FAILURE_CHILD_TEST: &str =
            "terminal::input::parser::pane::tests::input_allocation::input_parser_allocation_failure_child";

        #[test]
        fn input_parser_box_is_aligned_and_unregisters_on_drop() {
            // The failure test below relies on the 64-byte alignment routing the
            // allocation through posix_memalign.
            assert_eq!(core::mem::align_of::<InputParser>(), 64);
            let core = crate::app::core::test_core();
            let parser = InputParser::new(&core, InputOwner::default());
            assert_eq!((&raw const *parser).addr() % 64, 0);
            assert_eq!(core.input_context_count(), 1);
            drop(parser);
            assert_eq!(core.input_context_count(), 0);
        }

        #[test]
        fn input_request_queue_lifecycle_preserves_order_and_deadline_cleanup() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = crate::app::core::test_core();
            let mut input = InputParser::new(&core, InputOwner::default());
            let owner = DeadlineOwner::Input(
                input
                    .deadline_state()
                    .owner,
            );

            let first = ReplyDispatch::new(&mut input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE);
            let middle = ReplyDispatch::new(&mut input).make_request(InputRequestKind::INPUT_REQUEST_PALETTE);
            let last = ReplyDispatch::new(&mut input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE);
            assert_eq!(
                input
                    .queue
                    .len(),
                3
            );
            assert_eq!(input.first_request_id(), Some(first));
            assert_eq!(core.deadline_count(), 1);
            assert!(core.is_armed(owner, DeadlineKind::InputRequest));

            input.remove_request(middle);
            assert_eq!(
                input
                    .queue
                    .len(),
                2
            );
            assert_eq!(input.first_request_id(), Some(first));
            assert!(
                input
                    .request(last)
                    .request_type
                    == InputRequestKind::INPUT_REQUEST_QUEUE
            );

            input.remove_request(first);
            input.remove_request(last);
            assert!(
                input
                    .queue
                    .is_empty()
            );

            drop(input);
            assert_eq!(core.input_context_count(), 0);
            assert_eq!(core.deadline_count(), 0);
        }

        #[test]
        fn input_parser_allocation_failure_preserves_xcalloc_fatal_contract() {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let run_root = root
                .join("_ref/tmp")
                .join(format!("input-posix-memalign-failure-{}", std::process::id()));
            std::fs::create_dir(&run_root).expect("failed to create allocation-failure test directory");
            let preload = run_root.join("input-posix-memalign-failure.so");
            let compile = Command::new("/usr/bin/timeout")
                .args(["--kill-after=1s", "10s", "cc", "-shared", "-fPIC", "-Werror"])
                .arg(format!("-DINPUT_CTX_SIZE={}", core::mem::size_of::<InputParser>()))
                .arg(root.join("tests/fixtures/input_posix_memalign_failure.c"))
                .arg("-o")
                .arg(&preload)
                .output()
                .expect("failed to launch cc for allocation-failure interposer");
            assert!(
                compile
                    .status
                    .success(),
                "failed to compile allocation-failure interposer:\n{}",
                String::from_utf8_lossy(&compile.stderr),
            );

            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let output = Command::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", INPUT_ALLOC_FAILURE_CHILD_TEST, "--nocapture", "--test-threads=1"])
                .env(INPUT_ALLOC_FAILURE_CHILD_ENV, "1")
                .env("LD_PRELOAD", &preload)
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .output()
                .expect("failed to launch allocation-failure child");
            let log_path = std::fs::read_dir(&run_root)
                .expect("failed to inspect allocation-failure test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect allocation-failure artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-input-allocation-"))
                })
                .expect("allocation failure did not produce a fatal log");
            let fatal_log = std::fs::read_to_string(log_path).expect("failed to read allocation fatal log");
            assert!(
                output
                    .status
                    .code()
                    == Some(1),
                "allocation failure was not fatal: {}\n{fatal_log}",
                output.status,
            );
            let expected = format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                core::mem::size_of::<InputParser>(),
            );
            assert!(
                fatal_log.contains(&expected),
                "allocation failure did not preserve errno and fatal text:\n{fatal_log}",
            );
            std::fs::remove_dir_all(&run_root).expect("failed to clean allocation-failure test directory");
        }

        #[test]
        fn input_parser_allocation_failure_child() {
            if std::env::var_os(INPUT_ALLOC_FAILURE_CHILD_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"input-allocation");
            let core = crate::app::core::test_core();
            // The injected first allocation must fail before any event backend is touched.
            let _input = InputParser::new(&core, InputOwner::default());
            panic!("InputParser::new returned after injected posix_memalign failure");
        }
    }
    mod pending {
        use std::path::Path;
        use std::process::Command;

        use crate::app::core::CoreOwner;
        use crate::config::options::OptionDef;
        use crate::terminal::screen::Screen;

        use super::super::{InputOwner, InputParser, input_parse_screen, input_pending};

        const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
        const PRESERVE_TEST: &str = "terminal::input::parser::pane::tests::pending::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
        const BORROW_TEST: &str =
            "terminal::input::parser::pane::tests::pending::capture_pending_borrows_the_parser_owned_prefix";

        struct ParserFixture {
            context: Box<InputParser>,
            screen: Screen,
            _core: CoreOwner,
        }

        impl ParserFixture {
            fn new() -> Self {
                let core = crate::app::core::test_core();
                {
                    let mut global_options = core
                        .global_options()
                        .borrow_mut();
                    let definition = OptionDef::find(b"extended-keys").expect("extended-keys is in the schema");
                    global_options.set_default(&core, definition);
                }

                let mut screen = Screen::default();
                screen.init(&core, 80, 24, 0);
                let context = InputParser::new(&core, InputOwner::default());
                Self {
                    context,
                    screen,
                    _core: core,
                }
            }

            fn parse(&mut self, bytes: &[u8]) {
                input_parse_screen(
                    &self._core,
                    &mut self.context,
                    &mut self.screen,
                    None,
                    crate::terminal::screen_write::WriterTarget::Detached,
                    bytes,
                );
            }

            fn pending(&self) -> &[u8] {
                input_pending(&self.context)
            }

            fn ground(&mut self) {
                self.context
                    .ground();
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

            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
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
            assert!(
                fixture
                    .context
                    .text
                    .is_pending()
            );
            fixture.ground();
            assert!(
                fixture
                    .pending()
                    .is_empty()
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

            let first = fixture.pending();
            assert_eq!(first, b"\x1b]52;c;truncated");
            assert_eq!(
                first.as_ptr(),
                fixture
                    .pending()
                    .as_ptr()
            );
        }
    }
}
