use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_emulator::input::parser::input_parser::Suspend;
use soma_emulator::input::parser::pane::input_parse_buffer;
use soma_emulator::input_effects::{InputEffect, InputEffects};
use soma_emulator::input_notifications::InputNotice;
use soma_emulator::pane_facts::PaneFacts;
use soma_kernel::model_key::PaneKey;
use soma_mux::window::panes::Panes;

use super::server_borrow::ServerBorrow;
use crate::input_effects;
use crate::layout_fix::fix_panes;
use crate::server_actions::ServerActions;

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
    use soma_emulator::screen::screen::ScreenMode;

    use super::*;
    use crate::test_fixtures::PaneFixture;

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
            });
        assert!(
            !server
                .mux()
                .deadlines()
                .is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneSynchronizedOutput),
            "sync deadline retained"
        );
    }

    mod command_result {
        use crate::test_fixtures::PaneFixture;

        /// Given OSC command events, when formatted, then an absent result is empty and byte statuses are decimal.
        #[test]
        fn shell_results_keep_absent_and_completed_output() {
            use soma_runtime::runtime_startup;

            use crate::test_fixtures;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                let mut tree = test_fixtures::format_tree(server);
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
        use soma_runtime::runtime_startup;

        use crate::test_fixtures;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(0);
        let server = fixture
            .fixture()
            .borrow();
        let key = fixture.pane();
        let mut tree = test_fixtures::format_tree(server);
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
        use soma_emulator::pane_screens::ScreenFlags;
        use soma_format::pane_styles::PaneStyles;
        use soma_kernel::cell::Cell;
        use soma_kernel::colour::colour::Colour;
        use soma_kernel::model_key::PaneKey;

        use crate::server_borrow::ServerBorrow;

        /// Adapts the current default-colour entry point to an owned result for assertions.
        fn colours(server: ServerBorrow<'_>, key: PaneKey) -> (Cell, u32) {
            PaneStyles::new(server.formats(), key).colours()
        }

        /// C tty.c:2986–3023, screen-redraw.c:1244,1461: OSC 10/11 defaults reach later queries and writing in one block.
        #[test]
        fn osc_defaults_are_visible_to_queries_and_the_following_screen_write() {
            use soma_runtime::runtime_startup;

            use crate::test_fixtures::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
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
        use crate::test_fixtures::PaneFixture;

        /// Given a saved main-screen cursor, when the alternate screen is entered, then saved and live positions differ.
        #[test]
        fn alternate_callbacks_keep_the_saved_main_cursor() {
            use tokio::runtime;

            use crate::test_fixtures;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"\x1b[3;5H\x1b[?1049h\x1b[2;3H");
            let server = fixture
                .fixture()
                .borrow();
            let mut tree = test_fixtures::format_tree(server);
            server
                .mux()
                .with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));

            // When / Then
            assert_eq!(tree.expand(b"#{alternate_on}"), b"1");
            assert_eq!(tree.expand(b"#{alternate_saved_x}"), b"4");
            assert_eq!(tree.expand(b"#{alternate_saved_y}"), b"2");
            assert_eq!(tree.expand(b"#{cursor_x}"), b"2");
            assert_eq!(tree.expand(b"#{cursor_y}"), b"1");
            fixture.parse(b"\x1b[?1049l");
            assert_eq!(tree.expand(b"#{alternate_on}"), b"0");
            assert_eq!(tree.expand(b"#{cursor_x}"), b"4");
            assert_eq!(tree.expand(b"#{cursor_y}"), b"2");
        }
    }

    mod theme {
        /// Given a cursor-dependent background, when theme updates are enabled, then the saved theme is live.
        #[test]
        fn theme_updates_follow_live_style() {
            use soma_kernel::theme::ClientTheme;
            use soma_runtime::runtime_startup;

            use crate::test_fixtures::PaneFixture;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                        .with_pane_ui_mut(fixture.pane(), |ui| ui.replace_last_theme(expected)),
                    Some(false),
                    "the expected theme must already be recorded"
                );
            }
        }

        /// Theme queries commit presentation before clearing the pending flag and emitting the exact reply.
        #[test]
        fn theme_query_records_state_clears_pending_and_preserves_reply_bytes() {
            use soma_emulator::pane_screens::ScreenFlags;
            use soma_kernel::theme::ClientTheme;
            use soma_runtime::runtime_startup;

            use crate::test_fixtures::PaneFixture;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                        .with_pane_ui_mut(fixture.pane(), |ui| ui.replace_last_theme(theme)),
                    Some(false),
                    "the reply must record its theme before returning"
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
            use soma_kernel::geometry::Point;
            use soma_runtime::runtime_startup;

            use crate::test_fixtures::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_kernel::geometry::{Point, Size};
            use soma_mux::layout::layout_tree;
            use soma_mux::spawn::flags::SpawnFlags;
            use soma_mux::window::layout_types::LayoutGeometry;
            use soma_runtime::runtime_startup;

            use crate::layout_fix::resize_pane;
            use crate::pane_create;
            use crate::test_fixtures::{self, PaneFixture};

            let runtime = runtime_startup::build_current_thread().unwrap();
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
                    let mut term = test_fixtures::empty_term(
                        server
                            .clients()
                            .tty(),
                        b"test",
                    );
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
            let floating = pane_create::add_pane(server, window, None, 0, SpawnFlags::FLOATING);
            mux.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .unwrap();
                let cell = layout_tree::layout_floating_pane(
                    window,
                    None,
                    LayoutGeometry {
                        sx: 8,
                        sy: 2,
                        xoff: 6,
                        yoff: 0,
                    },
                );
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
            use rustix::termios::{Winsize, tcgetwinsize};
            use soma_deadline::deadline_kind::DeadlineKind;
            use soma_deadline::deadline_owner::DeadlineOwner;
            use soma_platform::pty;
            use soma_process::pane::pane_resizes::PaneResize;
            use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
            use soma_runtime::runtime_startup;

            use crate::test_fixtures::PaneFixture;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let pty = pty::open_pty(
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
            fixture.replace_reply_peer(
                slave
                    .try_clone()
                    .unwrap(),
            );
            mux.with_pane_process_mut(fixture.pane(), |record| {
                let io = record.io_mut();
                io.install_endpoint(NativeEndpoint::create(master, true, true));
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
                    .is_armed(DeadlineOwner::Pane(fixture.pane()), DeadlineKind::PaneResize)
            );
        }

        mod flush_state {
            mod collected_columns {
                use soma_kernel::geometry::Point;

                use crate::test_fixtures::PaneFixture;

                /// Given a collected run, when flushed at a pane offset, then clipping preserves its visible bytes.
                #[test]
                fn pane_offsets_clip_runs_without_a_missing_cursor_column() {
                    use soma_runtime::runtime_startup;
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
                        let runtime = runtime_startup::build_current_thread().unwrap();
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
                    use soma_runtime::runtime_startup;
                    // Given
                    let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_emulator::pane_screens::ScreenFlags;
            use soma_kernel::client_flags::ClientFlags;
            use soma_kernel::colour::colour::Colour;

            use crate::test_fixtures::PaneFixture;
            use crate::test_fixtures::client_tty::tty_bytes;

            /// DROP suppresses emission, not screen mutation, and clearing it admits subsequent output.
            #[test]
            fn dropped_output_updates_the_grid_without_requesting_redraw() {
                use soma_runtime::runtime_startup;
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                use soma_runtime::runtime_startup;
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_emulator::screen::screen::ScreenMode;

        mod starting {
            use super::*;
            use crate::test_fixtures::PaneFixture;

            /// Given an attached pane, when sync starts and ends, then output is held and its deadline disarmed.
            #[test]
            fn sync_holds_output_until_explicit_end() {
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                use soma_runtime::runtime_startup;
                let runtime = runtime_startup::build_current_thread().unwrap();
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
            /// Given a syncing pane with scrollbars, when alternate-screen entry resizes it, then sync ends.
            #[test]
            fn alternate_resize_ends_sync() {
                use soma_runtime::runtime_startup;

                use crate::option_changes::OptionChanges;
                use crate::pane_input::tests::assert_sync_ended;
                use crate::test_fixtures::PaneFixture;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                use soma_runtime::runtime_startup;

                use crate::pane_input::tests::assert_sync_ended;
                use crate::test_fixtures::PaneFixture;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                    let parser = parser.unwrap();
                    let owner = parser.owner();
                    server.with_input(Some(fixture.pane()), |input| parser.release(input));
                    assert_eq!(
                        server
                            .ui()
                            .emulator()
                            .with_input_parser(owner, |_| ()),
                        None
                    );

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
                use std::time::Duration;

                use soma_deadline::deadline_kind::DeadlineKind;
                use soma_deadline::deadline_owner::DeadlineOwner;
                use soma_emulator::screen_write::synchronized_output::screen_write_handle_synchronized_output_due;
                use soma_runtime::runtime_startup;
                use tokio::time::Instant;

                use crate::pane_input::tests::assert_sync_ended;
                use crate::test_fixtures::PaneFixture;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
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
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key::WindowKey;
        use soma_mux::window::flags::WindowFlags;

        use crate::event_dispatch;
        use crate::event_dispatch::SinkExecutor;
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::{self as S, PaneFixture};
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
            use soma_config::options::option_def::OptionDef;
            use soma_events::hooks::hooks;
            use soma_mux::target_navigator::SessionChoice;
            use soma_runtime::runtime_startup;

            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                |server, notification| {
                    let pane = notification
                        .data()
                        .pane_key(b"pane")
                        .unwrap();
                    let expected = server
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .targets()
                                .pane_target(pane, SessionChoice::MostRecent)
                                .unwrap()
                        });
                    let invocation = hooks::hooks_event(server.events(), notification).unwrap();
                    assert_eq!(
                        invocation
                            .state
                            .current_target(),
                        expected
                    );
                    S::record_notification(server, notification);
                },
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::with_sinks(0, &SINKS);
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
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(fixture.pane()));
                });
            // A hook invocation exists only when the hook option is present in the target's scope.
            server
                .mux()
                .globals()
                .global_window_options()
                .borrow_mut()
                .set_default(OptionDef::find(b"pane-title-changed").unwrap(), None);
            let events = Events::new(
                server
                    .events()
                    .dispatch(),
            );
            let sink = events.add_sink(b"pane-title-changed", SinkKind::HookEvent);
            fixture.parse(b"\x1b]2;one\x07\x1b]2;two\x07");
            let observed = S::observations(server);
            let titles: Vec<_> = observed
                .iter()
                .map(|payload| payload[b"new_title".as_slice()].clone())
                .collect();
            assert_eq!(titles, [b"one".to_vec(), b"two".to_vec()]);
            events.remove_sink(sink);
        }

        /// Start and finish in one read preserve their own timing/status facts, not the final command state.
        #[test]
        fn commands_keep_batch_order_and_sampled_facts() {
            use soma_format::format_tree;
            use soma_format::jobs::cache_identity::FormatTag;
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                S::record_notification,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let fixture = PaneFixture::with_sinks(0, &SINKS);
            let server = fixture
                .fixture()
                .borrow();
            let mut sinks = Vec::new();
            let events = Events::new(
                server
                    .events()
                    .dispatch(),
            );
            for name in [b"pane-command-started".as_slice(), b"pane-command-finished"] {
                sinks.push(events.add_sink(name, SinkKind::HookEvent));
            }
            fixture.parse(b"\x1b]133;C\x07\x1b]133;D;3\x07");
            let values = S::observations(server);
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
            let mut tree = format_tree::FormatTree::new(
                server.formats(),
                None,
                None,
                FormatTag::None,
                format_tree::FormatFlags::empty(),
            );
            tree.defaults(None, None, None, Some(fixture.pane()));
            assert_eq!(tree.expand(b"#{pane_command_running}:#{pane_command_status}"), b"0:3");
            assert_eq!(tree.expand(b"#{pane_command_duration}"), finished[b"command_duration".as_slice()]);
            for sink in sinks {
                events.remove_sink(sink);
            }
        }

        /// Bell delivery precedes queueing, which precedes the next title notice in the same read.
        #[test]
        fn bell_queue_precedes_following_title() {
            use soma_runtime::runtime_startup;
            fn observe_bell(server: ServerBorrow<'_>, notification: &Notification) {
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                let window = server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .pane(pane)
                            .unwrap()
                            .window_key()
                            .unwrap()
                    });
                let bell = server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .flags()
                            .contains(WindowFlags::BELL)
                    });
                let queued = server
                    .mux()
                    .mux()
                    .alerts()
                    .queued_window(0)
                    == Some(window);
                S::record_tag(
                    server,
                    format!("{}:{bell}:{queued}", String::from_utf8_lossy(notification.name())).as_bytes(),
                );
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe_bell,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::with_sinks(0, &SINKS);
            let server = fixture
                .fixture()
                .borrow();
            let mut sinks = Vec::new();
            let events = Events::new(
                server
                    .events()
                    .dispatch(),
            );
            for name in [b"pane-bell".as_slice(), b"pane-title-changed"] {
                sinks.push(events.add_sink(name, SinkKind::HookEvent));
            }
            fixture.parse(b"\x07\x1b]2;title\x07");
            assert_eq!(
                S::tags(server),
                [b"pane-bell:false:false".to_vec(), b"pane-title-changed:true:true".to_vec()]
            );
            for sink in sinks {
                events.remove_sink(sink);
            }
        }

        /// Legacy names and the empty reset preserve rename payload order and final redraw flags.
        #[test]
        fn rename_and_empty_reset_follow_automatic_rename() {
            use soma_runtime::runtime_startup;

            use crate::test_fixtures;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                S::record_notification,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            for automatic in [0, 1] {
                let fixture = PaneFixture::with_sinks(1, &SINKS);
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
                test_fixtures::refresh_settings(server);
                let initial = mux.with_registry(|registry| {
                    registry
                        .window(window)
                        .unwrap()
                        .name()
                        .to_vec()
                });
                let events = Events::new(
                    server
                        .events()
                        .dispatch(),
                );
                let sink = events.add_sink(b"window-renamed", SinkKind::HookEvent);
                fixture.parse(b"\x1bkfirst\x1b\\\x1bksecond\x1b\\\x1bk\x1b\\");
                let mut expected = vec![(initial, b"first".to_vec()), (b"first".to_vec(), b"second".to_vec())];
                let final_name = if automatic == 0 {
                    expected.push((b"second".to_vec(), Vec::new()));
                    b"".as_slice()
                } else {
                    b"second".as_slice()
                };
                let observed: Vec<_> = S::observations(server)
                    .into_iter()
                    .map(|mut values| {
                        (
                            values
                                .remove(b"old_name".as_slice())
                                .unwrap(),
                            values
                                .remove(b"new_name".as_slice())
                                .unwrap(),
                        )
                    })
                    .collect();
                assert_eq!(observed, expected);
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
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for bytes in [b"\x1b]7;file://host/path\x07".as_slice(), b"\x1b[22;2t\x1b[23;2t"] {
                let fixture = PaneFixture::new(1);
                fixture.parse(bytes);
                assert_redraw(&fixture);
            }
        }
    }

    mod live_screen {
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_mux::window::flags::PaneFlags;

        use crate::event_dispatch;
        use crate::event_dispatch::SinkExecutor;
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::{self as S, PaneFixture};

        /// Activity delivery sees generation, window activity and flags committed before parsing, without borrows.
        #[test]
        fn generation_commits_before_reentrant_activity_notification() {
            use jiff::Timestamp;
            use soma_runtime::runtime_startup;
            use soma_ui::mode::copy::mode;
            use soma_ui::mode::descriptor::ModeInitArgs;

            use crate::pane_mode;
            fn observe_activity(server: ServerBorrow<'_>, notification: &Notification) {
                let key = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                let mux = server.mux();
                let generation = mux
                    .with_pane_process(key, |record| {
                        record
                            .io()
                            .output_generation()
                    })
                    .unwrap();
                let before: Timestamp = String::from_utf8(S::observer_value(server, b"@activity-before"))
                    .unwrap()
                    .parse()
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
                    (
                        screens
                            .get(key)
                            .unwrap()
                            .base()
                            .cursor(),
                        pane.flags(),
                    )
                });
                S::record_tag(
                    server,
                    format!("{generation}:{}:{}", cursor.x, (flags & activity_flags()).bits()).as_bytes(),
                );
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe_activity,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::with_sinks(0, &SINKS);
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
            S::set_observer_value(
                server,
                b"@activity-before",
                before
                    .to_string()
                    .as_bytes(),
            );
            let events = Events::new(
                server
                    .events()
                    .dispatch(),
            );
            let sink = events.add_sink(b"pane-activity", SinkKind::HookEvent);
            fixture.parse(b"");
            fixture.parse(b"A");
            assert!(pane_mode::enter(
                server,
                key,
                None,
                &mode::WINDOW_VIEW_MODE,
                mode::window_copy_view_init,
                ModeInitArgs {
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
                S::tags(server),
                [
                    format!("1:0:{}", (PaneFlags::ACTIVITY | PaneFlags::CHANGED).bits()).into_bytes(),
                    format!("2:1:{}", activity_flags().bits()).into_bytes()
                ]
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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_runtime::runtime_startup;

            fn observe_title(server: ServerBorrow<'_>, notification: &Notification) {
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                let title = server
                    .visible_screens()
                    .read(pane, |screen| {
                        screen
                            .title()
                            .to_vec()
                    })
                    .unwrap();
                S::record_tag(server, &title);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe_title,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::with_sinks(0, &SINKS);
            let dispatch = fixture
                .fixture()
                .borrow()
                .events()
                .dispatch();
            let events = Events::new(dispatch);
            let sink = events.add_sink(b"pane-title-changed", SinkKind::HookEvent);

            // When
            fixture.parse(b"\x1b]2;t\x1b\\");

            // Then
            assert_eq!(
                S::tags(
                    fixture
                        .fixture()
                        .borrow()
                ),
                [b"t".to_vec()],
                "subscriber read a stale title"
            );
            events.remove_sink(sink);
        }
    }

    mod hot_path {
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::geometry::Size;
        use soma_mux::window::windows::Windows;
        use soma_runtime::runtime_startup;
        use soma_test_harness::allocator;

        use crate::test_fixtures::PaneFixture;
        use crate::{layout_fix, terminal_viewport};

        /// A single attached client on an 80x24 pane, warmed with the same workload once.
        fn parse_twice(bytes: &[u8], expected_allocations: u64) {
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let size = Size {
                width: 80,
                height: 24,
            };
            layout_fix::resize_pane(server, fixture.pane(), size);
            let window = server
                .clients()
                .with_registry_and_clients_mut(|models, clients| {
                    let window = models
                        .pane(fixture.pane())
                        .unwrap()
                        .window_key()
                        .unwrap();
                    let client_keys = clients.client_keys();
                    assert_eq!(client_keys.len(), 1, "hot path must have one client");
                    let client = clients
                        .client_mut(client_keys[0])
                        .unwrap();
                    let tty = client.tty_mut();
                    tty.set_size(size, tty.cell_pixels());
                    window
                });
            Windows::new(server.mux()).commit_size(window, size, None, None);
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
            let allocations_before = allocator::allocation_count();
            fixture.parse(bytes);
            let allocations = allocator::allocation_count() - allocations_before;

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
        use jiff::Timestamp;
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_emulator::pane_screens::ScreenFlags;
        use soma_emulator::screen::screen::ScreenMode;
        use soma_mux::window::flags::PaneFlags;
        use soma_mux::window::panes::Panes;
        use soma_tty::client_tty::tty::TtyFlags;

        use crate::option_changes::OptionChanges;
        use crate::test_fixtures::PaneFixture;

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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_kernel::client_flags;
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                                    client_flags::ClientFlags::REDRAW_BORDERS
                                        | client_flags::ClientFlags::REDRAW_WINDOW
                                )
                        );
                    }
                });
        }

        /// Parameters after alternate entry must observe layout's sync-end before enabling sync again.
        #[test]
        fn alternate_repair_precedes_later_modes_in_the_same_sequence() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            use std::time as std_time;

            use rustix::termios::{Winsize, tcgetwinsize, tcsetwinsize};
            use soma_platform::pty;
            use soma_process::pane::pane_resizes::PaneResize;
            use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
            use soma_runtime::runtime_startup;
            use tokio::time;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let server = fixture
                .fixture()
                .borrow();
            let mux = server.mux();
            let pty = pty::open_pty(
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
                    .install_endpoint(NativeEndpoint::create(master, true, true));
                record
                    .io_mut()
                    .queue_resize(PaneResize::new(20, 5, 80, 24));
            });
            fixture.replace_reply_peer(
                slave
                    .try_clone()
                    .unwrap(),
            );
            mux.deadlines()
                .arm(
                    DeadlineOwner::Pane(fixture.pane()),
                    DeadlineKind::PaneResize,
                    mux.deadlines()
                        .new_deadline_order(),
                    time::Instant::now() + std_time::Duration::from_secs(60),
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
            use soma_kernel::client_flags;
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                                client_flags::ClientFlags::empty(),
                                client_flags::ClientFlags::ALL_REDRAW,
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
                        use soma_kernel::client_flags::ClientFlags;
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
            use soma_mux::mux_effects as soma_mux_mux_effects;
            use soma_runtime::runtime_startup;

            use crate::mux_effects;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            let mut fx = soma_mux_mux_effects::MuxEffects::new();
            Panes::new(mux).show_scrollbar(fixture.pane(), false, &mut fx);
            mux_effects::flush(server, &mut fx);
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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            enable_scrollbars(&fixture);

            // When
            fixture.parse(b"l1\r\nl2\r\nl3\r\nl4\r\nl5\r\nl6\r\n");

            // Then
            let screen_flags = fixture
                .fixture()
                .borrow()
                .mux()
                .screens()
                .flags(fixture.pane());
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
                    assert_eq!(screen_flags, ScreenFlags::REDRAWSCROLLBAR, "scrollbar screen flags changed");
                });
        }

        /// Given synchronized output, when queried, then replies continue while rows stay held.
        #[test]
        fn sync_holds_rows_and_answers_queries() {
            use soma_runtime::runtime_startup;
            const GOLDEN_SYNC_HOLD: &[u8] = b"";
            const GOLDEN_SYNC_END: &[u8] = b"S1;ZC1;1;ABE";
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                assert_eq!(
                    pane.base()
                        .grid()
                        .view_string_cells(0, 0, 2),
                    b"AB"
                );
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
            use soma_runtime::runtime_startup;
            // Alternate exit damages the window; sync end redraws the row before the following text.
            const GOLDEN_SYNC_ALT: &[u8] = b"S1;ZC1;1;EY";
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                });
            assert_eq!(fixture.tty_bytes(0), GOLDEN_SYNC_ALT, "alternate sync TTY changed");
        }

        /// Given two clients showing a pane, when it queries a colour, then only the most recent client is asked.
        #[test]
        fn palette_query_goes_to_most_recent_client() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                    client.record_key_activity(Timestamp::from_second(index as i64 + 1).unwrap());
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
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::test_fixtures;
            use crate::test_fixtures::PaneFixture;

            /// A query in the same parse batch sees the buffer installed by the preceding OSC 52 set.
            #[test]
            fn same_batch_query_reads_the_new_clipboard() {
                use soma_runtime::runtime_startup;

                use crate::test_fixtures;
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                test_fixtures::refresh_settings(server);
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
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                test_fixtures::refresh_settings(server);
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
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                use soma_emulator::pane_screens::ScreenFlags;
                use soma_emulator::screen::screen::Screen;
                use soma_kernel::client_flags::ClientFlags;
                use soma_runtime::runtime_startup;
                use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
                use soma_ui::mode::descriptor::ModeInitArgs;

                use crate::pane_mode;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = PaneFixture::new(1);
                clipboard_terminal(&fixture);
                let server = fixture
                    .fixture()
                    .borrow();
                assert!(pane_mode::enter(
                    server,
                    fixture.pane(),
                    None,
                    &WINDOW_CLOCK_MODE,
                    |context, _| {
                        let mut screen = Screen::default();
                        screen.init(
                            server
                                .ui()
                                .screen_resources(),
                            20,
                            5,
                            0,
                        );
                        let order = server
                            .mux()
                            .deadlines()
                            .new_deadline_order();
                        context.install_state(
                            ClockMode::new(
                                Some(Box::new(screen)),
                                0,
                                order,
                                context
                                    .id()
                                    .deadline_owner(),
                            ),
                            false,
                        );
                        true
                    },
                    ModeInitArgs {
                        item: None,
                        target: None,
                        arguments: None
                    },
                    false
                ));
                // Entering requested a window and pane redraw; until it runs, C `screen_write_set_client_cb`
                // defers pane writes. Complete the redraw turn the server would run before the next input.
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        for key in clients.client_keys() {
                            clients
                                .client_mut(key)
                                .unwrap()
                                .apply_flags(ClientFlags::empty(), ClientFlags::REDRAW_WINDOW);
                        }
                    });
                server
                    .mux()
                    .screens()
                    .remove_flags(fixture.pane(), ScreenFlags::REDRAW | ScreenFlags::REDRAWSCROLLBAR);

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
                pane_mode::reset_pane(server, fixture.pane());
            }
        }
    }

    mod colour_requests {
        mod replies {
            use crate::test_fixtures::PaneFixture;

            /// Given palette and default colours, when queried, then RGB components and the query terminator are retained.
            #[test]
            fn palette_and_cursor_queries_keep_their_index_and_terminator() {
                use soma_runtime::runtime_startup;
                // Given
                let runtime = runtime_startup::build_current_thread().unwrap();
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
                use crate::test_fixtures::PaneFixture;

                /// Given a finished command, when output starts again, then its end time and status are reset.
                #[test]
                fn starting_again_forgets_the_previous_result() {
                    use soma_runtime::runtime_startup;
                    // Given
                    let runtime = runtime_startup::build_current_thread().expect("test runtime");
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
                    use soma_runtime::runtime_startup;
                    // Given
                    let runtime = runtime_startup::build_current_thread().expect("test runtime");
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
                    use soma_runtime::runtime_startup;
                    // Given
                    let runtime = runtime_startup::build_current_thread().expect("test runtime");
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
