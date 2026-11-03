use std::{ptr, str};

use soma_client::client_flags::ClientFlags;
use soma_client::client_view::ClientView;
use soma_command::args::args::number_and_expand;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::FindState;
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::input::parser::pane::input_reset_pane;
use soma_error::error::{ClientError, CommandError, Error, NumberArgument, Result, UiError};
use soma_id::model_key::PaneKey;
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_interaction::key_dispatch::{key_bindings_dispatch, server_client_handle_key};
use soma_interaction::mode::dispatch;
use soma_interaction::pane_input::{PaneKeyInput, send_key};
use soma_key::key::{Key, KeyModifiers};
use soma_key::key_event::KeyEvent;
use soma_language::args::Args;
use soma_language::catalogue::pane::CMD_SEND_PREFIX_ENTRY;
use soma_language::command::Command;
use soma_log::text_diagnostics::WidthTableExt;
use soma_text::c_string::c_string_bytes;
use soma_text::utf8::utf8_char::Utf8DecodeStatus;
use soma_ui::mode::descriptor::ModeCommandArgs;
use soma_ui::mode::id::ModeId;
use soma_ui::mode::modes::Modes;

pub(crate) const CMD_SEND_KEYS_EXEC: CmdExec = cmd_send_keys_exec;
/// Ports `cmd_send_keys_inject_key()` from `cmd-send-keys.c`.
/// Routes a key through `-K` client processing, a mode binding, or pane input, preserving queue insertion
/// order via `after`. Returns the resulting insertion anchor, or `None` for failed/unbound pane-mode paths.
fn cmd_send_keys_inject_key(
    ctx: &CmdCtx<'_, '_>,
    mut after: Option<QueueItemId>,
    arguments: &Args,
    key: Key,
) -> Option<QueueItemId> {
    let item = ctx.item_id();
    let target = ctx.target();
    let client = ctx.target_client_key();
    if arguments.flag_count(b'K') != 0 {
        let Some(client) = client else {
            return Some(item);
        };
        let event = KeyEvent {
            key: key | KeyModifiers::SENT,
            ..KeyEvent::default()
        };
        if after.is_none() {
            if server_client_handle_key(ctx.command_borrow(), client, event, None).is_some() {
                return Some(item);
            }
        } else if let Some(new_after) = server_client_handle_key(ctx.command_borrow(), client, event, after) {
            return Some(new_after);
        }
        return Some(item);
    }
    let pane = target
        .pane_key()
        .expect("key target pane is registered");
    let command = ctx.command_borrow();
    let mode_table = Modes::new(command.ui())
        .with_current(pane, |mode| mode.key_table())
        .flatten();
    let Some(mode_table) = mode_table else {
        if send_key(command, pane, PaneKeyInput::new(ctx.target_client_key(), key, None)).is_err() {
            return None;
        }
        return Some(item);
    };
    let table = KeyTableRef::lookup(
        command
            .clients()
            .bindings(),
        mode_table.as_bytes(),
        true,
    )
    .expect("created mode key table should exist");
    let binding = table
        .table()
        .binding_cloned(key.without_flags());
    if let Some(binding) = binding {
        let dispatched = key_bindings_dispatch(command, &binding, after, client, None, Some(&target.snapshot()));
        after = Some(dispatched);
    }
    table.release();
    after
}
/// Ports `cmd_send_keys_inject_string()` from `cmd-send-keys.c`.
/// Injects an existing argument as `-H` hex, a named key, or literal decoded characters (`-l` forces
/// literal). Invalid hex/characters are skipped; the returned anchor orders any generated commands.
fn cmd_send_keys_inject_string(
    ctx: &CmdCtx<'_, '_>,
    mut after: Option<QueueItemId>,
    arguments: &Args,
    index: usize,
) -> Option<QueueItemId> {
    let string = arguments
        .string(index)
        .expect("the argument index was checked");
    if arguments.flag_count(b'H') != 0 {
        let Some(value) = parse_hex_key(string) else {
            return Some(ctx.item_id());
        };
        return cmd_send_keys_inject_key(
            ctx,
            after,
            arguments,
            Key::from(u64::from(value)) | KeyModifiers::LITERAL,
        );
    }
    let command = ctx.command_borrow();
    let formats = command.formats();
    if arguments.flag_count(b'l') == 0 {
        let key = Key::from_name(formats.widths(), formats.characters(), string).unwrap_or(Key::UNKNOWN);
        if key != Key::NONE && key != Key::UNKNOWN {
            after = cmd_send_keys_inject_key(ctx, after, arguments, key);
            if after.is_some() {
                return after;
            }
        }
    }
    let widths = formats.widths();
    let characters = formats.characters();
    for character in widths.characters(string) {
        let key = if character.len() == 1 && character.first_byte() <= 0x7f {
            Key::from(u64::from(character.first_byte()))
        } else if let (Utf8DecodeStatus::UTF8_DONE, packed) = characters.pack_or_blank(&character) {
            Key::from(u64::from(packed))
        } else {
            continue;
        };
        after = cmd_send_keys_inject_key(ctx, after, arguments, key);
    }
    after
}
/// Parses C-compatible hexadecimal byte syntax for `-H`, including whitespace, sign, and `0x` prefix.
/// Returns `None` for invalid/out-of-byte-range text or negative nonzero values; leading NUL yields zero.
fn parse_hex_key(string: &[u8]) -> Option<u8> {
    // strtol's end pointer is already at NUL for a nonempty argument beginning with NUL.
    if string.first() == Some(&0) {
        return Some(0);
    }
    let string = c_string_bytes(string);
    let start = string
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'..=b'\r'))?;
    let mut digits = &string[start..];
    let negative = digits.first() == Some(&b'-');
    if matches!(digits.first(), Some(b'+' | b'-')) {
        digits = &digits[1..];
    }
    if digits.starts_with(b"0x") || digits.starts_with(b"0X") {
        digits = &digits[2..];
    }
    if !digits
        .iter()
        .all(u8::is_ascii_hexdigit)
    {
        return None;
    }
    let value = u8::from_str_radix(str::from_utf8(digits).ok()?, 16).ok()?;
    if negative && value != 0 { None } else { Some(value) }
}
/// Executes `send-keys` and `send-prefix`, port of `cmd_send_keys_exec()` in `cmd-send-keys.c`.
/// Routes `-t`/`-c` input with `-N` repeats, `-X` mode commands, `-M` mouse events, `-K` client keys,
/// `-H` hex/`-l` literal strings, or `-2` secondary prefix; `-R` resets pane input/palette first.
/// Reports read-only clients, invalid repeats, unsupported modes, and missing mouse targets.
fn cmd_send_keys_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: snapshot targets and the event before expansion or dispatch can re-enter storage.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let target = ctx.target();
    let pane = target
        .pane_key()
        .expect("send-keys target pane");
    // Expansion and mode dispatch can re-enter the registry, so keep only values from the target.
    let (mode_id, session_owner) = send_keys_target_snapshot(command_pack, target);
    let event = ctx.key_event();
    let item = ctx.item_id();
    // Step 2: validate client access and repeat policy before dispatching any input.
    let repeats = send_keys_repeats(ctx, arguments, mode_id)?;
    // Step 3: mode, mouse and prefix requests bypass reset and ordinary string injection.
    if arguments.flag_count(b'X') != 0 {
        return send_keys_mode_command(ctx, arguments, mode_id, event);
    }
    if arguments.flag_count(b'M') != 0 {
        return send_keys_mouse(ctx, event);
    }
    if ptr::eq(command.entry(), &CMD_SEND_PREFIX_ENTRY) {
        let prefix: &[u8] = if arguments.flag_count(b'2') != 0 {
            b"prefix2"
        } else {
            b"prefix"
        };
        let options = clients
            .options()
            .at(session_owner.expect("send-prefix target session"));
        let key = Key::from(options.number(prefix) as u64);
        let _ = cmd_send_keys_inject_key(ctx, Some(item), arguments, key);
        return Ok(QueueFlow::Normal);
    }
    // Step 4: reset before injecting queued keys/strings, retaining the command insertion anchor.
    if arguments.flag_count(b'R') != 0 {
        reset_pane_input(ctx, pane);
    }
    inject_send_keys(ctx, arguments, repeats, event.key);
    Ok(QueueFlow::Normal)
}

/// Rejects read-only input before expanding repeats and setting a command-capable mode's prefix.
fn send_keys_repeats(ctx: &CmdCtx<'_, '_>, arguments: &Args, mode_id: Option<ModeId>) -> Result<u32> {
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let client = ctx.target_client_key();
    let item = ctx.item_id();
    let mut repeats = 1;
    let count = arguments.count();
    let read_only = client.is_some_and(|key| {
        ClientView::new(clients, key).read(|client| {
            client
                .flags()
                .contains(ClientFlags::READ_ONLY)
        })
    });
    if read_only && arguments.flag_count(b'X') == 0 {
        let error = Error::from(ClientError::ConnectionReadOnly);
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'N') != 0 {
        repeats = match number_and_expand(arguments, command_pack, item, b'N', 1, i64::from(u32::MAX)) {
            Ok(count) => count as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::RepeatCount,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        };
        if let Some(mode_id) = mode_id
            && (arguments.flag_count(b'X') != 0 || count == 0)
        {
            let supports_command = Modes::new(command_pack.ui())
                .with_mode(mode_id, |mode| {
                    let supports_command = mode.supports_command();
                    if supports_command {
                        mode.set_prefix(repeats);
                    }
                    supports_command
                })
                .expect("active mode disappeared while setting its prefix");
            if !supports_command {
                let error = Error::from(UiError::ModeInactive);
                ctx.report(&error);
                return Err(error);
            }
        }
    }
    Ok(repeats)
}

/// Dispatches a mode command with a valid mouse borrow and commits the report only on success.
fn send_keys_mode_command(
    ctx: &CmdCtx<'_, '_>,
    arguments: &Args,
    mode_id: Option<ModeId>,
    mut event: KeyEvent,
) -> CmdResult {
    let target = ctx.target();
    let mouse = if event
        .m
        .valid
    {
        Some(&mut event.m)
    } else {
        None
    };
    if let Err(error) = dispatch_mode_command(
        ctx,
        mode_id,
        ModeCommandArgs {
            client: ctx.target_client_key(),
            session: target.session_key(),
            winlink: target.winlink_key(),
            arguments,
            mouse,
        },
    ) {
        ctx.report(&error);
        return Err(error);
    }
    ctx.set_mouse_event(event.m);
    Ok(QueueFlow::Normal)
}

/// Resolves the mouse report's pane, routes the key, and writes back callback changes even on encoding failure.
fn send_keys_mouse(ctx: &CmdCtx<'_, '_>, mut event: KeyEvent) -> CmdResult {
    let command_pack = ctx.command_borrow();
    let target = command_pack
        .mux()
        .with_registry(|registry| {
            registry
                .targets()
                .mouse_pane_target(&event.m)
        });
    let Some((pane, _, _)) = target else {
        let error = Error::from(CommandError::TargetMouseMissing);
        ctx.report(&error);
        return Err(error);
    };
    let input = PaneKeyInput::new(
        ctx.target_client_key(),
        event
            .m
            .key,
        Some(&mut event.m),
    );
    let _ = send_key(command_pack, pane, input);
    ctx.set_mouse_event(event.m);
    Ok(QueueFlow::Normal)
}

/// Injects repeated arguments or the implicit event key, preserving the queue insertion anchor between keys.
fn inject_send_keys(ctx: &CmdCtx<'_, '_>, arguments: &Args, repeats: u32, event_key: Key) {
    let count = arguments.count();
    let item = ctx.item_id();
    let mut after = Some(item);
    if count == 0 {
        if arguments.flag_count(b'N') != 0 || arguments.flag_count(b'R') != 0 {
            return;
        }
        after = if arguments.flag_count(b'K') != 0 {
            Some(item)
        } else {
            None
        };
        for _ in 0..repeats {
            after = cmd_send_keys_inject_key(ctx, after, arguments, event_key);
        }
        return;
    }
    for _ in 0..repeats {
        for index in 0..count {
            after = cmd_send_keys_inject_string(ctx, after, arguments, index);
        }
    }
}

/// Snapshots mode identity and session option scope before input work can re-enter model storage.
/// # Panics
/// The resolved target pane must remain registered.
fn send_keys_target_snapshot(
    command: CommandBorrow<'_>,
    target: &FindState,
) -> (Option<ModeId>, Option<OptionOwner>) {
    command
        .mux()
        .with_registry(|registry| {
            let pane = target
                .pane_in(registry)
                .expect("send-keys target pane is live");
            let session_owner = target
                .session_in(registry)
                .map(|session| session.option_owner());
            (
                command
                    .ui()
                    .with_pane_ui(pane.model_key(), |ui| ui.current_mode_id())
                    .flatten(),
                session_owner,
            )
        })
}

/// Admits `send-keys -X` only for command-capable modes, releasing entry borrows before dispatch.
fn dispatch_mode_command(
    ctx: &CmdCtx<'_, '_>,
    mode_id: Option<ModeId>,
    arguments: ModeCommandArgs<'_>,
) -> Result<()> {
    let command = ctx.command_borrow();
    let modes = Modes::new(command.ui());
    let supports_command = mode_id.is_some_and(|mode_id| {
        modes
            .with_mode(mode_id, |mode| mode.supports_command())
            .expect("active mode disappeared before command dispatch")
    });
    if !supports_command {
        return Err(Error::from(UiError::ModeInactive));
    }
    modes.with_mode(mode_id.expect("command mode was checked"), |mode| {
        dispatch::command(command, mode, arguments)
    });
    Ok(())
}

/// Applies `cmd_send_keys_exec()`'s reset in palette → parser → redraw order.
/// The parser reset runs without a model borrow and can perform its normal screen effects.
/// # Panics
/// The resolved pane must remain registered for both model updates.
fn reset_pane_input(ctx: &CmdCtx<'_, '_>, pane: PaneKey) {
    let command = ctx.command_borrow();
    let screens = command
        .mux()
        .screens();
    screens
        .with_pane_mut(pane, |pane| {
            pane.colour_palette_mut()
                .reset();
        })
        .expect("reset pane screens are live");
    command
        .server()
        .with_input(Some(pane), |input| input_reset_pane(input, pane));
    screens.mark_style_changed(pane, true);
    screens.mark_redraw(pane);
}

#[cfg(test)]
mod tests {
    use soma_mux::window::flags::PaneFlags;

    use super::*;

    mod pane_input {
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_cell::geometry::Size;
        use soma_colour::colour::Colour;
        use soma_command::{parser, queue};
        use soma_emulator::input;
        use soma_emulator::input::parser::input_parser::InputOwner;
        use soma_emulator::keys::{UnencodableKey, input_key_build};
        use soma_emulator::screen::screen::ScreenMode;
        use soma_id::model_key;
        use soma_id::model_key::ClientKey;
        use soma_key::mouse::MouseEvent;
        use soma_queue::{queue_item_batch, queue_state};
        use soma_server::{pane_create, session_links};
        use soma_test_harness::local_runtime;

        use super::*;
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::{CommandFixture, IoFixture, root};

        /// Builds a linked command target and role without starting a server or child process.
        fn input_command_fixture() -> (Rc<CommandFixture>, IoFixture, model_key::SessionKey, PaneKey) {
            let owner = test_fixtures::production_core();
            test_fixtures::initialize_options(owner.mux_borrow());
            let (window, pane, _) = root::split_window(&owner, 80, 24);
            owner
                .mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane));
                });
            let session = clients::session(&owner, b"keys");
            let link = session_links::attach(owner.server_borrow(), session, window, 0).unwrap();
            session_links::set_current(owner.server_borrow(), session, Some(link));
            let parser = owner
                .server_borrow()
                .with_input(None, |input| {
                    input::parser::input_parser_handle::InputParserHandle::new(input, InputOwner::Pane(pane))
                });
            owner
                .mux_borrow()
                .screens()
                .with_pane_mut(pane, |screens| {
                    assert!(
                        screens
                            .install_input_parser(parser)
                            .is_none()
                    );
                });
            let core = owner.shared_state();
            let mut driver = IoFixture::start(owner).unwrap();
            test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
            (core, driver, session, pane)
        }

        /// Registers an attached destination with the presentation deadlines used by command reporting.
        fn input_command_client(
            core: &CommandFixture,
            name: &[u8],
            flags: ClientFlags,
            session: model_key::SessionKey,
        ) -> ClientKey {
            let client = clients::register_test_client_with_flags_and_session(core, name, flags, Some(session));
            let [status, message] = [(); 2].map(|()| {
                core.mux_borrow()
                    .ranks()
                    .next()
            });
            core.ui_borrow()
                .with_client_view_mut(client, |view| {
                    view.set_status_deadline_order(status);
                    view.set_message_deadline_order(message);
                });
            client
        }

        /// Runs a real command group and retains its input state for mouse writeback assertions.
        fn run_input_command(
            core: &CommandFixture,
            driver: &mut IoFixture,
            line: &[u8],
            event: KeyEvent,
        ) -> Rc<queue_state::QueueState> {
            let state =
                Rc::new(queue_state::QueueState::new(None, Some(&event), queue_state::QueueStateFlags::empty()));
            let list = parser::entry::parse(core.command_borrow(), line, None).unwrap();
            core.client_borrow()
                .admission()
                .append(None, queue_item_batch::cmdq_get_command(list, Some(Rc::clone(&state))));
            queue::queues::cmdq_next(core.command_borrow(), None, &mut driver.io_context());
            state
        }

        /// Given repeats and an implicit key, when sent, then argument order and no-argument suppression survive.
        #[test]
        fn command_repeats_strings_and_only_injects_unsuppressed_implicit_events() {
            local_runtime::run_local(|| async {
                // Given
                let (core, mut driver, _, pane) = input_command_fixture();
                let mut socket = application_socket(&core, pane);
                let event = KeyEvent {
                    key: Key::from_char('q'),
                    ..Default::default()
                };
                // When
                for line in [
                    b"send-keys -t keys:0.0 -l -N 2 ab cd".as_slice(),
                    b"send-keys -t keys:0.0 -N 3",
                    b"send-keys -t keys:0.0",
                ] {
                    run_input_command(&core, &mut driver, line, event.clone());
                }
                // Then
                assert_eq!(application_bytes(&core, pane, &mut socket).await, b"abcdabcdq");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a read-only destination and bad repeats, when sent, then refusal precedes reset and injection.
        #[test]
        fn command_validation_refuses_before_reset_or_input() {
            local_runtime::run_local(|| async {
                // Given
                let (core, mut driver, session, pane) = input_command_fixture();
                input_command_client(&core, b"readonly", ClientFlags::READ_ONLY, session);
                let mut socket = application_socket(&core, pane);
                core.mux_borrow()
                    .screens()
                    .with_pane_mut(pane, |screens| {
                        screens
                            .colour_palette_mut()
                            .set_foreground(Colour::Palette(42));
                    });
                // When / Then
                for (line, diagnostic) in [
                    (
                        b"send-keys -t keys:0.0 -c readonly -RN 0 x".as_slice(),
                        b"readonly message: Client is read-only".as_slice(),
                    ),
                    (b"send-keys -t keys:0.0 -c absent -RN 0 x", b"readonly message: Repeat count too small"),
                ] {
                    run_input_command(&core, &mut driver, line, KeyEvent::default());
                    assert_eq!(
                        core.ui_borrow()
                            .message_log()
                            .newest_first()[0]
                            .text
                            .as_slice(),
                        diagnostic
                    );
                }
                assert_eq!(
                    core.mux_borrow()
                        .screens()
                        .with_pane(pane, |screens| screens
                            .colour_palette()
                            .foreground()),
                    Some(Colour::Palette(42))
                );
                assert_eq!(application_bytes(&core, pane, &mut socket).await, b"");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given copy mode and a read-only client, when repeated mode input is sent, then prefix precedes dispatch.
        #[test]
        fn command_mode_prefix_and_dispatch_bypass_mouse_reset_and_client_refusal() {
            local_runtime::run_local(|| async {
                // Given
                let (core, mut driver, session, pane) = input_command_fixture();
                input_command_client(&core, b"readonly", ClientFlags::READ_ONLY, session);
                run_input_command(&core, &mut driver, b"copy-mode -t keys:0.0", KeyEvent::default());
                // When / Then
                run_input_command(
                    &core,
                    &mut driver,
                    b"send-keys -t keys:0.0 -c absent -N 3",
                    KeyEvent::default(),
                );
                assert_eq!(Modes::new(core.ui_borrow()).with_current(pane, |mode| mode.prefix()), Some(3));
                run_input_command(
                    &core,
                    &mut driver,
                    b"send-keys -t keys:0.0 -c readonly -XMR cancel",
                    KeyEvent::default(),
                );
                assert!(
                    !core
                        .ui_borrow()
                        .pane_mode_active(pane)
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a valid mouse report and a mode, when -M is sent, then only the mouse routes and writes back.
        #[test]
        fn command_mouse_dispatch_preserves_priority_and_shared_event_writeback() {
            local_runtime::run_local(|| async {
                // Given
                let (core, mut driver, session, pane) = input_command_fixture();
                let client = input_command_client(&core, b"mouse", ClientFlags::empty(), session);
                install_mode(&core, pane);
                let (session_id, window_id, pane_id) = core
                    .mux_borrow()
                    .with_registry(|models| {
                        let pane = models
                            .pane(pane)
                            .unwrap();
                        (
                            models
                                .session(session)
                                .unwrap()
                                .id(),
                            models
                                .window(
                                    pane.window_key()
                                        .unwrap(),
                                )
                                .unwrap()
                                .id(),
                            pane.id(),
                        )
                    });
                let event = KeyEvent {
                    key: Key::from_char('q'),
                    m: MouseEvent {
                        valid: true,
                        session_id: Some(session_id),
                        window_id: Some(window_id),
                        pane_id: Some(pane_id),
                        key: Key::MOUSEDOWN1_PANE,
                        x: 7,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                // When
                let _state =
                    run_input_command(&core, &mut driver, b"send-keys -t keys:0.0 -c mouse -MR ignored", event);
                // Then
                assert!(!Modes::new(core.ui_borrow()).is_current(pane, &WINDOW_CLOCK_MODE));
                assert!(
                    core.client_borrow()
                        .with_clients(|clients| clients
                            .client(client)
                            .is_some())
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given session prefixes, when either prefix is requested, then the selected key is injected once.
        #[test]
        fn command_prefix_selects_primary_and_secondary_session_options() {
            local_runtime::run_local(|| async {
                // Given
                let (core, mut driver, session, pane) = input_command_fixture();
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        let options = models
                            .session_mut(session)
                            .unwrap()
                            .options_mut();
                        options.set_number(b"prefix", i64::from(b'p'));
                        options.set_number(b"prefix2", i64::from(b'q'));
                    });
                let mut socket = application_socket(&core, pane);
                // When
                for line in [b"send-prefix -t keys:0.0".as_slice(), b"send-prefix -2 -t keys:0.0"] {
                    run_input_command(&core, &mut driver, line, KeyEvent::default());
                }
                // Then
                assert_eq!(application_bytes(&core, pane, &mut socket).await, b"pq");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given application cursor mode and palette overrides, when reset with input, then encoding sees the reset.
        #[test]
        fn command_reset_precedes_key_encoding_and_suppresses_implicit_event() {
            local_runtime::run_local(|| async {
                // Given
                let (core, mut driver, _, pane) = input_command_fixture();
                root::refresh_settings(&core);
                input_key_build(
                    core.format_borrow()
                        .characters(),
                );
                let mut socket = application_socket(&core, pane);
                core.mux_borrow()
                    .screens()
                    .with_pane_mut(pane, |screens| {
                        screens
                            .base_mut()
                            .insert_mode(ScreenMode::CURSOR_KEYS);
                        screens
                            .colour_palette_mut()
                            .set_foreground(Colour::Palette(42));
                    });
                // When
                run_input_command(&core, &mut driver, b"send-keys -t keys:0.0 -R Up", KeyEvent::default());
                run_input_command(
                    &core,
                    &mut driver,
                    b"send-keys -t keys:0.0 -R",
                    KeyEvent {
                        key: Key::from_char('q'),
                        ..Default::default()
                    },
                );
                // Then
                assert_eq!(application_bytes(&core, pane, &mut socket).await, b"\x1b[A");
                assert_eq!(
                    core.mux_borrow()
                        .screens()
                        .with_pane(pane, |screens| screens
                            .colour_palette()
                            .foreground()),
                    Some(Colour::Default)
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        use soma_ui::mode::clock::clock_mode::WINDOW_CLOCK_MODE;

        /// Clock mode makes key delivery observable: its real handler exits on a key.
        fn install_mode(core: &CommandFixture, pane: PaneKey) {
            use soma_interaction::mode::entry::ModeEntry;
            assert!(ModeEntry::new(core.command_borrow()).set_pane(
                pane,
                None,
                &WINDOW_CLOCK_MODE,
                None,
                None,
                None
            ));
        }

        /// C window.c:2134–2149: modes precede fd/INPUTOFF checks, require a client, drop MouseMove and strip flags.
        #[test]
        fn mode_input_precedes_application_gates_and_filters_client_motion_and_flags() {
            local_runtime::run_local(|| async {
                use crate::test_fixtures;
                use crate::test_fixtures::root;
                use crate::test_fixtures::root::clients;
                let core = test_fixtures::test_core();
                let pane = root::pane(
                    &core,
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        models
                            .pane_mut(pane)
                            .unwrap()
                            .insert_flags(PaneFlags::INPUTOFF)
                    });
                install_mode(&core, pane);
                let client = clients::register_test_client(&core, b"mode");
                let mut mouse = MouseEvent {
                    x: 7,
                    ..Default::default()
                };
                let key = Key::from_char('q') | KeyModifiers::CTRL | KeyModifiers::SENT | KeyModifiers::LITERAL;
                assert_eq!(
                    send_key(core.command_borrow(), pane, PaneKeyInput::new(None, key, Some(&mut mouse))),
                    Ok(())
                );
                assert_eq!(
                    send_key(
                        core.command_borrow(),
                        pane,
                        PaneKeyInput::new(Some(client), Key::MOUSEMOVE_PANE, Some(&mut mouse))
                    ),
                    Ok(())
                );
                assert!(Modes::new(core.ui_borrow()).is_current(pane, &WINDOW_CLOCK_MODE));
                assert_eq!(mouse.x, 7);

                assert_eq!(
                    send_key(
                        core.command_borrow(),
                        pane,
                        PaneKeyInput::new(Some(client), key, Some(&mut mouse))
                    ),
                    Ok(())
                );

                assert!(!Modes::new(core.ui_borrow()).is_current(pane, &WINDOW_CLOCK_MODE));
                assert!(
                    core.mux_borrow()
                        .with_pane_process(pane, |record| !record
                            .io()
                            .has_live_pty())
                        .unwrap()
                );
            })
            .unwrap();
        }

        /// Installs a small real application socket; queued encoder output is flushed by the ordinary I/O loop.
        fn application_socket(core: &CommandFixture, pane: PaneKey) -> UnixStream {
            let (writer, reader) = UnixStream::pair().unwrap();
            reader
                .set_nonblocking(true)
                .unwrap();
            test_fixtures::install_pty(core.mux_borrow(), pane, writer.into());
            reader
        }

        /// Drains a bounded small write through the real transport and returns the exact application bytes.
        async fn application_bytes(core: &CommandFixture, pane: PaneKey, reader: &mut UnixStream) -> Vec<u8> {
            let mux = core.mux_borrow();
            let pty = mux
                .with_pane_process(pane, |record| {
                    record
                        .io()
                        .pty()
                        .unwrap()
                })
                .unwrap();
            test_fixtures::flush_stream(
                mux.streams()
                    .io(),
                pty,
            )
            .await;
            let mut bytes = Vec::new();
            assert_eq!(
                reader
                    .read_to_end(&mut bytes)
                    .unwrap_err()
                    .kind(),
                ErrorKind::WouldBlock
            );
            bytes
        }

        /// C window.c:2149–2153: INPUTOFF suppresses real application writes, not merely input without a PTY.
        #[test]
        fn inputoff_with_a_stream_suppresses_bytes_until_reenabled() {
            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let pane = root::pane(
                    &core,
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let mut socket = application_socket(&core, pane);
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        let pane = models
                            .pane_mut(pane)
                            .unwrap();
                        pane.insert_flags(PaneFlags::INPUTOFF);
                        pane.options_mut()
                            .set_number(b"synchronize-panes", 0);
                    });
                let input = || PaneKeyInput::new(None, Key::from_char('x'), None);
                assert_eq!(send_key(core.command_borrow(), pane, input()), Ok(()));
                assert_eq!(application_bytes(&core, pane, &mut socket).await, b"");

                core.mux_borrow()
                    .with_registry_mut(|models| {
                        models
                            .pane_mut(pane)
                            .unwrap()
                            .remove_flags(PaneFlags::INPUTOFF)
                    });
                assert_eq!(send_key(core.command_borrow(), pane, input()), Ok(()));
                assert_eq!(application_bytes(&core, pane, &mut socket).await, b"x");
            })
            .unwrap();
        }

        /// C window.c:2095–2102,2152–2158: synchronization re-encodes each eligible peer and never fans out mouse.
        #[test]
        fn synchronization_preserves_per_pane_bytes_and_the_eligible_target_set() {
            local_runtime::run_local(|| async {
                use std::result::Result as NumberResult;

                use soma_error::error::NumberRefusal;
                use soma_mux::layout::layout_arguments::LayoutArguments;
                use soma_mux::layout::layout_tree::{allocate_tiled_split, parse_tiled_split};
                use soma_mux::spawn::flags::SpawnFlags;
                use soma_mux::window::windows::Windows;
                use soma_server::layout_fix;

                /// This scene only splits in half, so no numeric argument may be requested.
                struct HalfSplit;
                impl LayoutArguments for HalfSplit {
                    fn has_flag(&self, _: u8) -> bool {
                        false
                    }
                    fn percentage(&self, _: u8, _: i64, _: i64, _: i64) -> NumberResult<i64, NumberRefusal> {
                        unreachable!("half split has no percentage")
                    }
                    fn number(&self, _: u8, _: i64, _: i64) -> NumberResult<i64, NumberRefusal> {
                        unreachable!("half split has no number")
                    }
                }
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                root::refresh_settings(&core);
                input_key_build(
                    core.format_borrow()
                        .characters(),
                );
                // Wide enough for the peer to be halved once for each of the four extra tiled panes.
                let (window, source, peer) = root::split_window(&core, 161, 5);
                let [disabled, opted_out, mode, hidden, endpointless] = [(); 5]
                    .map(|_| pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default()));
                let other_window = root::pane(
                    &core,
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let targets = [source, peer, disabled, opted_out, mode, hidden, other_window];
                let mut sockets = targets.map(|pane| application_socket(&core, pane));
                mux.with_registry_mut(|models| {
                    for pane in targets
                        .into_iter()
                        .chain([endpointless])
                    {
                        models
                            .pane_mut(pane)
                            .unwrap()
                            .options_mut()
                            .set_number(b"synchronize-panes", i64::from(pane != opted_out));
                    }
                    models
                        .pane_mut(disabled)
                        .unwrap()
                        .insert_flags(PaneFlags::INPUTOFF);
                });
                for pane in [disabled, opted_out, mode, endpointless] {
                    let split =
                        parse_tiled_split(mux, &HalfSplit, window, peer, SpawnFlags::HORIZONTAL).unwrap();
                    let cell = allocate_tiled_split(mux, window, peer, split).unwrap();
                    layout_fix::assign_pane(core.server_borrow(), window, cell, pane, false);
                }
                Windows::new(mux).set_zoomed(window, true);
                install_mode(&core, mode);
                mux.screens()
                    .with_pane_mut(source, |screens| {
                        screens
                            .base_mut()
                            .insert_mode(ScreenMode::CURSOR_KEYS)
                    })
                    .unwrap();

                assert_eq!(
                    send_key(
                        core.command_borrow(),
                        source,
                        PaneKeyInput::new(None, Key::UP | KeyModifiers::CURSOR, None)
                    ),
                    Ok(())
                );

                for ((pane, socket), expected) in targets
                    .into_iter()
                    .zip(&mut sockets)
                    .zip([b"\x1bOA".as_slice(), b"\x1b[A", b"", b"", b"", b"", b""])
                {
                    assert_eq!(application_bytes(&core, pane, socket).await, expected, "target {pane:?}");
                }
                assert!(Modes::new(core.ui_borrow()).is_current(mode, &WINDOW_CLOCK_MODE));
                let pane_id = mux.with_registry(|models| {
                    models
                        .pane(source)
                        .unwrap()
                        .id()
                });
                mux.screens()
                    .with_pane_mut(source, |screens| {
                        screens
                            .base_mut()
                            .insert_mode(ScreenMode::MOUSE_STANDARD | ScreenMode::MOUSE_SGR)
                    })
                    .unwrap();
                let mut mouse = MouseEvent {
                    pane_id: Some(pane_id),
                    button: 0,
                    sgr_type: Some(b'M'),
                    x: 2,
                    y: 1,
                    ..Default::default()
                };
                assert_eq!(
                    send_key(
                        core.command_borrow(),
                        source,
                        PaneKeyInput::new(None, Key::MOUSEDOWN1_PANE, Some(&mut mouse))
                    ),
                    Ok(())
                );
                assert_eq!(application_bytes(&core, source, &mut sockets[0]).await, b"\x1b[<0;3;2M");
                assert_eq!(application_bytes(&core, peer, &mut sockets[1]).await, b"");
            })
            .unwrap();
        }

        /// C window.c:2152–2158: source encoding errors stop synchronization, but peer encoding errors are ignored.
        #[test]
        fn source_encoding_failure_stops_fanout_but_peer_failure_does_not_escape() {
            local_runtime::run_local(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                root::refresh_settings(&core);
                let (_, source, peer) = root::split_window(&core, 41, 5);
                let mut source_socket = application_socket(&core, source);
                let mut peer_socket = application_socket(&core, peer);
                core.mux_borrow()
                    .with_registry_mut(|models| {
                        for pane in [source, peer] {
                            models
                                .pane_mut(pane)
                                .unwrap()
                                .options_mut()
                                .set_number(b"synchronize-panes", 1);
                        }
                    });
                let key = Key::from(0x7fu64) | KeyModifiers::CTRL;
                let input = || PaneKeyInput::new(None, key, None);
                let mux = core.mux_borrow();
                mux.screens()
                    .with_pane_mut(peer, |screens| {
                        screens
                            .base_mut()
                            .insert_mode(ScreenMode::EXTENDED_KEYS_2)
                    })
                    .unwrap();
                assert_eq!(send_key(core.command_borrow(), source, input()), Err(UnencodableKey));
                assert_eq!(application_bytes(&core, source, &mut source_socket).await, b"");
                assert_eq!(application_bytes(&core, peer, &mut peer_socket).await, b"");

                mux.screens()
                    .with_pane_mut(source, |screens| {
                        screens
                            .base_mut()
                            .insert_mode(ScreenMode::EXTENDED_KEYS_2)
                    })
                    .unwrap();
                mux.screens()
                    .with_pane_mut(peer, |screens| {
                        screens
                            .base_mut()
                            .remove_mode(ScreenMode::EXTENDED_KEYS_2)
                    })
                    .unwrap();
                assert_eq!(send_key(core.command_borrow(), source, input()), Ok(()));
                assert_eq!(application_bytes(&core, source, &mut source_socket).await, b"\x1b[27;5;127~");
                assert_eq!(application_bytes(&core, peer, &mut peer_socket).await, b"");
            })
            .unwrap();
        }
    }

    mod hexadecimal_keys {
        use super::*;

        /// Given C-style hexadecimal bytes, when read as literal keys, then signs, prefixes and leading space survive.
        #[test]
        fn accepts_c_prefixes_and_negative_zero() {
            // Given
            let cases: &[(&[u8], u8)] = &[
                (b"0", 0),
                (b"ff", 255),
                (b"FF", 255),
                (b"0x7f", 127),
                (b"+0X80", 128),
                (b" \t\r\n\x0b\x0c41", 65),
                (b"-0", 0),
                (b"-0x00", 0),
                (b"0000000000000000000000000000000ff", 255),
                (b"41\0tail", 65),
                (b"\0tail", 0),
            ];
            // When / Then
            for &(bytes, expected) in cases {
                assert_eq!(parse_hex_key(bytes), Some(expected), "hex bytes {bytes:?}");
            }
        }

        /// Given invalid or out-of-byte-range text, when read as literal keys, then no key is injected.
        #[test]
        fn rejects_incomplete_numbers_trailing_space_and_overflow() {
            // Given
            let cases: &[&[u8]] = &[
                b"",
                b" ",
                b"+",
                b"-",
                b"0x",
                b"0xg",
                b"ff ",
                b"-1",
                b"100",
                b"ffffffffffffffffffffffffffffffff",
                b"\xff",
                b"+ 1",
                b"1g",
            ];
            // When / Then
            for &bytes in cases {
                assert_eq!(parse_hex_key(bytes), None, "hex bytes {bytes:?}");
            }
        }

        /// Given every two-byte string, when parsed, then the result matches the frozen strtol boundary.
        #[test]
        fn all_two_byte_inputs_match_the_frozen_c_parser() {
            // Given
            let mut digest = 0xcbf2_9ce4_8422_2325u64;
            let mut accepted = 0;
            for first in 0..=u8::MAX {
                for second in 0..=u8::MAX {
                    let bytes = [first, second];
                    // When
                    let output = match parse_hex_key(&bytes) {
                        Some(value) => {
                            accepted += 1;
                            [1, value]
                        }
                        None => [0, 0],
                    };
                    for byte in output {
                        digest = (digest ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
                    }
                }
            }
            // Then: marker + byte for Some, two zero bytes for None, in ascending input order.
            assert_eq!(accepted, 917);
            assert_eq!(digest, 0x222a_e796_ef3e_c594);
        }
    }
}
