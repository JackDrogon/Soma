use soma_client::client_flags::ClientFlags;
use soma_client::file::client_files::FileOutput;
use soma_error::error::bytes::build_bytes;
use soma_id::model_key::ClientKey;
use soma_log::log_bytes::LogBytes;
use soma_log::text_diagnostics::WidthTableExt;
use soma_text::c_string::c_string_bytes;
use soma_text::vis::VisFlags;
use soma_ui::mode::copy::mode::{WINDOW_VIEW_MODE, window_copy_add, window_copy_view_init};
use soma_ui::mode::descriptor::ModeInitArgs;

use super::server_borrow::ServerBorrow;
use crate::pane_mode;

/// Prepares and logs output even without a target, then selects the client's file, control or pane sink.
/// Port of `server_client_print()`; missing clients are ignored after byte preparation and logging.
/// Unattached clients receive stdout, control clients receive framed lines and attached clients use view mode.
/// Parsed output feeds raw lines to the pane parser; unparsed output uses visible byte escaping.
///
/// # Panics
/// Panics if an attached non-control client has no current window or active pane.
pub fn print_client(server: ServerBorrow<'_>, client: Option<ClientKey>, parse: bool, bytes: &[u8]) {
    let mux = server.mux();
    let clients = server.clients();
    // Step 1: prepare and log the message even when no client will receive it.
    let mut terminated = Vec::new();
    let escaped = if !parse {
        Some(
            mux.widths()
                .strvis(bytes, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::NOSLASH),
        )
    } else {
        // The parsed path also feeds the terminator to the pane's input buffer.
        terminated.reserve_exact(bytes.len() + 1);
        terminated.extend_from_slice(bytes);
        if terminated
            .last()
            .copied()
            != Some(0)
        {
            terminated.push(0);
        }
        None
    };
    let msg_bytes = match escaped.as_ref() {
        Some(escaped) => escaped.as_slice(),
        None => c_string_bytes(&terminated),
    };
    soma_log::log_debug!("server_client_print: {}", LogBytes::new(msg_bytes));
    // Step 2: resolve the sink only after preparation; control/stdout preserve their sanitization policy.
    let Some(client) = client else { return };
    let Some((flags, session)) = clients.with_clients(|clients| {
        let client = clients.client(client)?;
        Some((client.flags(), client.session_key()))
    }) else {
        return;
    };
    if session.is_none() || flags.contains(ClientFlags::CONTROL) {
        let sanitized = (!flags.contains(ClientFlags::UTF8)).then(|| {
            mux.widths()
                .sanitize(msg_bytes)
        });
        let message = sanitized
            .as_deref()
            .unwrap_or(msg_bytes);
        if flags.contains(ClientFlags::CONTROL) {
            soma_control::control_clients::ControlClients::new(server.control())
                .context(client)
                .write_fmt(|line| line.bytes(message));
        } else if !flags.intersects(ClientFlags::ATTACHED | ClientFlags::DEAD) {
            let line = build_bytes(|line| {
                line.bytes(message);
                line.bytes(b"\n");
            });
            soma_client::file::client_files::ClientFiles::new(clients).print_file_bytes(
                client,
                FileOutput::Stdout,
                c_string_bytes(&line),
            );
        }
        return;
    }
    // Step 3: keep source and prepared buffers alive while the attached client's view mode consumes them.
    print_to_view(server, client, parse, bytes, &terminated, msg_bytes);
}

/// Delivers `server_client_print()` output to an attached non-control client's view mode.
/// Prepared buffers remain owned by the caller through mode activation and every copy-mode callback.
///
/// # Panics
/// Panics if the registered attached client has no current window or active pane.
fn print_to_view(
    server: ServerBorrow<'_>,
    client: ClientKey,
    parse: bool,
    bytes: &[u8],
    terminated: &[u8],
    msg_bytes: &[u8],
) {
    let (pane, view_mode_active) = server
        .clients()
        .with_registry_and_clients(|models, clients| {
            let window = clients
                .client_current_window(models, client)
                .expect("output client has no current window");
            let pane_key = window
                .active_key()
                .expect("output window has no active pane");
            let pane = models
                .pane(pane_key)
                .expect("output pane disappeared");
            let view_mode_active =
                soma_ui::mode::modes::Modes::new(server.ui()).is_current(pane_key, &WINDOW_VIEW_MODE);
            (pane.model_key(), view_mode_active)
        });

    if !view_mode_active {
        pane_mode::enter(
            server,
            pane,
            None,
            &WINDOW_VIEW_MODE,
            window_copy_view_init,
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None,
            },
            false,
        );
    }

    if !parse {
        window_copy_add(server.ui(), pane, false, |added| added.bytes(msg_bytes));
        return;
    }

    let printable = if bytes.is_empty() { bytes } else { terminated };
    let lines = printable.split_inclusive(|byte| *byte == b'\n');

    for line in lines {
        let line = line
            .strip_suffix(b"\n")
            .unwrap_or(line);

        window_copy_add(server.ui(), pane, parse, |added| added.bytes(line));
    }
}

#[cfg(test)]
mod tests {
    use soma_format::format_borrow::FormatBorrow;
    use soma_id::model_key::PaneKey;

    fn line(formats: FormatBorrow<'_>, pane: PaneKey, row: u32) -> Vec<u8> {
        formats
            .presentation()
            .copy_line(pane, row)
            .unwrap_or_default()
            .to_vec()
    }

    #[test]
    fn parsed_output_preserves_lf_lines_and_nonempty_tail() {
        use soma_runtime::runtime_startup;

        use crate::client_print;
        use crate::test_fixtures::PaneFixture;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();

        // Like C, preparation appends a NUL to nonempty parsed output; after a final LF it is an empty view line.
        let cases: &[(&[u8], &[&[u8]])] =
            &[(b"a\nb", &[b"a", b"b"]), (b"a\n", &[b"a", b""]), (b"a\n\nb", &[b"a", b"", b"b"]), (b"", &[])];

        for &(bytes, expected) in cases {
            let fixture = PaneFixture::new(1);
            let server = fixture
                .fixture()
                .borrow();
            let pane = fixture.pane();

            server
                .mux()
                .with_registry_mut(|models| {
                    let window = models
                        .pane(pane)
                        .unwrap()
                        .window_key();
                    let window = window.unwrap();

                    models
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                });
            let client = server
                .clients()
                .with_clients(|clients| clients.client_keys()[0]);

            let is_parsed = true;
            client_print::print_client(server, Some(client), is_parsed, bytes);
            client_print::print_client(server, Some(client), is_parsed, b"after");

            for (row, expected) in expected
                .iter()
                .enumerate()
            {
                assert_eq!(line(server.formats(), pane, row as u32), *expected, "input {bytes:?}, row {row}");
            }

            assert_eq!(line(server.formats(), pane, expected.len() as u32), b"after", "input {bytes:?}");
        }
    }

    #[test]
    fn first_output_settles_the_previous_nonstack_mode_before_view_notifications_and_append() {
        use soma_cell::geometry::Size;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::copy::mode::WINDOW_VIEW_MODE;
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::mode_ctx::ModeCtx;
        use soma_ui::mode::modes::Modes;
        use soma_ui::mode::panes::display_panes_mode_state::{DisplayPanesModeState, WINDOW_PANES_MODE};

        use crate::client_print::print_client;
        use crate::event_dispatch::{self, SinkExecutor};
        use crate::pane_mode::{self, reset_pane};
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::{self as S, PaneFixture};

        fn init(context: &mut ModeCtx<'_>, _: ModeInitArgs<'_>) -> bool {
            let window = context
                .ui()
                .mux()
                .with_registry(|models| {
                    models
                        .pane(context.pane_key())
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            let (pane, width, height, _) = DisplayPanesModeState::initial_geometry(context, window);
            let state = DisplayPanesModeState::with_screen(
                context.ui(),
                pane,
                None,
                Size {
                    width,
                    height,
                },
            );
            context.install_state(state, false);
            true
        }
        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let pane = notification
                .data()
                .pane_key(b"pane")
                .unwrap();
            let modes = Modes::new(server.ui());
            assert!(!modes.is_current(pane, &WINDOW_PANES_MODE));
            let view = modes.is_current(pane, &WINDOW_VIEW_MODE);
            if view {
                assert_eq!(line(server.formats(), pane, 0), b"", "append must follow entered and changed");
            }
            S::record_tag(server, notification.name());
            S::record_tag(server, if view { b"view" } else { b"base" });
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::with_sinks(1, &SINKS);
        let server = fixture
            .fixture()
            .borrow();
        let pane = fixture.pane();
        server
            .mux()
            .with_registry_mut(|models| {
                let window = models
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        assert!(pane_mode::enter(
            server,
            pane,
            None,
            &WINDOW_PANES_MODE,
            init,
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None
            },
            false,
        ));
        let old_state = Modes::new(server.ui())
            .with_current(pane, |mode| mode.state::<DisplayPanesModeState>())
            .unwrap();
        let mut sinks = Vec::new();
        for name in ["pane-mode-exited", "pane-mode-entered", "pane-mode-changed"] {
            sinks.push(
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(name.as_bytes(), SinkKind::HookEvent),
            );
        }
        print_client(server, Some(client), false, b"first");
        assert_eq!(
            S::tags(server),
            [
                b"pane-mode-exited".to_vec(),
                b"base".to_vec(),
                b"pane-mode-changed".to_vec(),
                b"base".to_vec(),
                b"pane-mode-entered".to_vec(),
                b"view".to_vec(),
                b"pane-mode-changed".to_vec(),
                b"view".to_vec(),
            ]
        );
        assert!(
            old_state
                .borrow()
                .freed()
        );
        assert_eq!(line(server.formats(), pane, 0), b"first");
        for sink in sinks {
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
        reset_pane(server, pane);
    }

    #[test]
    fn current_and_deeper_views_keep_identity_content_parser_and_deadlines_until_one_release() {
        use std::rc::Rc;
        use std::time as std_time;

        use soma_emulator::screen::screen::Screen;
        use soma_runtime::runtime_startup;
        use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
        use soma_ui::mode::copy::copy_mode_state::CopyModeState;
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::modes::Modes;
        use soma_ui::ui_timer::UiTimer;

        use crate::client_print::print_client;
        use crate::pane_mode::{self, reset_pane};
        use crate::test_fixtures::PaneFixture;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let pane = fixture.pane();
        server
            .mux()
            .with_registry_mut(|models| {
                let window = models
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        print_client(server, Some(client), false, b"first");
        let ui = server.ui();
        let (id, state) = Modes::new(ui)
            .with_current(pane, |mode| (mode.id(), mode.state::<CopyModeState>()))
            .unwrap();
        let weak = Rc::downgrade(&state);
        let orders = [
            state
                .borrow()
                .drag_deadline_order(),
            state
                .borrow()
                .refresh_deadline_order(),
        ];
        for (kind, order) in [UiTimer::CopyDrag, UiTimer::CopyRefresh]
            .into_iter()
            .zip(orders)
        {
            let timers = server
                .ui()
                .timers();
            timers.arm(
                id.deadline_owner(),
                kind,
                order.unwrap(),
                timers.now() + std_time::Duration::from_secs(60),
            );
        }
        print_client(server, Some(client), false, b"second");
        assert!(pane_mode::enter(
            server,
            pane,
            None,
            &WINDOW_CLOCK_MODE,
            |context, _| {
                let order = server
                    .mux()
                    .ranks()
                    .next();
                let size = server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .pane(pane)
                            .unwrap()
                            .size()
                    });
                let mut screen = Screen::default();
                screen.init(
                    context
                        .ui()
                        .screen_resources(),
                    size.width,
                    size.height,
                    0,
                );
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
        let covering = Modes::new(ui)
            .with_current(pane, |mode| mode.id())
            .unwrap();
        print_client(server, Some(client), false, b"third");
        Modes::new(ui)
            .with_current(pane, |mode| {
                assert_eq!(mode.id(), id);
                assert!(Rc::ptr_eq(&state, &mode.state::<CopyModeState>()));
            })
            .unwrap();
        assert_eq!(line(server.formats(), pane, 0), b"first");
        assert_eq!(line(server.formats(), pane, 1), b"second");
        assert_eq!(line(server.formats(), pane, 2), b"third");
        assert_eq!(
            [
                state
                    .borrow()
                    .drag_deadline_order(),
                state
                    .borrow()
                    .refresh_deadline_order()
            ],
            orders
        );
        drop(state);
        reset_pane(server, pane);
        assert!(
            weak.upgrade()
                .is_none()
        );
        for kind in [UiTimer::CopyDrag, UiTimer::CopyRefresh] {
            assert!(
                !server
                    .ui()
                    .timers()
                    .is_armed(id.deadline_owner(), kind)
            );
        }
        assert_eq!(ui.with_pane_ui(pane, |ui| ui.current_mode_id()), Some(Some(covering)));
        reset_pane(server, pane);
        reset_pane(server, pane);
        assert!(
            weak.upgrade()
                .is_none(),
            "later resets cannot restore the released view"
        );
    }

    #[test]
    fn rejected_and_reentrantly_removed_entries_do_not_replace_or_reinitialize_the_view() {
        use soma_runtime::runtime_startup;
        use soma_ui::mode::clock::clock_mode::{ClockMode, WINDOW_CLOCK_MODE};
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::mode_ctx::ModeCtx;

        use crate::client_print::print_client;
        use crate::pane_mode::{self, reset_pane};
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::PaneFixture;

        fn reject(_: ServerBorrow<'_>, _: &mut ModeCtx<'_>, _: ModeInitArgs<'_>) -> bool {
            false
        }
        fn remove(server: ServerBorrow<'_>, context: &mut ModeCtx<'_>, _: ModeInitArgs<'_>) -> bool {
            let order = server
                .mux()
                .ranks()
                .next();
            context.install_state(
                ClockMode::new(
                    Some(Box::default()),
                    0,
                    order,
                    context
                        .id()
                        .deadline_owner(),
                ),
                false,
            );
            reset_pane(server, context.pane_key());
            true
        }
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let pane = fixture.pane();
        server
            .mux()
            .with_registry_mut(|models| {
                let window = models
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap();
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
        let client = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        print_client(server, Some(client), false, b"retained");
        let ui = server.ui();
        let id = ui
            .with_pane_ui(pane, |ui| ui.current_mode_id())
            .unwrap()
            .unwrap();
        for initialize in [reject as fn(ServerBorrow<'_>, &mut ModeCtx<'_>, ModeInitArgs<'_>) -> bool, remove] {
            assert!(!pane_mode::enter(
                server,
                pane,
                None,
                &WINDOW_CLOCK_MODE,
                |context, args| initialize(server, context, args),
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false,
            ));
            assert_eq!(
                ui.with_pane_ui(pane, |ui| ui
                    .mode_ids()
                    .to_vec()),
                Some(vec![id])
            );
            assert_eq!(line(server.formats(), pane, 0), b"retained");
        }
        print_client(server, Some(client), false, b"after");
        assert_eq!(line(server.formats(), pane, 1), b"after");
        reset_pane(server, pane);
    }
}
