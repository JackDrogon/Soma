use super::ServerBorrow;
use crate::deadline::{DeadlineKind, DeadlineOwner};
use crate::emulator::input::{Suspend, input_parse_buffer};
use crate::emulator::input_effects::{InputEffect, InputEffects};
use crate::emulator::input_notifications::InputNotice;
use crate::emulator::pane_facts::PaneFacts;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::Panes;
use crate::server::ServerActions;
use crate::server::input_effects;
use crate::server::layout_fix::fix_panes;

/// Parses new endpoint ingress after pipe/control forwarding, then restores and advances the buffer.
/// This is the server use case corresponding to `input_parse_pane()`; no store borrow crosses parsing.
///
/// # Panics
/// Panics if output timing precedes the epoch or a live input pane lacks required model/parser state.
pub(crate) fn parse_input(server: ServerBorrow<'_>, pane: PaneKey) {
    // Step 1: record output time and take the unread batch before activity delivery.
    let panes = Panes::new(server.mux());
    let (ingress, consumed) = panes.take_input(pane);
    let length = ingress.len() - consumed;
    // Step 2: share the same parse/effect boundary as command-supplied pane input.
    parse_buffer(server, pane, &ingress[consumed..]);
    // Step 3: recheck storage before restoring ingress; notification delivery may retire the pane.
    panes.restore_input(pane, ingress, length);
}

/// Commits activity, delivers its initial notice, then parses and executes the batch's ordered effects.
/// Empty batches do nothing. Model facts are sampled after activity reentry and before parser acquisition.
///
/// # Panics
/// Panics if the input pane/process/window or its parser registration is missing at its required step.
pub fn parse_buffer(server: ServerBorrow<'_>, pane: PaneKey, bytes: &[u8]) {
    let mux = server.mux();
    let formats = server.formats();
    if bytes.is_empty() {
        return;
    }
    // Step 1: activity is observable before parsing, including the pre-parse screen cursor.
    let mut effects = InputEffects::new();
    let mode = formats
        .pane_mode_facts(pane)
        .expect("input pane is registered");
    let (id, notify) = Panes::new(mux).commit_input_activity(pane, mode.active);
    if notify {
        effects.push(InputEffect::Notice(InputNotice::Activity(pane)));
        input_effects::flush(server, &mut effects);
    }
    // Step 2: activity callbacks have returned; sample the surviving pane's stable model facts.
    let facts = server
        .ui()
        .pane_facts(pane);
    let Some(mut facts) = facts else { return };
    let mut remaining = bytes;
    loop {
        let (consumed, suspend) =
            server.with_input(None, |input| input_parse_buffer(input, pane, id, remaining, facts, &mut effects));
        remaining = &remaining[consumed..];
        match suspend {
            Some(Suspend::AlternateScreen {
                on,
            }) => facts = repair_alternate_screen(server, pane, on),
            None => break,
        }
    }
    // Step 3: the writer and parser lease have returned before any effect can re-enter the stores.
    input_effects::flush(server, &mut effects);
}

/// Completes screen_write_alternateon/off's layout work before later mode parameters or input bytes.
/// No parser, model or screen borrow crosses layout repair or resize delivery.
fn repair_alternate_screen(server: ServerBorrow<'_>, key: PaneKey, on: bool) -> PaneFacts {
    let facts = if on {
        prepare_alternate_on(server, key)
    } else {
        repair_alternate_off(server, key)
    };
    ServerActions::new(server).redraw_window_borders(facts.window);
    facts
}

/// Clears preexisting resizes before layout repair, then delivers the final size exactly once if needed.
fn prepare_alternate_on(server: ServerBorrow<'_>, key: PaneKey) -> PaneFacts {
    let mux = server.mux();
    let (window, pending_resize) = mux.with_registry_and_pane_process_mut(|registry, processes| {
        let pane = registry
            .pane_mut(key)
            .expect("writer pane is registered");
        let pending = if let Some(record) = processes.get_mut(key) {
            let io = record.io_mut();
            let pending = io.has_pending_resizes();
            io.clear_pending_resizes();
            pending
        } else {
            false
        };
        (
            pane.window_key()
                .expect("writer pane window key"),
            pending,
        )
    });
    mux.deadlines()
        .disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneResize);
    fix_panes(server, window, None);
    mux.with_registry_and_pane_process(|registry, processes| {
        let pane = registry
            .pane(key)
            .expect("writer pane is registered");
        let Some(record) = processes.get(key) else { return };
        let io = record.io();
        if pending_resize || io.has_pending_resizes() {
            let window = registry
                .window_storage(window)
                .expect("writer window is registered");
            io.send_resize(
                pane.id()
                    .get(),
                pane.size(),
                window.pixels(),
            );
        }
    });
    mux.with_pane_process_mut(key, |record| {
        record
            .io_mut()
            .clear_pending_resizes();
    });
    server
        .ui()
        .pane_facts(key)
        .expect("writer pane is registered")
}

/// Restores pane geometry after the base screen has returned to its slot.
fn repair_alternate_off(server: ServerBorrow<'_>, key: PaneKey) -> PaneFacts {
    let window = server
        .mux()
        .with_registry(|registry| {
            let pane = registry
                .pane(key)
                .expect("writer pane is registered");
            pane.window_key()
                .expect("writer pane window key")
        });
    fix_panes(server, window, None);
    server
        .ui()
        .pane_facts(key)
        .expect("writer pane is registered")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::ScreenMode;
    use crate::server::test_support::PaneFixture;

    mod command_result {
        use crate::server::test_support::PaneFixture;

        /// Given OSC command events, when formatted, then an absent result is empty and byte statuses are decimal.
        #[test]
        fn shell_results_keep_absent_and_completed_output() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            for (input, expected) in [
                (b"".as_slice(), b"".as_slice()),
                (b"\x1b]133;C\x07", b""),
                (b"\x1b]133;D;0\x07", b"0"),
                (b"\x1b]133;C\x07\x1b]133;D;255\x07", b"255"),
                (b"\x1b]133;C\x07", b""),
            ] {
                // When
                fixture.parse(input);
                let mut tree = crate::server::test_support::format_tree(server);
                tree.defaults_by_key(None, None, None, Some(fixture.pane()));
                let output = tree.expand(b"#{pane_command_status}");

                // Then
                assert_eq!(output, expected, "input {input:?}");
            }
        }
    }

    /// Output formats read the companion without altering parser generation or the timestamp sentinel.
    #[test]
    fn output_formats_read_io_metadata_and_preserve_the_zero_time_sentinel() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let key = fixture.pane();
        let mut tree = crate::server::test_support::format_tree(server);
        tree.defaults_by_key(None, None, None, Some(key));
        assert_eq!(tree.expand(b"#{pane_output_generation}|#{pane_last_output_time}"), b"0|");
        server
            .mux()
            .with_pane_process_mut(key, |record| {
                record
                    .io_mut()
                    .record_output_time(123)
            });
        fixture.parse(b"A");
        fixture.parse(b"");
        assert_eq!(tree.expand(b"#{pane_output_generation}|#{pane_last_output_time}"), b"1|123");
        server
            .mux()
            .with_pane_process_mut(key, |record| {
                record
                    .io_mut()
                    .record_output_time(0)
            });
        assert_eq!(tree.expand(b"#{pane_output_generation}|#{pane_last_output_time}"), b"1|");
    }

    mod refresh {
        use crate::emulator::pane_screens::ScreenFlags;
        use crate::format::pane_styles::PaneStyles;
        use crate::kernel::cell::Cell;
        use crate::kernel::colour::Colour;
        use crate::kernel::model_key::PaneKey;
        use crate::server::ServerBorrow;

        /// Adapts the current default-colour entry point to an owned result for assertions.
        fn colours(server: ServerBorrow<'_>, key: PaneKey) -> (Cell, u32) {
            PaneStyles::new(server.formats(), key).colours()
        }

        /// C tty.c:2986–3023, screen-redraw.c:1244,1461: OSC 10/11 defaults reach later queries and writing in one block.
        #[test]
        fn osc_defaults_are_visible_to_queries_and_the_following_screen_write() {
            use crate::server::test_support::PaneFixture;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let key = fixture.pane();
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.options_mut()
                    .set_string(b"window-active-style", b"fg=#{pane_fg},bg=#{pane_bg}", false);
                mux.screens()
                    .mark_style_changed(pane.model_key(), false);
            });
            let _ = colours(server, key);

            fixture.parse(b"\x1b]10;#112233\x07\x1b]11;#445566\x07\x1b]10;?\x07\x1b]11;?\x1b\\A");

            assert_eq!(fixture.replies(), b"\x1b]10;rgb:1111/2222/3333\x07\x1b]11;rgb:4444/5555/6666\x1b\\");
            assert!(
                !mux.screens()
                    .flags(key)
                    .contains(ScreenFlags::STYLECHANGED),
                "same-batch tty output must consume the style change before a later colour query"
            );
            let [(normal, _), (active, _)] = mux
                .screens()
                .window_styles(key);
            for cached in [normal, active] {
                assert_eq!(
                    (cached.foreground, cached.background),
                    (Colour::Rgb(0x11, 0x22, 0x33), Colour::Rgb(0x44, 0x55, 0x66))
                );
            }
            let (cell, dim) = colours(server, key);
            assert_eq!(
                (cell.foreground, cell.background, dim),
                (Colour::Rgb(0x11, 0x22, 0x33), Colour::Rgb(0x44, 0x55, 0x66), 0)
            );
            mux.screens()
                .with_pane(key, |screens| {
                    assert_eq!(
                        screens
                            .base()
                            .grid()
                            .view_cell(0, 0)
                            .character
                            .as_bytes(),
                        b"A"
                    );
                    assert_eq!(
                        screens
                            .base()
                            .cursor_x(),
                        1
                    );
                    assert_eq!(
                        screens
                            .colour_palette()
                            .foreground(),
                        cell.foreground
                    );
                    assert_eq!(
                        screens
                            .colour_palette()
                            .background(),
                        cell.background
                    );
                })
                .unwrap();
        }
    }

    mod terminal_state {
        use crate::server::test_support::PaneFixture;

        /// Given terminal sequences, when screen callbacks expand, then their byte values reflect the live screen.
        #[test]
        fn callbacks_read_cursor_modes_metadata_and_scroll_region() {
            let format_cb_cursor_x = crate::format::test_support::callbacks::string_builtin(b"cursor_x");
            let format_cb_cursor_y = crate::format::test_support::callbacks::string_builtin(b"cursor_y");
            let format_cb_cursor_character =
                crate::format::test_support::callbacks::string_builtin(b"cursor_character");
            let format_cb_cursor_shape = crate::format::test_support::callbacks::string_builtin(b"cursor_shape");
            let format_cb_cursor_colour =
                crate::format::test_support::callbacks::string_builtin(b"cursor_colour");
            let format_cb_bracket_paste_flag =
                crate::format::test_support::callbacks::string_builtin(b"bracket_paste_flag");
            let format_cb_mouse_sgr_flag =
                crate::format::test_support::callbacks::string_builtin(b"mouse_sgr_flag");
            let format_cb_pane_title = crate::format::test_support::callbacks::string_builtin(b"pane_title");
            let format_cb_pane_path = crate::format::test_support::callbacks::string_builtin(b"pane_path");
            let format_cb_pane_pb_state =
                crate::format::test_support::callbacks::string_builtin(b"pane_pb_state");
            let format_cb_pane_pb_progress =
                crate::format::test_support::callbacks::string_builtin(b"pane_pb_progress");
            let format_cb_scroll_region_upper =
                crate::format::test_support::callbacks::string_builtin(b"scroll_region_upper");
            let format_cb_scroll_region_lower =
                crate::format::test_support::callbacks::string_builtin(b"scroll_region_lower");
            let format_cb_pane_tabs = crate::format::test_support::callbacks::string_builtin(b"pane_tabs");
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b]0;format-title\x07\x1b]7;file:///format-path\x07\x1b]9;4;2;42\x07");
            fixture.parse(b"\x1b]12;#123456\x07\x1b[6 q\x1b[2;4r\x1b[?2004h\x1b[?1006h\x1b[3;5HQ\x1b[D");
            let server = fixture
                .fixture()
                .borrow();
            let mut tree = crate::server::test_support::format_tree(server);
            server
                .mux()
                .with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));
            let cases: [(crate::format::StringCallback, &[u8]); 13] = [
                (format_cb_cursor_x, b"4"),
                (format_cb_cursor_y, b"2"),
                (format_cb_cursor_character, b"Q"),
                (format_cb_cursor_shape, b"bar"),
                (format_cb_cursor_colour, b"#123456"),
                (format_cb_bracket_paste_flag, b"1"),
                (format_cb_mouse_sgr_flag, b"1"),
                (format_cb_pane_title, b"format-title"),
                (format_cb_pane_path, b"file:///format-path"),
                (format_cb_pane_pb_state, b"error"),
                (format_cb_pane_pb_progress, b"42"),
                (format_cb_scroll_region_upper, b"1"),
                (format_cb_scroll_region_lower, b"3"),
            ];

            // When / Then
            for (index, (callback, expected)) in cases
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    callback(&mut tree)
                        .unwrap()
                        .as_slice(),
                    expected,
                    "callback {index}"
                );
            }
            assert_eq!(
                format_cb_pane_tabs(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"8,16"
            );
            assert_eq!(crate::format::test_support::callbacks::history_counts(&tree), Some((5, 10, 0)));
        }

        /// Given a saved main-screen cursor, when the alternate screen is entered, then saved and live positions differ.
        #[test]
        fn alternate_callbacks_keep_the_saved_main_cursor() {
            let format_cb_alternate_on = crate::format::test_support::callbacks::string_builtin(b"alternate_on");
            let format_cb_alternate_saved_x =
                crate::format::test_support::callbacks::string_builtin(b"alternate_saved_x");
            let format_cb_alternate_saved_y =
                crate::format::test_support::callbacks::string_builtin(b"alternate_saved_y");
            let format_cb_cursor_x = crate::format::test_support::callbacks::string_builtin(b"cursor_x");
            let format_cb_cursor_y = crate::format::test_support::callbacks::string_builtin(b"cursor_y");
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b[3;5H\x1b[?1049h\x1b[2;3H");
            let server = fixture
                .fixture()
                .borrow();
            let mut tree = crate::server::test_support::format_tree(server);
            server
                .mux()
                .with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));

            // When / Then
            assert_eq!(
                format_cb_alternate_on(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"1"
            );
            assert_eq!(
                format_cb_alternate_saved_x(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"4"
            );
            assert_eq!(
                format_cb_alternate_saved_y(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"2"
            );
            assert_eq!(
                format_cb_cursor_x(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"2"
            );
            assert_eq!(
                format_cb_cursor_y(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"1"
            );
            fixture.parse(b"\x1b[?1049l");
            assert_eq!(
                format_cb_alternate_on(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"0"
            );
            assert_eq!(
                format_cb_cursor_x(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"4"
            );
            assert_eq!(
                format_cb_cursor_y(&mut tree)
                    .unwrap()
                    .as_slice(),
                b"2"
            );
        }
    }

    mod theme {
        use crate::emulator::pane_screens::ScreenFlags;
        use crate::kernel::theme::ClientTheme;
        use crate::server::test_support::PaneFixture;
        use crate::ui::test_support as U;

        /// Given a cursor-dependent background, when theme updates are enabled, then the saved theme is live.
        #[test]
        fn theme_updates_follow_live_style() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let style = b"bg=#{?#{==:#{cursor_x},1},white,black}";

            for (input, expected) in
                [(b"".as_slice(), ClientTheme::THEME_DARK), (b"A".as_slice(), ClientTheme::THEME_LIGHT)]
            {
                // When
                fixture.parse(input);
                fixture
                    .fixture()
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        let pane = registry
                            .pane_mut(fixture.pane())
                            .unwrap();
                        pane.options_mut()
                            .set_string(b"window-style", style, false);
                        server
                            .mux()
                            .screens()
                            .mark_style_changed(pane.model_key(), false);
                    });
                fixture.parse(b"\x1b[?2031h");

                // Then
                assert_eq!(
                    fixture
                        .fixture()
                        .borrow()
                        .ui()
                        .with_pane_ui(fixture.pane(), U::pane_ui::last_theme),
                    Some(expected)
                );
            }
        }

        /// Theme queries commit presentation before clearing the pending flag and emitting the exact reply.
        #[test]
        fn theme_query_records_state_clears_pending_and_preserves_reply_bytes() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            for (style, theme, reply) in [
                (b"bg=white".as_slice(), ClientTheme::THEME_LIGHT, b"\x1b[?997;2n".as_slice()),
                (b"bg=black".as_slice(), ClientTheme::THEME_DARK, b"\x1b[?997;1n".as_slice()),
            ] {
                mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"window-style", style, false);
                    mux.screens()
                        .mark_style_changed(pane.model_key(), true);
                });
                fixture.parse(b"\x1b[?996n");
                assert_eq!(fixture.replies(), reply);
                assert_eq!(
                    server
                        .ui()
                        .with_pane_ui(fixture.pane(), U::pane_ui::last_theme),
                    Some(theme)
                );
                mux.with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    assert!(
                        !mux.screens()
                            .flags(pane.model_key())
                            .contains(ScreenFlags::THEMECHANGED)
                    );
                });
            }
        }
    }

    mod screen_writer {
        #[test]
        fn obscured_collected_text_redraws_only_the_clipped_span() {
            use crate::kernel::geometry::Point;
            use crate::server::test_support::PaneFixture;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for (x, expected) in [(-2, b"S1;ZC1;1;2345".as_slice()), (18, b"S1;ZC1;19;01")] {
                let fixture = PaneFixture::new(1);
                fixture
                    .fixture()
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(fixture.pane())
                            .unwrap()
                            .set_position(Point {
                                x,
                                y: 0,
                            });
                    });
                fixture.parse(b"012345");
                assert_eq!(fixture.tty_bytes(0), expected, "pane x={x}");
            }
        }

        #[test]
        fn insert_mode_redraws_visible_spans_without_shifting_an_obscuring_pane() {
            use crate::kernel::geometry::{Point, Size};
            use crate::mux::spawn::SpawnFlags;
            use crate::server::layout_fix::resize_pane;
            use crate::server::test_support::PaneFixture;
            use crate::tty::test_support::term_caps;

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let client = server
                .clients()
                .with_clients(|clients| clients.client_keys()[0]);
            server
                .clients()
                .with_clients_mut(|clients| {
                    let mut term = Box::new(term_caps::unregistered(b"test"));
                    for capability in [b"cup=C%i%p1%d;%p2%d;".as_slice(), b"ich=INSERT%p1%d;", b"sgr0=Z"] {
                        term.apply(capability, false);
                    }
                    clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut()
                        .install_term(term);
                });
            fixture.parse(b"abcdefghijklmnopqrst");
            let before = fixture
                .tty_bytes(0)
                .len();
            let window = mux.with_registry(|registry| {
                registry
                    .pane(fixture.pane())
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            let floating = crate::server::pane_create::add_pane(server, window, None, 0, SpawnFlags::FLOATING);
            mux.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .unwrap();
                let cell = crate::mux::test_support::layout_tree::create(window.layout_mut(), None);
                window
                    .layout_mut()
                    .set_floating(cell, true);
                let pane = registry
                    .pane_mut(floating)
                    .unwrap();
                pane.set_layout_cell(Some(cell));
                pane.set_position(Point {
                    x: 6,
                    y: 0,
                });
                pane.options_mut()
                    .set_number(b"pane-border-lines", 6);
            });
            resize_pane(
                server,
                floating,
                Size {
                    width: 8,
                    height: 2,
                },
            );

            fixture.parse(b"\x1b[1;1H\x1b[4hX\x1b[4l");

            let output = fixture.tty_bytes(0);
            let emitted = &output[before..];
            assert!(
                !emitted
                    .windows(6)
                    .any(|bytes| bytes == b"INSERT"),
                "{emitted:?}"
            );
            assert!(
                emitted
                    .windows(6)
                    .any(|bytes| bytes == b"Xabcde"),
                "{emitted:?}"
            );
            assert!(
                emitted
                    .windows(6)
                    .any(|bytes| bytes == b"nopqrs"),
                "{emitted:?}"
            );
            mux.with_registry_and_screens(|_, screens| {
                let pane = screens
                    .get(fixture.pane())
                    .unwrap();
                assert_eq!(
                    pane.base()
                        .grid()
                        .view_string_cells(0, 0, 20),
                    b"Xabcdefghijklmnopqrs"
                );
            });
        }

        #[test]
        fn alternate_entry_delivers_preexisting_pending_resize() {
            use crate::process::PaneResize;
            use crate::runtime::test_support::pending_endpoint;
            use crate::server::test_support::PaneFixture;
            use rustix::termios::{Winsize, tcgetwinsize};

            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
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
                let io = record.io_mut();
                io.install_endpoint(*pending_endpoint(master, true, true));
                io.queue_resize(PaneResize::new(20, 5, 80, 24));
            });

            fixture.parse(b"\x1b[?1049h");

            let size = tcgetwinsize(&slave).unwrap();
            assert_eq!((size.ws_col, size.ws_row), (20, 5));
            assert_eq!(
                mux.with_pane_process(fixture.pane(), |record| record
                    .io()
                    .has_pending_resizes()),
                Some(false)
            );
            assert!(
                !mux.deadlines()
                    .is_armed(
                        crate::deadline::DeadlineOwner::Pane(fixture.pane()),
                        crate::deadline::DeadlineKind::PaneResize
                    )
            );
        }

        mod flush_state {
            mod collected_columns {
                use crate::kernel::geometry::Point;
                use crate::server::test_support::PaneFixture;

                /// Given a collected run, when flushed at a pane offset, then clipping preserves its visible bytes.
                #[test]
                fn pane_offsets_clip_runs_without_a_missing_cursor_column() {
                    // Given
                    for (x, expected) in
                        // A pane crossing the window edge is obscured, so its run is redrawn as a line (attributes
                        // reset before the cursor moves) rather than written as cells.
                        [
                            (0, b"S1;C1;1;Z012345".as_slice()),
                            (-2, b"S1;ZC1;1;2345"),
                            (18, b"S1;ZC1;19;01"),
                        ]
                    {
                        let runtime = crate::runtime::build_current_thread().unwrap();
                        let _entered = runtime.enter();
                        let fixture = PaneFixture::new(1);
                        fixture
                            .fixture()
                            .borrow()
                            .mux()
                            .with_registry_mut(|registry| {
                                registry
                                    .pane_mut(fixture.pane())
                                    .unwrap()
                                    .set_position(Point {
                                        x,
                                        y: 0,
                                    });
                            });

                        // When
                        fixture.parse(b"012345");

                        // Then
                        assert_eq!(fixture.tty_bytes(0), expected, "pane x={x}");
                    }
                }

                /// Given a collected run outside the window rows, when flushed, then no terminal bytes are emitted.
                #[test]
                fn rows_outside_the_window_emit_nothing() {
                    // Given
                    let runtime = crate::runtime::build_current_thread().unwrap();
                    let _entered = runtime.enter();
                    let fixture = PaneFixture::new(1);
                    fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry_mut(|registry| {
                            registry
                                .pane_mut(fixture.pane())
                                .unwrap()
                                .set_position(Point {
                                    x: 0,
                                    y: 5,
                                });
                        });

                    // When
                    fixture.parse(b"hidden");

                    // Then
                    assert!(
                        fixture
                            .tty_bytes(0)
                            .is_empty(),
                        "hidden row emitted terminal bytes"
                    );
                }
            }
        }

        mod pane_boundaries {
            use crate::emulator::pane_screens::ScreenFlags;
            use crate::kernel::client_flags::ClientFlags;
            use crate::kernel::colour::Colour;
            use crate::server::test_support::PaneFixture;
            use crate::server::test_support::client_tty::tty_bytes;

            /// DROP suppresses emission, not screen mutation, and clearing it admits subsequent output.
            #[test]
            fn dropped_output_updates_the_grid_without_requesting_redraw() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(2);
                let server = fixture
                    .fixture()
                    .borrow();
                let mux = server.mux();
                let key = fixture.pane();
                mux.screens()
                    .insert_flags(key, ScreenFlags::DROP);
                assert!(
                    mux.screens()
                        .drawing_suppressed(key)
                );
                assert!(
                    !mux.screens()
                        .pane_redraw_pending(key)
                );
                fixture.parse(b"A");
                for index in 0..2 {
                    assert!(
                        fixture
                            .tty_bytes(index)
                            .is_empty()
                    );
                }
                mux.screens()
                    .with_pane(key, |screens| {
                        assert_eq!(
                            screens
                                .base()
                                .grid()
                                .view_cell(0, 0)
                                .character
                                .as_bytes(),
                            b"A"
                        );
                    })
                    .unwrap();
                mux.screens()
                    .remove_flags(key, ScreenFlags::DROP);
                fixture.parse(b"B");
                for index in 0..2 {
                    assert!(
                        fixture
                            .tty_bytes(index)
                            .contains(&b'B')
                    );
                }
            }

            /// Given two attached clients, when a pane needs redraw, then neither receives incremental output.
            #[test]
            fn pane_redraw_stops_dispatch_at_first_client() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                {
                    // Given
                    let fixture = PaneFixture::new(2);
                    let server = fixture
                        .fixture()
                        .borrow();
                    server
                        .mux()
                        .screens()
                        .mark_redraw(fixture.pane());

                    // When
                    fixture.parse(b"A");

                    // Then
                    for index in 0..2 {
                        assert!(
                            fixture
                                .tty_bytes(index)
                                .is_empty(),
                            "client {index} received incremental output"
                        );
                    }
                    server
                        .mux()
                        .with_registry_and_screens(|_, screens| {
                            let cell = screens
                                .get(fixture.pane())
                                .unwrap()
                                .base()
                                .grid()
                                .view_cell(0, 0);
                            assert_eq!(
                                cell.character
                                    .as_bytes(),
                                b"A",
                                "redraw discarded the screen update"
                            );
                        });
                    assert!(
                        server
                            .mux()
                            .screens()
                            .flags(fixture.pane())
                            .contains(ScreenFlags::REDRAW),
                        "redraw flag was cleared"
                    );
                }
                {
                    // Given: a client awaiting full redraw is skipped before the pane callback runs.
                    let fixture = PaneFixture::new(2);
                    let server = fixture
                        .fixture()
                        .borrow();
                    let client_keys = server
                        .clients()
                        .with_clients(|clients| clients.client_keys());
                    server
                        .clients()
                        .with_clients_mut(|clients| {
                            clients
                                .client_mut(client_keys[0])
                                .unwrap()
                                .request_redraw_of(ClientFlags::REDRAW_WINDOW);
                        });

                    // When
                    fixture.parse(b"A");

                    // Then
                    assert!(
                        tty_bytes(server.clients(), client_keys[0]).is_empty(),
                        "redraw client was not skipped"
                    );
                    assert!(
                        tty_bytes(server.clients(), client_keys[1]).contains(&b'A'),
                        "other client did not receive A"
                    );
                }
            }

            /// Given a cursor-dependent style, when a run flushes, then expansion sees its start cursor.
            #[test]
            fn style_format_sees_cursor_at_flush_start() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let server = fixture
                    .fixture()
                    .borrow();
                let mux = server.mux();
                mux.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    pane.options_mut()
                        .set_string(b"window-style", b"fg=#{?#{==:#{cursor_x},1},colour2,colour1}", false);
                    mux.screens()
                        .mark_style_changed(pane.model_key(), false);
                });

                // When
                fixture.parse(b"A");

                // Then
                assert_eq!(
                    mux.screens()
                        .window_styles(fixture.pane())[0]
                        .0
                        .foreground,
                    Colour::Palette(1),
                    "style did not see the run's start"
                );
                mux.with_registry_and_screens(|_, screens| {
                    let pane = screens
                        .get(fixture.pane())
                        .unwrap();
                    assert_eq!(
                        pane.base()
                            .cursor_x(),
                        1,
                        "flush did not restore the final cursor"
                    );
                });
            }
        }
    }

    mod synchronized_output {
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::emulator::screen::ScreenMode;
        use crate::emulator::screen_write::screen_write_handle_synchronized_output_due;
        use std::time::Duration;
        use tokio::time::Instant;

        mod starting {
            use super::*;
            use crate::server::test_support::PaneFixture;

            /// Given an attached pane, when sync starts and ends, then output is held and its deadline disarmed.
            #[test]
            fn sync_holds_output_until_explicit_end() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let server = fixture
                    .fixture()
                    .borrow();
                let mux = server.mux();
                let owner = DeadlineOwner::Pane(fixture.pane());

                // When
                fixture.parse(b"\x1b[?2026hA\r\nB");

                // Then
                assert!(
                    mux.deadlines()
                        .is_armed(owner, DeadlineKind::PaneSynchronizedOutput)
                );
                assert!(
                    fixture
                        .tty_bytes(0)
                        .is_empty(),
                    "sync leaked incremental output"
                );
                mux.with_registry_and_screens(|_, screens| {
                    let screen = screens
                        .get(fixture.pane())
                        .unwrap()
                        .base();
                    assert!(
                        screen
                            .mode()
                            .contains(ScreenMode::SYNC)
                    );
                    assert_eq!(
                        screen
                            .grid()
                            .view_cell(0, 0)
                            .character
                            .as_bytes(),
                        b"A"
                    );
                    assert_eq!(
                        screen
                            .grid()
                            .view_cell(0, 1)
                            .character
                            .as_bytes(),
                        b"B"
                    );
                });
                fixture.parse(b"\x1b[?2026l");
                assert!(
                    !mux.deadlines()
                        .is_armed(owner, DeadlineKind::PaneSynchronizedOutput)
                );
                assert!(
                    !fixture
                        .tty_bytes(0)
                        .is_empty(),
                    "sync end did not redraw held output"
                );
            }

            #[test]
            fn synchronized_scroll_is_emitted_once_without_unchanged_rows() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let server = fixture
                    .fixture()
                    .borrow();
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        let key = clients.client_keys()[0];
                        let term = clients
                            .client_mut(key)
                            .unwrap()
                            .tty_mut()
                            .term_mut();
                        term.apply(b"csr=R%p1%d;%p2%d;", false);
                        term.apply(b"indn=I%p1%d;", false);
                    });
                fixture.parse(b"ONE\r\nTWO\r\nTHREE\r\nFOUR\r\nFIVE");
                let before = fixture
                    .tty_bytes(0)
                    .len();
                fixture.parse(b"\x1b[?2026h\x1b[5;1H\r\nSIX");
                fixture.parse(b"\r\nSEVEN");
                assert_eq!(
                    fixture
                        .tty_bytes(0)
                        .len(),
                    before
                );
                fixture.parse(b"\x1b[?2026l");
                let output = fixture.tty_bytes(0);
                let frame = &output[before..];
                assert_eq!(
                    frame
                        .windows(3)
                        .filter(|bytes| *bytes == b"I2;")
                        .count(),
                    1
                );
                assert!(
                    !frame
                        .windows(5)
                        .any(|bytes| bytes == b"THREE")
                );
                let ended = output.len();
                fixture.parse(b"\x1b[?2026l");
                assert_eq!(
                    fixture
                        .tty_bytes(0)
                        .len(),
                    ended
                );
            }
        }

        mod pane_sync {
            use super::*;
            use crate::server::option_changes::OptionChanges;
            use crate::server::test_support::PaneFixture;

            /// Observes the pane and deadline after any synchronized-output end path.
            fn assert_sync_ended(fixture: &PaneFixture) {
                let server = fixture
                    .fixture()
                    .borrow();
                server
                    .mux()
                    .with_registry_and_screens_mut(|_, screens| {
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
                            crate::emulator::test_support::pane_screens::sync_dirty_rows(pane).is_empty(),
                            "dirty rows retained"
                        );
                    });
                assert!(
                    !server
                        .mux()
                        .deadlines()
                        .is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneSynchronizedOutput),
                    "sync deadline retained"
                );
            }

            /// Given a syncing pane with scrollbars, when alternate-screen entry resizes it, then sync ends.
            #[test]
            fn alternate_resize_ends_sync() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                let server = fixture
                    .fixture()
                    .borrow();
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_window_options()
                    .borrow_mut()
                    .set_number(b"pane-scrollbars", 2);
                OptionChanges::new(server).push(b"pane-scrollbars");

                // When
                fixture.parse(b"\x1b[?2026;1049hX");

                // Then
                assert_sync_ended(&fixture);
                server
                    .mux()
                    .with_registry_and_screens(|_, screens| {
                        let pane = screens
                            .get(fixture.pane())
                            .unwrap();
                        assert!(
                            pane.base()
                                .saved_grid()
                                .is_some(),
                            "alternate screen not selected"
                        );
                    });
            }

            /// Given held rows, when their parser is released, then redraw matches an explicit sync end byte for byte.
            #[test]
            fn releasing_a_syncing_parser_redraws_held_rows() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let dropped_output = {
                    let fixture = PaneFixture::new(1);
                    fixture.parse(b"\x1b[?2026hA");
                    assert!(
                        fixture
                            .tty_bytes(0)
                            .is_empty(),
                        "sync did not hold output"
                    );

                    // When
                    let parser = fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry_and_screens_mut(|_, screens| {
                            screens
                                .get_mut(fixture.pane())
                                .unwrap()
                                .take_input_parser()
                        });
                    let server = fixture
                        .fixture()
                        .borrow();
                    server.with_input(Some(fixture.pane()), |input| {
                        parser
                            .unwrap()
                            .release(input)
                    });
                    assert_eq!(crate::server::test_support::registered_parser_count(server), 0);

                    // Then
                    assert_sync_ended(&fixture);
                    fixture.tty_bytes(0)
                };
                let explicit = PaneFixture::new(1);
                explicit.parse(b"\x1b[?2026hA");
                explicit.parse(b"\x1b[?2026l");
                assert_sync_ended(&explicit);
                assert_eq!(
                    dropped_output,
                    explicit.tty_bytes(0),
                    "parser drop redraw differs from explicit end"
                );
            }

            /// Given held rows, when the armed deadline expires, then redraw matches an explicit sync end.
            #[test]
            fn deadline_redraws_like_explicit_end() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let expired_output = {
                    let fixture = PaneFixture::new(1);
                    let server = fixture
                        .fixture()
                        .borrow();
                    fixture.parse(b"\x1b[?2026hA\r\nB");
                    assert!(
                        fixture
                            .tty_bytes(0)
                            .is_empty(),
                        "sync did not hold output"
                    );

                    // When
                    let now = Instant::now() + Duration::from_secs(2);
                    let deadlines = server
                        .mux()
                        .deadlines();
                    let due = loop {
                        let cutoff = deadlines
                            .records()
                            .borrow()
                            .revision_cutoff();
                        let due = deadlines
                            .records()
                            .borrow_mut()
                            .pop_due(now, cutoff)
                            .expect("synchronized-output deadline was not due");
                        if due.owner == DeadlineOwner::Pane(fixture.pane())
                            && due.kind == DeadlineKind::PaneSynchronizedOutput
                        {
                            break due;
                        }
                    };
                    server
                        .ui()
                        .with_pane_writer(fixture.pane(), |borrow| {
                            screen_write_handle_synchronized_output_due(borrow, fixture.pane(), due)
                        });

                    // Then
                    assert_sync_ended(&fixture);
                    fixture.tty_bytes(0)
                };
                let explicit = PaneFixture::new(1);
                explicit.parse(b"\x1b[?2026hA\r\nB");
                explicit.parse(b"\x1b[?2026l");
                assert_sync_ended(&explicit);
                assert_eq!(expired_output, explicit.tty_bytes(0), "deadline redraw differs from explicit end");
            }
        }
    }

    /// The CSI final byte is consumed once; an alias and SYNC remain pending even with no trailing bytes.
    #[test]
    fn alternate_suspension_resumes_modes_before_remaining_bytes() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        for tail in [b"".as_slice(), b"X"] {
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();
            let mux = server.mux();
            let facts = server
                .ui()
                .pane_facts(pane)
                .unwrap();
            let sequence = b"\x1b[?1049;47;2026h";
            let bytes = [sequence.as_slice(), tail].concat();
            let mut effects = InputEffects::new();

            let (consumed, suspend) = server.with_input(None, |input| {
                input_parse_buffer(input, pane, facts.id, &bytes, facts, &mut effects)
            });
            assert_eq!(consumed, sequence.len());
            assert_eq!(
                suspend,
                Some(Suspend::AlternateScreen {
                    on: true
                })
            );
            mux.screens()
                .with_pane(pane, |screens| {
                    assert!(
                        screens
                            .base()
                            .saved_grid()
                            .is_some()
                    );
                    assert!(
                        !screens
                            .base()
                            .mode()
                            .contains(ScreenMode::SYNC)
                    );
                })
                .unwrap();

            let facts = repair_alternate_screen(server, pane, true);
            let (resumed, suspend) = server.with_input(None, |input| {
                input_parse_buffer(input, pane, facts.id, &bytes[consumed..], facts, &mut effects)
            });
            assert_eq!(resumed, tail.len());
            assert_eq!(suspend, None, "already-enabled alternate alias suspended again");
            mux.screens()
                .with_pane(pane, |screens| {
                    assert!(
                        screens
                            .base()
                            .mode()
                            .contains(ScreenMode::SYNC)
                    );
                    assert_eq!(
                        screens
                            .base()
                            .cursor_x(),
                        tail.len() as u32
                    );
                })
                .unwrap();
            input_effects::flush(server, &mut effects);
        }
    }

    mod batch_effects {
        use crate::events::Events;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::WindowKey;
        use crate::kernel::target::ResolvedTarget;
        use crate::mux::SessionChoice;
        use crate::mux::window::WindowFlags;
        use crate::server::test_support::PaneFixture;
        use crate::server::test_support::probe;
        use crate::server::test_support::probe::EventContext;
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
                .fixture()
                .borrow()
                .mux()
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
                .fixture()
                .borrow()
                .clients()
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
            let server = fixture
                .fixture()
                .borrow();
            server
                .mux()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap();
                    crate::mux::test_support::window::set_active_key(
                        registry
                            .window_mut(window)
                            .unwrap(),
                        Some(fixture.pane()),
                    );
                });
            let expected = server
                .mux()
                .with_registry(|registry| {
                    registry
                        .targets()
                        .pane_target(fixture.pane(), SessionChoice::MostRecent)
                        .unwrap()
                });
            let observed = Rc::new(RefCell::new(Vec::new()));
            let received = Rc::clone(&observed);
            let events = Events::new(
                server
                    .events()
                    .dispatch(),
            );
            let sink = events.add_sink(
                b"pane-title-changed",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let mut target = ResolvedTarget::EMPTY;
                    assert!(crate::events::test_support::notification_data::get_target(
                        context.data(),
                        mux,
                        &mut target
                    ));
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
            let server = fixture
                .fixture()
                .borrow();
            let observed = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            let events = Events::new(
                server
                    .events()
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
                server.formats(),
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
            let server = fixture
                .fixture()
                .borrow();
            let window = window(&fixture);
            let observed = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            let events = Events::new(
                server
                    .events()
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
                                crate::mux::test_support::window::alerts_queued(window),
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
                let server = fixture
                    .fixture()
                    .borrow();
                let window = window(&fixture);
                let mux = server.mux();
                let options = mux
                    .globals()
                    .global_window_options();
                options
                    .borrow_mut()
                    .set_number(b"allow-rename", 1);
                options
                    .borrow_mut()
                    .set_number(b"automatic-rename", automatic);
                crate::server::test_support::refresh_settings(server);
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
                    server
                        .events()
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
        use crate::events::Events;
        use crate::mux::window::PaneFlags;
        use crate::server::test_support::PaneFixture;
        use crate::server::test_support::probe;

        /// Activity delivery sees generation, window activity and flags committed before parsing, without borrows.
        #[test]
        fn generation_commits_before_reentrant_activity_notification() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let key = fixture.pane();
            let before = server
                .mux()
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
                server
                    .events()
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
            assert!(crate::server::pane_mode::enter(
                server,
                key,
                None,
                &crate::ui::mode::copy::WINDOW_VIEW_MODE,
                crate::ui::mode::copy::mode::window_copy_view_init,
                crate::ui::mode::descriptor::ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None,
                },
                false
            ));
            server
                .mux()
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
                .fixture()
                .borrow()
                .mux()
                .screens();
            fixture
                .fixture()
                .borrow()
                .mux()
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
                .fixture()
                .borrow()
                .events()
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
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;
        use crate::server::terminal_viewport;
        use crate::server::test_support::PaneFixture;

        /// A single attached client on an 80x24 pane, warmed with the same workload once.
        fn parse_twice(bytes: &[u8], expected_allocations: u64) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let size = Size {
                width: 80,
                height: 24,
            };
            crate::server::layout_fix::resize_pane(server, fixture.pane(), size);
            let window = server
                .clients()
                .with_registry_and_clients_mut(|models, clients| {
                    let window = models
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap();
                    crate::mux::test_support::window::resize_geometry(
                        models
                            .window_mut(window)
                            .unwrap(),
                        80,
                        24,
                    );
                    let client_keys = clients.client_keys();
                    assert_eq!(client_keys.len(), 1, "hot path must have one client");
                    let client = clients
                        .client_mut(client_keys[0])
                        .unwrap();
                    let tty = client.tty_mut();
                    tty.set_size(size, tty.cell_pixels());
                    window
                });
            terminal_viewport::update_window(server, window);
            server
                .clients()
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
            let allocations_before = soma_test_harness::allocation_count();
            fixture.parse(bytes);
            let allocations = soma_test_harness::allocation_count() - allocations_before;

            // Then
            assert_eq!(allocations, expected_allocations, "warmed parse allocation count");
            server
                .mux()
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
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::emulator::input::{InputOwner, WriterTarget, input_parse_screen, input_reset_pane};
        use crate::emulator::pane_screens::ScreenFlags;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen::ScreenMode;
        use crate::emulator::test_support::input::parser_at_ground;
        use crate::emulator::test_support::pane_screens::{flags, sync_dirty_rows};
        use crate::kernel::colour::{Colour, ColourPalette};
        use crate::kernel::geometry::Point;
        use crate::mux::window::{PaneFlags, Panes};
        use crate::server::option_changes::OptionChanges;
        use crate::server::test_support::PaneFixture;
        use crate::tty::TtyFlags;
        use jiff::Timestamp;

        const GOLDEN_SYNC_HOLD: &[u8] = b"";
        const GOLDEN_SYNC_END: &[u8] = b"S1;ZC1;1;ABE";
        // Leaving the alternate screen only damages the window, so the dirty row is redrawn when the
        // update ends and the following text is written directly.
        const GOLDEN_SYNC_ALT: &[u8] = b"S1;ZC1;1;EY";

        /// A 20x5 pane whose always-visible scrollbar reserves columns through option changes.
        fn enable_scrollbars(fixture: &PaneFixture) -> u32 {
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let options = mux
                .globals()
                .global_window_options();
            options
                .borrow_mut()
                .set_number(b"pane-scrollbars", 2);
            OptionChanges::new(server).push(b"pane-scrollbars");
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
                .fixture()
                .borrow()
                .mux()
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
                .fixture()
                .borrow()
                .mux()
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
            let server = fixture
                .fixture()
                .borrow();
            server
                .mux()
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
            server
                .clients()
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
                    .fixture()
                    .borrow()
                    .mux()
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
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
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
                .fixture()
                .borrow()
                .clients()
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
            let server = fixture
                .fixture()
                .borrow();
            let screens = server
                .mux()
                .screens();
            assert!(
                screens
                    .flags(fixture.pane())
                    .contains(ScreenFlags::REDRAWSCROLLBAR)
            );
            server
                .clients()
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
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let options = mux
                .globals()
                .global_window_options();
            options
                .borrow_mut()
                .set_number(b"pane-scrollbars", 3);
            OptionChanges::new(server).push(b"pane-scrollbars");
            let mut fx = crate::mux::MuxEffects::new();
            Panes::new(mux).show_scrollbar(fixture.pane(), false, &mut fx);
            crate::server::mux_effects::flush(server, &mut fx);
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
                .fixture()
                .borrow()
                .mux()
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
                        flags(
                            screens
                                .get(fixture.pane())
                                .unwrap(),
                        ),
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
                .fixture()
                .borrow()
                .with_input(Some(fixture.pane()), |input| input_reset_pane(input, fixture.pane()));

            // Then
            let owner = fixture
                .fixture()
                .borrow()
                .mux()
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
                .fixture()
                .borrow()
                .ui()
                .emulator();
            emulator
                .with_input_parser(owner, |parser| {
                    assert!(parser_at_ground(parser), "parser did not return to ground");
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
                .fixture()
                .borrow()
                .mux()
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
            let server = fixture
                .fixture()
                .borrow();
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            let mut screen = Screen::default();
            screen.init(
                server
                    .ui()
                    .screen_resources(),
                20,
                5,
                0,
            );
            let parser = crate::server::test_support::reply_parser(
                server,
                InputOwner::Screen {
                    palette: Some(Rc::clone(&palette)),
                },
            );
            let emulator = server
                .ui()
                .emulator();
            emulator
                .with_input_parser(parser.owner(), |parser| {
                    server.with_input(None, |input| {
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
            server.with_input(None, |input| parser.release(input));
            assert_eq!(crate::server::test_support::registered_parser_count(server), 1);
        }

        /// Given a registered pane, when input initializes inside its borrow, then it never re-enters the registry.
        #[test]
        fn init_inside_registry_borrow() {
            // Given
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();
            let mux = server.mux();
            let ui = server.ui();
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
            assert_eq!(crate::server::test_support::registered_parser_count(server), 0);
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
            assert_eq!(crate::server::test_support::registered_parser_count(server), 0);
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
                .fixture()
                .borrow()
                .mux();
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
                assert!(sync_dirty_rows(pane)[0], "printed row was not held");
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
                assert!(sync_dirty_rows(pane).is_empty(), "dirty rows retained");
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
                .fixture()
                .borrow()
                .mux()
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
                .fixture()
                .borrow()
                .mux()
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
                    assert!(sync_dirty_rows(pane).is_empty(), "dirty rows retained");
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
            let server = fixture
                .fixture()
                .borrow();
            let clients = server.clients();
            let client_keys = clients.with_clients(|clients| clients.client_keys());
            clients.with_clients_mut(|clients| {
                for (index, &key) in client_keys
                    .iter()
                    .enumerate()
                {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    crate::client::test_support::client::touch_activity(
                        client,
                        Timestamp::from_second(index as i64 + 1).unwrap(),
                    );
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

    mod clipboard_requests {
        mod osc52 {
            use crate::emulator::screen::Screen;
            use crate::server::test_support::PaneFixture;
            use crate::tty::TtyFlags;

            /// A query in the same parse batch sees the buffer installed by the preceding OSC 52 set.
            #[test]
            fn same_batch_query_reads_the_new_clipboard() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                let server = fixture
                    .fixture()
                    .borrow();
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"set-clipboard", 2);
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"get-clipboard", 1);
                crate::server::test_support::refresh_settings(server);
                fixture.parse(b"\x1b]52;c;bmV3\x1b\\\x1b]52;c;?\x1b\\");
                assert_eq!(fixture.replies(), b"\x1b]52;c;bmV3\x1b\\");
                let buffers = server
                    .formats()
                    .buffers();
                assert_eq!(
                    buffers
                        .get_top()
                        .unwrap()
                        .data(),
                    b"new"
                );
            }

            /// Given binary clipboard data, when a later base64 payload is malformed, then the saved bytes stay.
            #[test]
            fn malformed_base64_preserves_the_previous_binary_clipboard() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                clipboard_terminal(&fixture);
                fixture.parse(b"\x1b]52;c;AP8=\x1b\\");
                let output = fixture.tty_bytes(0);
                // When
                fixture.parse(b"\x1b]52;c;!!!!\x1b\\");
                // Then
                let buffers = fixture
                    .fixture()
                    .borrow()
                    .formats()
                    .buffers();
                assert_eq!(
                    buffers
                        .get_top()
                        .unwrap()
                        .data(),
                    b"\0\xff"
                );
                assert_eq!(fixture.tty_bytes(0), output, "invalid base64 produced clipboard output");
            }

            const GOLDEN_OSC52: &[u8] = b"S1;Mc;eA==;";
            const GOLDEN_OSC52_MODE: &[u8] = b"S1;Mc;eA==;";

            /// An attached terminal accepting clipboard writes from its pane.
            fn clipboard_terminal(fixture: &PaneFixture) {
                let server = fixture
                    .fixture()
                    .borrow();
                let globals = server
                    .mux()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"set-clipboard", 2);
                crate::server::test_support::refresh_settings(server);
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        for key in clients.client_keys() {
                            let tty = clients
                                .client_mut(key)
                                .unwrap()
                                .tty_mut();
                            tty.term_mut()
                                .apply(b"Ms=M%p1%s;%p2%s;", false);
                            tty.insert_flags(TtyFlags::STARTED);
                        }
                    });
            }

            /// Given an attached client, when OSC 52 sets the clipboard, then its TTY and paste buffer receive it.
            #[test]
            fn reaches_attached_clients() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                clipboard_terminal(&fixture);

                // When
                fixture.parse(b"\x1b]52;c;eA==\x1b\\");

                // Then
                assert_eq!(fixture.tty_bytes(0), GOLDEN_OSC52, "OSC 52 TTY changed");
                let buffers = fixture
                    .fixture()
                    .borrow()
                    .formats()
                    .buffers();
                assert_eq!(
                    buffers
                        .get_top()
                        .unwrap()
                        .data(),
                    b"x"
                );
            }

            /// Given a visible mode, when OSC 52 sets the clipboard, then selection output uses that screen.
            #[test]
            fn mode_screen_takes_the_selection() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                clipboard_terminal(&fixture);
                let mut screen = Screen::default();
                screen.init(
                    fixture
                        .fixture()
                        .borrow()
                        .ui()
                        .screen_resources(),
                    20,
                    5,
                    0,
                );
                crate::ui::mode::test_support::install_mode_screen(
                    fixture
                        .fixture()
                        .borrow()
                        .ui(),
                    fixture.pane(),
                    screen,
                );

                // When
                fixture.parse(b"\x1b]52;c;eA==\x1b\\");

                // Then
                assert_eq!(fixture.tty_bytes(0), GOLDEN_OSC52_MODE, "mode OSC 52 TTY changed");
                let buffers = fixture
                    .fixture()
                    .borrow()
                    .formats()
                    .buffers();
                assert_eq!(
                    buffers
                        .get_top()
                        .unwrap()
                        .data(),
                    b"x"
                );
            }
        }
    }

    mod colour_requests {
        mod replies {
            use crate::server::test_support::PaneFixture;

            /// Given palette and default colours, when queried, then RGB components and the query terminator are retained.
            #[test]
            fn palette_and_cursor_queries_keep_their_index_and_terminator() {
                // Given
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(0);
                fixture.parse(b"\x1b]4;42;#123456\x07\x1b]12;#abcdef\x07");
                // When
                fixture.parse(b"\x1b]4;42;?\x07\x1b]4;42;?\x1b\\\x1b]12;?\x07");
                // Then
                assert_eq!(fixture.replies(), b"\x1b]4;42;rgb:1212/3434/5656\x07\x1b]4;42;rgb:1212/3434/5656\x1b\\\x1b]12;rgb:abab/cdcd/efef\x07");
                // When
                fixture.parse(b"\x1b]104;42\x07\x1b]4;42;?\x07\x1b]112\x07\x1b]12;?\x07");
                // Then
                assert!(
                    fixture
                        .replies()
                        .is_empty(),
                    "unset colours generated an RGB reply"
                );
            }
        }
    }

    mod input_state {
        mod osc_dispatch {
            mod shell_integration {
                use crate::server::test_support::PaneFixture;

                /// Given a finished command, when output starts again, then its end time and status are reset.
                #[test]
                fn starting_again_forgets_the_previous_result() {
                    // Given
                    let runtime = crate::runtime::build_current_thread().expect("test runtime");
                    let _entered = runtime.enter();
                    let fixture = PaneFixture::new(0);
                    fixture.parse(b"\x1b]133;C\x07\x1b]133;D;42\x07");
                    fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry_and_pane_process(|_, processes| {
                            let process = processes
                                .get(fixture.pane())
                                .unwrap()
                                .process();
                            assert_eq!(process.command_status(), Some(42), "finished status");
                            assert!(process.command_end_time() > 0, "finished timestamp");
                            assert!(!process.command_running(), "finished flag");
                        });

                    // When
                    fixture.parse(b"\x1b]133;C\x07");

                    // Then
                    fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry_and_pane_process(|_, processes| {
                            let process = processes
                                .get(fixture.pane())
                                .unwrap()
                                .process();
                            assert!(process.command_start_time() > 0, "started timestamp");
                            assert_eq!(process.command_end_time(), 0, "previous end time");
                            assert_eq!(process.command_status(), None, "previous status");
                            assert!(process.command_running(), "running flag");
                        });
                }

                /// Given a running command, when an invalid status arrives, then it finishes with status 255.
                #[test]
                fn malformed_exit_status_finishes_the_command() {
                    // Given
                    let runtime = crate::runtime::build_current_thread().expect("test runtime");
                    let _entered = runtime.enter();
                    let fixture = PaneFixture::new(0);
                    fixture.parse(b"\x1b]133;C\x07");

                    // When
                    fixture.parse(b"\x1b]133;D;256\x07");

                    // Then
                    fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry_and_pane_process(|_, processes| {
                            let process = processes
                                .get(fixture.pane())
                                .unwrap()
                                .process();
                            assert_eq!(process.command_status(), Some(255), "malformed status");
                            assert!(process.command_end_time() > 0, "finished timestamp");
                            assert!(!process.command_running(), "finished flag");
                        });
                }

                /// Given a new pane, when a prompt mark arrives, then only its prompt timestamp changes.
                #[test]
                fn prompt_mark_does_not_start_a_command() {
                    // Given
                    let runtime = crate::runtime::build_current_thread().expect("test runtime");
                    let _entered = runtime.enter();
                    let fixture = PaneFixture::new(0);

                    // When
                    fixture.parse(b"\x1b]133;A\x07");

                    // Then
                    fixture
                        .fixture()
                        .borrow()
                        .mux()
                        .with_registry_and_pane_process(|_, processes| {
                            let process = processes
                                .get(fixture.pane())
                                .unwrap()
                                .process();
                            assert!(process.last_prompt_time() > 0, "prompt timestamp");
                            assert_eq!(process.command_start_time(), 0, "command timestamp");
                            assert!(!process.command_running(), "command flag");
                        });
                }
            }
        }
    }
}
