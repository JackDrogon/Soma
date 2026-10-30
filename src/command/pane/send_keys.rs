use crate::client::{ClientView, KeyEvent};
use crate::command::CommandBorrow;
use crate::command::args::number_and_expand;
use crate::command::interaction::key_dispatch::{key_bindings_dispatch, server_client_handle_key};
use crate::command::interaction::pane_input::send_key;
use crate::command::target::FindState;
use crate::config::key_bindings::KeyTableRef;
use crate::config::options::OptionOwner;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, CommandError, Error, NumberArgument, Result, UiError};
use crate::kernel::model_key::PaneKey;
use crate::kernel::queue_item::QueueItemId;
use crate::text::c_string_bytes;
use std::ptr;

use crate::command::interaction::mode::dispatch;
use crate::command::queue::CmdCtx;
use crate::command::table::{CmdExec, CmdResult};
use crate::kernel::queue_item::QueueFlow;
use crate::language::catalogue::pane::CMD_SEND_PREFIX_ENTRY;
use crate::language::{Args, Command};
use crate::mux::pane_input_modes::PaneKeyInput;
use crate::ui::mode::Modes;
use crate::ui::mode::descriptor::ModeCommandArgs;
use crate::ui::mode::id::ModeId;

use crate::emulator::input::input_reset_pane;
pub use crate::kernel::key::Key;
use crate::kernel::key::KeyModifiers;
use crate::platform::text_diagnostics::WidthTableExt;
use crate::text::utf8::Utf8DecodeStatus;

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
        if send_key(
            command,
            pane,
            PaneKeyInput {
                client: ctx.target_client_key(),
                key,
                mouse: None,
            },
        )
        .is_err()
        {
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
    let value = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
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
    let input = PaneKeyInput {
        client: ctx.target_client_key(),
        key: event
            .m
            .key,
        mouse: Some(&mut event.m),
    };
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
    use super::*;
    use crate::mux::window::PaneFlags;

    mod pane_input {
        use super::*;
        use crate::command::test_support::CommandFixture;
        use crate::command::test_support::IoFixture;
        use crate::emulator::keys::{UnencodableKey, input_key_build};
        use crate::emulator::screen::{Screen, ScreenMode};
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::ClientKey;
        use crate::kernel::mouse::MouseEvent;
        use crate::runtime::NativeEndpoint;
        use crate::ui::mode::ModeCtx;
        use crate::ui::mode::descriptor::ModeKeyArgs;
        use crate::ui::mode::descriptor::probe::ModeFixture;
        use crate::ui::mode::panes::WindowPanesFlags;
        use crate::ui::test_support as U;
        use crate::ui::test_support::mode_state::ModeStateScreen;
        use std::cell::RefCell;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;
        use std::time::Duration;

        /// Builds a linked command target and role without starting a server or child process.
        fn input_command_fixture()
        -> (std::rc::Rc<CommandFixture>, IoFixture, crate::kernel::model_key::SessionKey, PaneKey) {
            let owner = crate::command::test_support::test_core();
            crate::config::test_support::install_non_command_defaults(
                owner
                    .mux_borrow()
                    .globals(),
            );
            let (window, pane, _) = crate::command::test_support::root::split_window(&owner, 80, 24);
            let session = crate::command::test_support::root::clients::session(&owner, b"keys");
            let link = crate::server::session_links::attach(owner.server_borrow(), session, window, 0).unwrap();
            crate::server::session_links::set_current(owner.server_borrow(), session, Some(link));
            let parser = owner
                .server_borrow()
                .with_input(None, |input| {
                    crate::emulator::input::InputParserHandle::new(
                        input,
                        crate::emulator::input::InputOwner::Pane(pane),
                    )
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
            crate::command::test_support::finish_loading(core.command_borrow(), &mut driver.io_context());
            (core, driver, session, pane)
        }

        /// Registers an attached destination with the presentation deadlines used by command reporting.
        fn input_command_client(
            core: &CommandFixture,
            name: &[u8],
            flags: ClientFlags,
            session: crate::kernel::model_key::SessionKey,
        ) -> ClientKey {
            let client =
                crate::command::test_support::root::clients::register_test_client_with_flags_and_session(
                    core,
                    name,
                    flags,
                    Some(session),
                );
            let [status, message] = [(); 2].map(|()| {
                core.mux_borrow()
                    .deadlines()
                    .new_deadline_order()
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
        ) -> Rc<crate::queue::QueueState> {
            let state = Rc::new(crate::queue::QueueState::new(
                None,
                Some(&event),
                crate::queue::QueueStateFlags::empty(),
            ));
            let list = crate::command::parser::parse(core.command_borrow(), line, None).unwrap();
            core.client_borrow()
                .admission()
                .append(None, crate::queue::cmdq_get_command(list, Some(Rc::clone(&state))));
            crate::command::queue::cmdq_next(core.command_borrow(), None, &mut driver.io_context());
            state
        }

        /// Given repeats and an implicit key, when sent, then argument order and no-argument suppression survive.
        #[tokio::test(flavor = "current_thread")]
        async fn command_repeats_strings_and_only_injects_unsuppressed_implicit_events() {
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
            assert_eq!(application_bytes(&core, &mut driver, pane, &mut socket).await, b"abcdabcdq");
            driver
                .shutdown()
                .await
                .unwrap();
        }

        /// Given a read-only destination and bad repeats, when sent, then refusal precedes reset and injection.
        #[tokio::test(flavor = "current_thread")]
        async fn command_validation_refuses_before_reset_or_input() {
            // Given
            let (core, mut driver, session, pane) = input_command_fixture();
            input_command_client(&core, b"readonly", ClientFlags::READ_ONLY, session);
            let mut socket = application_socket(&core, pane);
            core.mux_borrow()
                .screens()
                .with_pane_mut(pane, |screens| {
                    screens
                        .colour_palette_mut()
                        .set_foreground(crate::kernel::colour::Colour::Palette(42));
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
                Some(crate::kernel::colour::Colour::Palette(42))
            );
            assert_eq!(application_bytes(&core, &mut driver, pane, &mut socket).await, b"");
            driver
                .shutdown()
                .await
                .unwrap();
        }

        /// Given copy mode and a read-only client, when repeated mode input is sent, then prefix precedes dispatch.
        #[tokio::test(flavor = "current_thread")]
        async fn command_mode_prefix_and_dispatch_bypass_mouse_reset_and_client_refusal() {
            // Given
            let (core, mut driver, session, pane) = input_command_fixture();
            input_command_client(&core, b"readonly", ClientFlags::READ_ONLY, session);
            run_input_command(&core, &mut driver, b"copy-mode -t keys:0.0", KeyEvent::default());
            // When / Then
            run_input_command(&core, &mut driver, b"send-keys -t keys:0.0 -c absent -N 3", KeyEvent::default());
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
        }

        /// Given a valid mouse report and a mode, when -M is sent, then only the mouse routes and writes back.
        #[tokio::test(flavor = "current_thread")]
        async fn command_mouse_dispatch_preserves_priority_and_shared_event_writeback() {
            // Given
            let (core, mut driver, session, pane) = input_command_fixture();
            let client = input_command_client(&core, b"mouse", ClientFlags::empty(), session);
            let recorded = install_mode(&core, pane);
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
            let state =
                run_input_command(&core, &mut driver, b"send-keys -t keys:0.0 -c mouse -MR ignored", event);
            // Then
            assert_eq!(
                recorded
                    .borrow()
                    .keys,
                [(Some(client), Key::MOUSEDOWN1_PANE)]
            );
            assert_eq!(
                state
                    .mouse_event()
                    .x,
                8
            );
            driver
                .shutdown()
                .await
                .unwrap();
        }

        /// Given session prefixes, when either prefix is requested, then the selected key is injected once.
        #[tokio::test(flavor = "current_thread")]
        async fn command_prefix_selects_primary_and_secondary_session_options() {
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
            assert_eq!(application_bytes(&core, &mut driver, pane, &mut socket).await, b"pq");
            driver
                .shutdown()
                .await
                .unwrap();
        }

        /// Given application cursor mode and palette overrides, when reset with input, then encoding sees the reset.
        #[tokio::test(flavor = "current_thread")]
        async fn command_reset_precedes_key_encoding_and_suppresses_implicit_event() {
            // Given
            let (core, mut driver, _, pane) = input_command_fixture();
            crate::command::test_support::root::refresh_settings(&core);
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
                        .set_foreground(crate::kernel::colour::Colour::Palette(42));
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
            assert_eq!(application_bytes(&core, &mut driver, pane, &mut socket).await, b"\x1b[A");
            assert_eq!(
                core.mux_borrow()
                    .screens()
                    .with_pane(pane, |screens| screens
                        .colour_palette()
                        .foreground()),
                Some(crate::kernel::colour::Colour::Default)
            );
            driver
                .shutdown()
                .await
                .unwrap();
        }

        /// Minimal mode state records exactly what reaches its key callback.
        #[derive(Default)]
        struct InputMode {
            screen: Option<Box<Screen>>,
            keys: Vec<(Option<ClientKey>, Key)>,
        }

        impl ModeStateScreen for InputMode {
            fn read_screen<R>(&self, read: impl FnOnce(&Screen) -> R) -> R {
                read(
                    self.screen
                        .as_deref()
                        .unwrap(),
                )
            }

            fn with_screen_slot<R>(&mut self, access: impl FnOnce(&mut Option<Box<Screen>>) -> R) -> R {
                access(&mut self.screen)
            }
        }

        /// No external resources are attached to the recording mode.
        fn free_mode(_: &mut ModeCtx<'_>, (): ()) {}

        /// Records routed input and proves the mutable mouse borrow reaches the mode unchanged.
        fn record_key(_: CommandBorrow<'_>, mode: &mut ModeCtx<'_>, args: ModeKeyArgs<'_>) {
            mode.state::<InputMode>()
                .borrow_mut()
                .keys
                .push((args.client, args.key));
            if let Some(mouse) = args.mouse {
                mouse.x += 1;
            }
        }

        static RECORD_KEY: crate::command::interaction::mode::dispatch::ModeKeyCallback = record_key;

        static INPUT_MODE: ModeFixture = {
            let mut fixture =
                ModeFixture::new(&INPUT_MODE, "input-witness", WindowPanesFlags::empty(), free_mode);
            fixture.set_key(&RECORD_KEY);
            fixture
        };

        /// Installs a normal initialized mode entry without invoking an unrelated production mode initializer.
        fn install_mode(core: &CommandFixture, pane: PaneKey) -> Rc<RefCell<InputMode>> {
            let (state, recorded) = U::mode_state::new(
                InputMode {
                    screen: Some(Box::default()),
                    ..Default::default()
                },
                false,
            );
            let mut entry = core
                .mux_borrow()
                .with_registry(|models| {
                    U::mode_entry::new(
                        models
                            .pane(pane)
                            .unwrap(),
                        None,
                        INPUT_MODE.descriptor(),
                        U::ui_borrow::new_mode_instance(core.ui_borrow()),
                    )
                });
            U::mode_entry::install_state(&mut entry, state);
            U::mode_entry::finish_initialization(&mut entry);
            core.ui_borrow()
                .with_pane_ui_mut(pane, |ui| U::pane_ui::insert_mode_entry(ui, 0, entry))
                .unwrap();
            recorded
        }

        /// C window.c:2134–2149: modes precede fd/INPUTOFF checks, require a client, drop MouseMove and strip flags.
        #[test]
        fn mode_input_precedes_application_gates_and_filters_client_motion_and_flags() {
            let core = crate::command::test_support::test_core();
            let pane = crate::command::test_support::root::pane(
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
            let recorded = install_mode(&core, pane);
            let client = crate::command::test_support::root::clients::register_test_client(&core, b"mode");
            let mut mouse = MouseEvent {
                x: 7,
                ..Default::default()
            };
            let key = Key::from_char('q') | KeyModifiers::CTRL | KeyModifiers::SENT | KeyModifiers::LITERAL;
            assert_eq!(
                send_key(
                    core.command_borrow(),
                    pane,
                    PaneKeyInput {
                        client: None,
                        key,
                        mouse: Some(&mut mouse)
                    }
                ),
                Ok(())
            );
            assert_eq!(
                send_key(
                    core.command_borrow(),
                    pane,
                    PaneKeyInput {
                        client: Some(client),
                        key: Key::MOUSEMOVE_PANE,
                        mouse: Some(&mut mouse)
                    }
                ),
                Ok(())
            );
            assert!(
                recorded
                    .borrow()
                    .keys
                    .is_empty()
            );
            assert_eq!(mouse.x, 7);

            assert_eq!(
                send_key(
                    core.command_borrow(),
                    pane,
                    PaneKeyInput {
                        client: Some(client),
                        key,
                        mouse: Some(&mut mouse)
                    }
                ),
                Ok(())
            );

            assert_eq!(
                recorded
                    .borrow()
                    .keys,
                [(Some(client), Key::from_char('q') | KeyModifiers::CTRL)]
            );
            assert_eq!(mouse.x, 8);
            assert!(
                core.mux_borrow()
                    .with_pane_process(pane, |record| record
                        .io()
                        .descriptor()
                        .is_none())
                    .unwrap()
            );
        }

        /// Installs a small real application socket; queued encoder output is flushed by the ordinary endpoint.
        fn application_socket(core: &CommandFixture, pane: PaneKey) -> UnixStream {
            let (writer, reader) = UnixStream::pair().unwrap();
            reader
                .set_nonblocking(true)
                .unwrap();
            core.mux_borrow()
                .with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .install_endpoint(NativeEndpoint::create(writer.into(), false, true));
                });
            reader
        }

        /// Drains a bounded small write through the real transport and returns the exact application bytes.
        async fn application_bytes(
            core: &CommandFixture,
            driver: &mut IoFixture,
            pane: PaneKey,
            reader: &mut UnixStream,
        ) -> Vec<u8> {
            for _ in 0..16 {
                let pending = core
                    .mux_borrow()
                    .with_pane_process_mut(pane, |record| {
                        let endpoint = record
                            .io_mut()
                            .endpoint_mut()
                            .unwrap();
                        let mut io = driver.io_context();
                        let (resources, ready) = io
                            .io()
                            .resources_and_endpoint_ready();
                        endpoint.open(resources, ready);
                        let _ = endpoint.service();
                        endpoint.pending_write_bytes()
                    })
                    .unwrap();
                if pending == 0 {
                    let mut bytes = Vec::new();
                    assert_eq!(
                        reader
                            .read_to_end(&mut bytes)
                            .unwrap_err()
                            .kind(),
                        ErrorKind::WouldBlock
                    );
                    return bytes;
                }
                // Pending core work makes role progress ready without allowing the reactor to run.
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            panic!("application output did not drain");
        }

        /// C window.c:2149–2153: INPUTOFF suppresses real application writes, not merely endpointless input.
        #[tokio::test(flavor = "current_thread")]
        async fn inputoff_with_an_endpoint_suppresses_bytes_until_reenabled() {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = IoFixture::start(owner).unwrap();
            let pane = crate::command::test_support::root::pane(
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
            let input = || PaneKeyInput {
                client: None,
                key: Key::from_char('x'),
                mouse: None,
            };
            assert_eq!(send_key(core.command_borrow(), pane, input()), Ok(()));
            assert_eq!(application_bytes(&core, &mut driver, pane, &mut socket).await, b"");

            core.mux_borrow()
                .with_registry_mut(|models| {
                    models
                        .pane_mut(pane)
                        .unwrap()
                        .remove_flags(PaneFlags::INPUTOFF)
                });
            assert_eq!(send_key(core.command_borrow(), pane, input()), Ok(()));
            assert_eq!(application_bytes(&core, &mut driver, pane, &mut socket).await, b"x");
        }

        /// C window.c:2095–2102,2152–2158: synchronization re-encodes each eligible peer and never fans out mouse.
        #[tokio::test(flavor = "current_thread")]
        async fn synchronization_preserves_per_pane_bytes_and_the_eligible_target_set() {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            let mut driver = IoFixture::start(owner).unwrap();
            crate::command::test_support::root::refresh_settings(&core);
            input_key_build(
                core.format_borrow()
                    .characters(),
            );
            let (window, source, peer) = crate::command::test_support::root::split_window(&core, 41, 5);
            let [disabled, opted_out, mode, hidden, endpointless] = [(); 5].map(|_| {
                crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default())
            });
            let other_window = crate::command::test_support::root::pane(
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
                for pane in [disabled, opted_out, mode, endpointless] {
                    let window = models
                        .window_mut(window)
                        .unwrap();
                    let cell = crate::mux::test_support::layout_tree::create(window.layout_mut(), None);
                    window
                        .layout_mut()
                        .set_size(cell, 5, 1, 0, 0);
                    crate::mux::test_support::layout_tree::make_leaf(window.layout_mut(), cell, pane);
                    models
                        .pane_mut(pane)
                        .unwrap()
                        .set_layout_cell(Some(cell));
                }
                crate::mux::test_support::window::set_zoomed(
                    models
                        .window_mut(window)
                        .unwrap(),
                    true,
                );
            });
            let recorded = install_mode(&core, mode);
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
                    PaneKeyInput {
                        client: None,
                        key: Key::UP | KeyModifiers::CURSOR,
                        mouse: None
                    }
                ),
                Ok(())
            );

            for ((pane, socket), expected) in targets
                .into_iter()
                .zip(&mut sockets)
                .zip([b"\x1bOA".as_slice(), b"\x1b[A", b"", b"", b"", b"", b""])
            {
                assert_eq!(
                    application_bytes(&core, &mut driver, pane, socket).await,
                    expected,
                    "target {pane:?}"
                );
            }
            assert!(
                recorded
                    .borrow()
                    .keys
                    .is_empty()
            );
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
                    PaneKeyInput {
                        client: None,
                        key: Key::MOUSEDOWN1_PANE,
                        mouse: Some(&mut mouse)
                    }
                ),
                Ok(())
            );
            assert_eq!(application_bytes(&core, &mut driver, source, &mut sockets[0]).await, b"\x1b[<0;3;2M");
            assert_eq!(application_bytes(&core, &mut driver, peer, &mut sockets[1]).await, b"");
        }

        /// C window.c:2152–2158: source encoding errors stop synchronization, but peer encoding errors are ignored.
        #[tokio::test(flavor = "current_thread")]
        async fn source_encoding_failure_stops_fanout_but_peer_failure_does_not_escape() {
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = IoFixture::start(owner).unwrap();
            crate::command::test_support::root::refresh_settings(&core);
            let (_, source, peer) = crate::command::test_support::root::split_window(&core, 41, 5);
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
            let input = || PaneKeyInput {
                client: None,
                key,
                mouse: None,
            };
            let mux = core.mux_borrow();
            mux.screens()
                .with_pane_mut(peer, |screens| {
                    screens
                        .base_mut()
                        .insert_mode(ScreenMode::EXTENDED_KEYS_2)
                })
                .unwrap();
            assert_eq!(send_key(core.command_borrow(), source, input()), Err(UnencodableKey));
            assert_eq!(application_bytes(&core, &mut driver, source, &mut source_socket).await, b"");
            assert_eq!(application_bytes(&core, &mut driver, peer, &mut peer_socket).await, b"");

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
            assert_eq!(
                application_bytes(&core, &mut driver, source, &mut source_socket).await,
                b"\x1b[27;5;127~"
            );
            assert_eq!(application_bytes(&core, &mut driver, peer, &mut peer_socket).await, b"");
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
