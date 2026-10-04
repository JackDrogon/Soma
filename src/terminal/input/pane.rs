use super::*;
use crate::terminal::screen_write::WriterScreen;
use std::time::{SystemTime, UNIX_EPOCH};

/// Resets a pane's screen, cell and pending sequence without retaining a registry borrow across output.
pub(crate) fn input_reset_pane(core: &CoreState, pane: PaneKey) {
    let (owner, mode_active) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane)
            .expect("reset pane is registered");
        let owner = pane
            .input_parser_owner()
            .expect("input pane has no parser");
        (
            owner,
            pane.current_mode_id()
                .is_some(),
        )
    });
    let extended_keys = core
        .options(OptionOwner::Global)
        .number(b"extended-keys")
        == 2;
    core.with_input_parser(owner, |parser| {
        parser.reset_cell();
        let mut writer = input_pane_writer(core, pane, mode_active);
        writer.reset(extended_keys);
        writer.finish();
        parser.writer = writer.into_state();
        parser.clear(core);
        parser.state = InputState::Ground;
        parser.flags = InputFlags::empty();
    })
    .expect("reset parser is registered");
}

/// A writer on the pane's own screen; it only redraws the pane when no mode
/// covers it.
fn input_pane_writer(core: &CoreState, pane: PaneKey, mode_active: bool) -> ScreenWriter<'_> {
    if !mode_active {
        return ScreenWriter::start_moved(core, pane);
    }
    let screen = core.with_registry_mut(|registry| {
        registry
            .pane_mut(pane)
            .expect("writer pane is registered")
            .take_base()
    });
    ScreenWriter::start(
        core,
        WriterScreen::Moved {
            core,
            pane,
            screen: Some(screen),
        },
    )
}

/// Parses the output the pane has received since the last call.
pub(crate) fn input_parse_pane(core: &CoreState, pane: PaneKey) {
    let (ingress, consumed) = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane)
            .expect("input pane is registered");
        let ingress = pane
            .endpoint_mut()
            .map_or_else(Vec::new, |endpoint| endpoint.take_ingress());
        let consumed = Pane::consumed_input(pane.base_offset(), *pane.output_offset(), ingress.len());
        if consumed != ingress.len() {
            let elapsed = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap();
            pane.record_output_time(elapsed.as_secs() as i64);
        }
        (ingress, consumed)
    });
    let length = ingress.len() - consumed;
    // Endpoint events, control output and pipe forwarding run outside this synchronous parse.
    input_parse_buffer(core, pane, &ingress[consumed..]);
    core.with_registry_mut(|registry| {
        if let Some(pane) = registry.pane_mut(pane) {
            if let Some(endpoint) = pane.endpoint_mut() {
                endpoint.restore_ingress(ingress);
            }
            let unread = pane.unread_len(*pane.output_offset());
            pane.output_offset_mut()
                .advance(unread, length);
        }
    });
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
        pane.bump_output_generation();
        pane.window_key()
            .expect("activity window key")
    });
    core.windows()
        .update_activity(window);
    let notify = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane)
            .expect("active input pane is registered");
        let notify = !pane
            .flags()
            .contains(PaneFlags::ACTIVITY);
        pane.insert_flags(PaneFlags::ACTIVITY | PaneFlags::CHANGED);
        if pane
            .current_mode_id()
            .is_some()
        {
            pane.insert_flags(PaneFlags::UNSEENCHANGES);
        }
        notify
    });
    if notify {
        Events::new(core).fire(Notification::PaneActivity(NotificationData::for_pane_key(core, pane)));
    }

    let Some((owner, mode_active, id)) = core.with_registry(|registry| {
        let pane = registry.pane(pane)?;
        let id = pane.id();
        let owner = pane
            .input_parser_owner()
            .expect("input pane has no parser");
        Some((
            owner,
            pane.current_mode_id()
                .is_some(),
            id,
        ))
    }) else {
        return;
    };
    core.with_input_parser(owner, |parser| {
        let mut writer = input_pane_writer(core, pane, mode_active);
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
    })
    .expect("input parser is registered");
}

/// Parses `bytes` into `screen`, redrawing through `callback`.
pub(crate) fn input_parse_screen<'a>(
    core: &'a CoreState,
    parser: &mut InputParser,
    screen: impl Into<WriterScreen<'a>>,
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
    mod live_screen {
        use super::super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// A style whose formatted colour changes when parsing advances the cursor.
        fn set_style(fixture: &PaneFixture, style: &[u8]) {
            fixture
                .core()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"window-style", style, false);
                    pane.insert_flags(PaneFlags::STYLECHANGED);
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
            let events = Events::new(fixture.core());
            let sink = events.add_sink(b"pane-title-changed", move |context| {
                let title = context
                    .core()
                    .with_registry(|registry| {
                        registry
                            .pane(pane)
                            .unwrap()
                            .with_screen(|screen| {
                                screen
                                    .title()
                                    .to_vec()
                            })
                    });
                observed
                    .borrow_mut()
                    .push(title);
            });

            // When
            fixture.parse(b"\x1b]2;t\x1b\\");

            // Then
            assert_eq!(*titles.borrow(), [b"t".to_vec()], "subscriber read a stale title");
            events.remove_sink(sink);
        }
    }

    mod hot_path {
        use crate::terminal::input::test_support::PaneFixture;

        /// A single attached client on an 80x24 pane, warmed with the same workload once.
        fn parse_twice(bytes: &[u8], expected_allocations: u64) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let size = crate::geometry::Size {
                width: 80,
                height: 24,
            };
            crate::mux::window::window_pane_resize(core, fixture.pane(), size);
            let window = core.with_registry_mut(|registry| {
                let window = registry
                    .pane(fixture.pane())
                    .unwrap()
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
                let tty = client.tty_mut();
                tty.set_size(size, tty.cell_pixels());
                window
            });
            crate::terminal::tty::TtyViewport::update_window(core, window);
            core.with_registry_mut(|registry| {
                let clients = registry.client_keys();
                registry
                    .client_mut(clients[0])
                    .unwrap()
                    .apply_flags(
                        crate::app::server_client::ClientFlags::empty(),
                        crate::app::server_client::ClientFlags::REDRAW_WINDOW
                            | crate::app::server_client::ClientFlags::REDRAW_STATUS,
                    );
            });
            fixture.parse(bytes);

            // When
            let allocations_before = crate::process::tests::allocation_stats::count();
            fixture.parse(bytes);
            let allocations = crate::process::tests::allocation_stats::count() - allocations_before;

            // Then
            assert_eq!(allocations, expected_allocations, "warmed parse allocation count");
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                assert_eq!(
                    pane.size(),
                    crate::geometry::Size {
                        width: 80,
                        height: 24
                    },
                    "workload changed pane size"
                );
                assert_eq!(pane.output_generation(), 2, "workload was not parsed twice");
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
            parse_twice(&bytes, 50);
        }

        /// Given 1024 wide characters, when warmed, then UTF-8 parsing stays bounded.
        #[test]
        fn utf8() {
            // Given
            let bytes = "世"
                .repeat(1024)
                .into_bytes();
            parse_twice(&bytes, 2275);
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
            parse_twice(&bytes, 5294);
        }

        /// Given 200 lines, when warmed, then scrolling stays bounded.
        #[test]
        fn scroll() {
            // Given
            let bytes = b"line\r\n".repeat(200);
            parse_twice(&bytes, 200);
        }
    }

    mod pane_boundaries {
        use super::super::*;
        use crate::terminal::input::test_support::PaneFixture;
        use crate::terminal::screen::Screen;
        use jiff::Timestamp;

        const GOLDEN_SYNC_HOLD: &[u8] = b"";
        const GOLDEN_SYNC_END: &[u8] = b"S1;ZC1;1;ABE";
        const GOLDEN_SYNC_ALT: &[u8] = b"S1;";

        /// A 20x5 pane whose always-visible scrollbar reserves columns through option changes.
        fn enable_scrollbars(fixture: &PaneFixture) -> u32 {
            let core = fixture.core();
            core.global_window_options()
                .borrow_mut()
                .set_number(b"pane-scrollbars", 2);
            crate::app::option_changes::OptionChanges::new(core).push(b"pane-scrollbars");
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                pane.remove_flags(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR);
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
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.size()
                            .width,
                        20,
                        "alternate screen still reserves the scrollbar"
                    );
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
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.size()
                            .width,
                        reserved_width,
                        "scrollbar reservation was not restored"
                    );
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
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let grid = pane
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
                        PaneFlags::ACTIVITY | PaneFlags::CHANGED | PaneFlags::REDRAWSCROLLBAR,
                        "scrollbar redraw flags changed"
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
            input_reset_pane(fixture.core(), fixture.pane());

            // Then
            let owner = fixture
                .core()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let screen = pane.base();
                    assert_eq!(screen.cursor(), crate::geometry::Point::default(), "cursor was not reset");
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
            fixture
                .core()
                .with_input_parser(owner, |parser| {
                    assert_eq!(parser.state, InputState::Ground, "parser did not return to ground");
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
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .pane(fixture.pane())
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
            screen.init(core, 20, 5, 0);
            let parser = InputParserHandle::new_bytes(
                core,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                    client: None,
                },
            );
            core.with_input_parser(parser.owner(), |parser| {
                input_parse_screen(core, parser, &mut screen, None, WriterTarget::Detached, bytes);
            })
            .unwrap();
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
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let pane = fixture.pane();
            let parser = core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .take_input_parser()
            });
            let old_owner = parser
                .as_ref()
                .unwrap()
                .owner();
            drop(parser);
            assert_eq!(core.with_input_parser(old_owner, |_| ()), None, "old parser registration leaked");
            // When
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .set_event(core, None)
            });
            // Then
            let parser = core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .take_input_parser()
            });
            let owner = parser
                .as_ref()
                .unwrap()
                .owner();
            assert_eq!(core.with_input_parser(owner, |_| ()), Some(()), "parser was not registered");
            drop(parser);
            assert_eq!(core.with_input_parser(owner, |_| ()), None, "parser registration leaked");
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
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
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
            fixture
                .core()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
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
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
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
            let clients = core.with_registry(|registry| registry.client_keys());
            core.with_registry_mut(|registry| {
                for (index, &key) in clients
                    .iter()
                    .enumerate()
                {
                    let client = registry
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
                core.with_registry(|registry| registry
                    .client(clients[1])
                    .unwrap()
                    .input_requests()
                    .len()),
                1,
                "query was not linked to the recent client"
            );
        }
    }

    mod screen_boundaries {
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
                    .saved_grid()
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
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::{InputOwner, InputParserHandle, InputRequestKind};

        #[test]
        fn input_parser_unregisters_on_drop() {
            let core = crate::app::core::test_support::test_core();
            let parser = InputParserHandle::new(&core, InputOwner::default());
            let owner = parser.owner();
            assert_eq!(core.with_input_parser(owner, |_| ()), Some(()));
            drop(parser);
            assert_eq!(core.with_input_parser(owner, |_| ()), None);
        }

        #[test]
        fn input_request_queue_lifecycle_preserves_order_and_deadline_cleanup() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let handle = InputParserHandle::new(&core, InputOwner::default());
            let owner = DeadlineOwner::Input(handle.owner());

            core.with_input_parser(handle.owner(), |input| {
                let first = ReplyDispatch::new(&core, input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE);
                let middle =
                    ReplyDispatch::new(&core, input).make_request(InputRequestKind::INPUT_REQUEST_PALETTE);
                let last = ReplyDispatch::new(&core, input).make_request(InputRequestKind::INPUT_REQUEST_QUEUE);
                assert_eq!(
                    input
                        .queue
                        .len(),
                    3
                );
                assert_eq!(input.first_request_id(), Some(first));
                assert!(core.is_armed(owner, DeadlineKind::InputRequest));

                input.remove_request(&core, middle);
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

                input.remove_request(&core, first);
                input.remove_request(&core, last);
                assert!(
                    input
                        .queue
                        .is_empty()
                );
            })
            .unwrap();
            drop(handle);
            let DeadlineOwner::Input(input_owner) = owner else {
                unreachable!()
            };
            assert_eq!(core.with_input_parser(input_owner, |_| ()), None);
            assert!(!core.is_armed(owner, DeadlineKind::InputRequest));
        }
    }
    mod pending {
        use std::path::Path;
        use std::process::Command;

        use crate::app::core::CoreOwner;
        use crate::config::options::OptionDef;
        use crate::terminal::screen::Screen;

        use super::super::{InputOwner, input_parse_screen};

        const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
        const PRESERVE_TEST: &str = "terminal::input::parser::pane::tests::pending::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
        const BORROW_TEST: &str =
            "terminal::input::parser::pane::tests::pending::capture_pending_borrows_the_parser_owned_prefix";

        struct ParserFixture {
            context: crate::terminal::input::InputParserHandle,
            screen: Screen,
            _core: CoreOwner,
        }

        impl ParserFixture {
            fn new() -> Self {
                let core = crate::app::core::test_support::test_core();
                {
                    let mut global_options = core
                        .global_options()
                        .borrow_mut();
                    let definition = OptionDef::find(b"extended-keys").expect("extended-keys is in the schema");
                    global_options.set_default(&core, definition);
                }

                let mut screen = Screen::default();
                screen.init(&core, 80, 24, 0);
                let context = crate::terminal::input::InputParserHandle::new(&core, InputOwner::default());
                Self {
                    context,
                    screen,
                    _core: core,
                }
            }

            fn parse(&mut self, bytes: &[u8]) {
                self._core
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| {
                            input_parse_screen(
                                &self._core,
                                parser,
                                &mut self.screen,
                                None,
                                crate::terminal::screen_write::WriterTarget::Detached,
                                bytes,
                            );
                        },
                    )
                    .unwrap();
            }

            fn pending(&self) -> Vec<u8> {
                self._core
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
                self._core
                    .with_input_parser(
                        self.context
                            .owner(),
                        |parser| parser.ground(&self._core),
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

            fixture
                ._core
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
