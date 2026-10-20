use super::ServerBorrow;
use crate::client::file::FileOutput;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::bytes::build_bytes;
use crate::kernel::model_key::ClientKey;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::WidthTableExt;
use crate::runtime::buffer::Buffer;
use crate::server::pane_mode;
use crate::text::vis::VisFlags;
use crate::ui::mode::copy::WINDOW_VIEW_MODE;
use crate::ui::mode::copy::mode::{window_copy_add, window_copy_view_init};
use crate::ui::mode::descriptor::ModeInitArgs;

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
    crate::log_debug!("server_client_print: {}", LogBytes::new(msg_bytes));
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
            crate::control::ControlClients::new(server.control())
                .context(client)
                .write_fmt(|line| line.bytes(message));
        } else if !flags.intersects(ClientFlags::ATTACHED | ClientFlags::DEAD) {
            let line = build_bytes(|line| {
                line.bytes(message);
                line.bytes(b"\n");
            });
            crate::client::file::ClientFiles::new(clients).print_file_bytes(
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
                crate::ui::mode::Modes::new(server.ui()).is_current(pane_key, &WINDOW_VIEW_MODE);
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
    let mut buffer = Buffer::new();
    let printable = if bytes.is_empty() { bytes } else { terminated };
    buffer.append(printable);
    while let Some(line) = buffer.take_line_bytes(crate::runtime::BufferLineEnding::EVBUFFER_EOL_LF) {
        window_copy_add(server.ui(), pane, true, |added| added.bytes(&line));
    }
    let remaining = buffer.as_bytes();
    if !remaining.is_empty() {
        window_copy_add(server.ui(), pane, true, |added| added.bytes(remaining));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::command::interaction::mode::dispatch::ModeInitCallback;
    use crate::emulator::screen::Screen;
    use crate::emulator::test_support::input::{PaneFixture, registered_parser_count};
    use crate::events::{Events, probe};
    use crate::mux::window::test_support::{TestMode, install_mode_screen};
    use crate::runtime::DeadlineKind;
    use crate::server::pane_mode::reset_pane;
    use crate::ui::mode::copy::copy_mode_state::CopyModeState;
    use crate::ui::mode::descriptor::probe::ModeFixture;
    use crate::ui::mode::panes::WindowPanesFlags;
    use crate::ui::mode::{ModeCtx, Modes};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A row not written yet reads as empty, as C `window_copy_get_line` returns no text for it.
    fn line(
        formats: crate::format::FormatBorrow<'_>,
        pane: crate::kernel::model_key::PaneKey,
        row: u32,
    ) -> Vec<u8> {
        let line = formats
            .presentation()
            .copy_line(pane, row);
        match line {
            Some(line) => line
                .to_bytes()
                .to_vec(),
            None => Vec::new(),
        }
    }

    fn init(context: &mut ModeCtx<'_>, _: ModeInitArgs<'_>) -> bool {
        context.install_state(TestMode::new(Some(Box::new(Screen::default()))), false);
        true
    }

    fn free(context: &mut ModeCtx<'_>, (): ()) {
        let state = context.state::<TestMode>();
        assert!(
            state
                .borrow_mut()
                .take_screen()
                .is_some(),
            "free ran twice"
        );
    }

    static NONSTACK: ModeFixture = ModeFixture::new(&NONSTACK, c"nonstack", WindowPanesFlags::NO_STACK, free);
    static REJECTED: ModeFixture = ModeFixture::new(&REJECTED, c"rejected", WindowPanesFlags::empty(), free);

    fn attached_client(core: &CoreState, pane: crate::kernel::model_key::PaneKey) -> ClientKey {
        core.mux_borrow()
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
        core.client_borrow()
            .with_clients(|clients| clients.client_keys()[0])
    }

    #[test]
    fn first_output_settles_the_previous_nonstack_mode_before_view_notifications_and_append() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let pane = fixture.pane();
        let client = attached_client(core, pane);
        let server = core.server_borrow();
        assert!(pane_mode::enter(
            server,
            pane,
            None,
            NONSTACK.descriptor(),
            init,
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None
            },
            false,
        ));
        let old_state = Modes::new(core.ui_borrow())
            .with_current(pane, |mode| mode.state::<TestMode>())
            .unwrap();
        let parsers = registered_parser_count(core);
        let trace = Rc::new(RefCell::new(Vec::new()));
        let mut sinks = Vec::new();
        for name in ["pane-mode-exited", "pane-mode-entered", "pane-mode-changed"] {
            let trace = Rc::clone(&trace);
            let old_state = Rc::clone(&old_state);
            sinks.push(
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    name.as_bytes(),
                    probe::sink(move |event| {
                        let server = event.server();
                        assert!(
                            old_state
                                .borrow()
                                .screen()
                                .is_none(),
                            "old free must finish before its exit notification"
                        );
                        let view = crate::ui::mode::Modes::new(server.ui()).is_current(pane, &WINDOW_VIEW_MODE);
                        assert_eq!(
                            crate::emulator::test_support::input::parser_count(
                                server
                                    .ui()
                                    .emulator()
                            ),
                            parsers + usize::from(view)
                        );
                        if view {
                            assert_eq!(
                                line(server.formats(), pane, 0),
                                b"",
                                "append must follow entered and changed"
                            );
                        }
                        trace
                            .borrow_mut()
                            .push((name, view));
                    }),
                ),
            );
        }
        print_client(server, Some(client), false, b"first");
        assert_eq!(
            *trace.borrow(),
            [
                ("pane-mode-exited", false),
                ("pane-mode-changed", false),
                ("pane-mode-entered", true),
                ("pane-mode-changed", true)
            ]
        );
        assert_eq!(line(core.format_borrow(), pane, 0), b"first");
        for sink in sinks {
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }
        reset_pane(server, pane);
    }

    #[test]
    fn current_and_deeper_views_keep_identity_content_parser_and_deadlines_until_one_release() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let pane = fixture.pane();
        let client = attached_client(core, pane);
        let parsers = registered_parser_count(core);
        let server = core.server_borrow();
        print_client(server, Some(client), false, b"first");
        let ui = core.ui_borrow();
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
        for (kind, order) in [DeadlineKind::CopyDrag, DeadlineKind::CopyRefresh]
            .into_iter()
            .zip(orders)
        {
            core.mux_borrow()
                .deadlines()
                .arm(
                    id.deadline_owner(),
                    kind,
                    order.unwrap(),
                    tokio::time::Instant::now() + std::time::Duration::from_secs(60),
                );
        }
        print_client(server, Some(client), false, b"second");
        let covering = install_mode_screen(core, pane, Screen::default());
        print_client(server, Some(client), false, b"third");
        Modes::new(ui)
            .with_current(pane, |mode| {
                assert_eq!(mode.id(), id);
                assert!(Rc::ptr_eq(&state, &mode.state::<CopyModeState>()));
            })
            .unwrap();
        assert_eq!(registered_parser_count(core), parsers + 1);
        assert_eq!(line(core.format_borrow(), pane, 0), b"first");
        assert_eq!(line(core.format_borrow(), pane, 1), b"second");
        assert_eq!(line(core.format_borrow(), pane, 2), b"third");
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
        assert_eq!(registered_parser_count(core), parsers);
        for kind in [DeadlineKind::CopyDrag, DeadlineKind::CopyRefresh] {
            assert!(
                !core
                    .mux_borrow()
                    .deadlines()
                    .is_armed(id.deadline_owner(), kind)
            );
        }
        assert_eq!(ui.with_pane_ui(pane, |ui| ui.current_mode_id()), Some(Some(covering)));
        reset_pane(server, pane);
        reset_pane(server, pane);
        assert_eq!(registered_parser_count(core), parsers, "later resets cannot release the view parser again");
    }

    #[test]
    fn rejected_and_reentrantly_removed_entries_do_not_replace_or_reinitialize_the_view() {
        fn reject(_: crate::command::CommandBorrow<'_>, _: &mut ModeCtx<'_>, _: ModeInitArgs<'_>) -> bool {
            false
        }
        fn remove(
            command: crate::command::CommandBorrow<'_>,
            context: &mut ModeCtx<'_>,
            args: ModeInitArgs<'_>,
        ) -> bool {
            init(context, args);
            let state = context.state::<TestMode>();
            reset_pane(command.server(), context.pane_key());
            assert!(
                state
                    .borrow()
                    .screen()
                    .is_none()
            );
            true
        }
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let core = fixture.core();
        let pane = fixture.pane();
        let client = attached_client(core, pane);
        let server = core.server_borrow();
        print_client(server, Some(client), false, b"retained");
        let ui = core.ui_borrow();
        let id = ui
            .with_pane_ui(pane, |ui| ui.current_mode_id())
            .unwrap()
            .unwrap();
        let parsers = registered_parser_count(core);
        for initialize in [reject as ModeInitCallback, remove] {
            assert!(!pane_mode::enter(
                server,
                pane,
                None,
                REJECTED.descriptor(),
                |context, args| initialize(core.command_borrow(), context, args),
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
            assert_eq!(registered_parser_count(core), parsers);
            assert_eq!(line(core.format_borrow(), pane, 0), b"retained");
        }
        print_client(server, Some(client), false, b"after");
        assert_eq!(line(core.format_borrow(), pane, 1), b"after");
        reset_pane(server, pane);
    }
}
