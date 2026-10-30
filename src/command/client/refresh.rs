pub use crate::client::Client;
use crate::client::ClientView;
use crate::client::client_state::ClientState;
use crate::emulator::pane_screens::ScreenFlags;
use crate::platform::log::LogBytes;
use crate::server::client_terminal;
use crate::server::terminal_viewport;
use crate::text::c_string_bytes;
use crate::tty::keys::tty_keys_colours;

use crate::command::CommandBorrow;
use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::control::{ControlClients, ControlWindowSize};
use crate::events::monitor::monitor_parse;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, CommandError, Error, NumberArgument};
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{ClientKey, WindowKey};
use crate::kernel::mux_id::WindowId;
use crate::kernel::number::parse_number;
use crate::kernel::pane_id::PaneId;
use crate::kernel::queue_item::QueueFlow;
use crate::language::{Args, Command};
use crate::mux::mux_state::MuxState;
use crate::mux::window::{WINDOW_MAXIMUM, WINDOW_MINIMUM};
use crate::server::window_resizes::WindowResizes;

pub(crate) const CMD_REFRESH_CLIENT_EXEC: CmdExec = cmd_refresh_client_exec;
/// Ports `cmd_refresh_client_update_subscription()` from `cmd-refresh-client.c`.
/// Installs a parsed control subscription, or removes the named subscription when parsing fails.
fn cmd_refresh_client_update_subscription(command: CommandBorrow<'_>, target_client: ClientKey, value: &[u8]) {
    let controls = ControlClients::new(
        command
            .server()
            .control(),
    );
    let Some(subscription) = monitor_parse(value) else {
        controls
            .context(target_client)
            .unsubscribe(value);
        return;
    };
    controls
        .context(target_client)
        .subscribe(subscription);
}
/// Parsed control-client size request: a client size or a per-window override (`None` clears it).
#[derive(Debug, PartialEq, Eq)]
enum ControlSizeUpdate {
    Window(WindowId, Option<Size>),
    Client(Size),
}

/// Parses tmux's scanf-compatible `-C` syntax, ignoring trailing bytes after matched dimensions.
/// Returns `None` without a client-size match or window ID; a window ID alone clears its override.
fn parse_control_size(value: &[u8]) -> Option<ControlSizeUpdate> {
    let value = c_string_bytes(value);
    if let Some(value) = value.strip_prefix(b"@") {
        let (id, rest) = scan_control_number(value)?;
        let size = rest
            .strip_prefix(b":")
            .and_then(|value| {
                let (width, rest) = scan_control_number(value)?;
                let (height, _) = scan_control_number(rest.strip_prefix(b"x")?)?;
                Some(Size {
                    width,
                    height,
                })
            });
        // A matched window ID clears its size even if the rest of the scanf pattern fails.
        return Some(ControlSizeUpdate::Window(WindowId::new(id), size));
    }
    let (width, rest) = scan_control_number(value)?;
    let rest = match rest.split_first()? {
        (b',' | b'x', rest) => rest,
        _ => return None,
    };
    let (height, _) = scan_control_number(rest)?;
    Some(ControlSizeUpdate::Client(Size {
        width,
        height,
    }))
}

/// Reads the `%u` prefix control clients used: C whitespace/sign, u64 saturation, then u32 narrowing.
fn scan_control_number(value: &[u8]) -> Option<(u32, &[u8])> {
    let start = value
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'..=b'\r'))
        .unwrap_or(value.len());
    let value = &value[start..];
    let (negative, digits) = match value {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, value),
    };
    let length = digits
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let magnitude = digits[..length]
        .iter()
        .try_fold(0u64, |value, byte| {
            value
                .checked_mul(10)?
                .checked_add(u64::from(byte - b'0'))
        });
    let number = match magnitude {
        None => u64::MAX,
        // C strtoul negates a representable magnitude modulo 2^64 before storing its low 32 bits.
        Some(number) if negative => number.wrapping_neg(),
        Some(number) => number,
    };
    Some((number as u32, &digits[length..]))
}

/// Validates `-C` dimensions and updates the resolved control client's size or window override.
/// Reports malformed/out-of-range sizes; callers recalculate windows after a successful update.
/// Port of the validation/update portion of `cmd_refresh_client_control_client_size()`.
/// # Panics
/// Panics if `-C` lacks its parsed value or the resolved client is absent.
/// # Errors
/// Reports invalid syntax or out-of-range dimensions before changing client state.
fn apply_control_size(arguments: &Args, ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let value = arguments
        .get(b'C')
        .expect("the -C flag requires a value");
    let Some(update) = parse_control_size(value) else {
        let error = Error::from(CommandError::ArgumentsSizeInvalid);
        ctx.report(&error);
        return Err(error);
    };
    let size = match update {
        ControlSizeUpdate::Window(_, size) => size,
        ControlSizeUpdate::Client(size) => Some(size),
    };
    if let Some(size) = size
        && (!(WINDOW_MINIMUM..=WINDOW_MAXIMUM).contains(&size.width)
            || !(WINDOW_MINIMUM..=WINDOW_MAXIMUM).contains(&size.height))
    {
        let error = Error::from(CommandError::ArgumentsSizeOutOfRange);
        ctx.report(&error);
        return Err(error);
    }
    let command = ctx.command_borrow();
    let (target_client, _) = CommandQueues::new(command)
        .item(ctx.item_id())
        .target_keys();
    let target_client = target_client.expect("control size target is registered");
    command
        .clients()
        .with_clients_mut(|clients| {
            let client = clients
                .client_mut(target_client)
                .expect("control size client disappeared");
            apply_control_size_update(
                client,
                command
                    .server()
                    .control()
                    .store(),
                update,
            );
        });
    Ok(QueueFlow::Normal)
}

/// Commits validated dimensions from `cmd_refresh_client_control_client_size()` under one client borrow.
/// Logs window overrides before changing them; the caller recalculates sizes after releasing the borrow.
fn apply_control_size_update(
    client: &mut Client,
    controls: &crate::control::ControlStore,
    update: ControlSizeUpdate,
) {
    match update {
        ControlSizeUpdate::Window(window, Some(size)) => {
            crate::log_debug!(
                "cmd_refresh_client_control_client_size: client {} window @{}: size {}x{}",
                LogBytes::new(client.name()),
                window.get(),
                size.width,
                size.height
            );
            if let Some(mut state) = controls.state_mut(
                client
                    .key()
                    .expect("control client is registered"),
            ) {
                state.set_window_size(
                    window,
                    ControlWindowSize {
                        width: size.width,
                        height: size.height,
                    },
                );
            }
            client.note_window_size_changed();
        }
        ControlSizeUpdate::Window(window, None) => {
            crate::log_debug!(
                "cmd_refresh_client_control_client_size: client {} window @{}: no size",
                LogBytes::new(client.name()),
                window.get()
            );
            if let Some(mut state) = controls.state_mut(
                client
                    .key()
                    .expect("control client is registered"),
            ) {
                state.clear_window_size(window);
            }
        }
        ControlSizeUpdate::Client(size) => {
            client
                .tty_mut()
                .set_size(size, Size::default());
            client.note_size_changed();
        }
    }
}
/// Splits a control `%pane:payload` request using C-compatible numeric prefix parsing.
/// Returns `None` when the marker, colon, or numeric pane ID cannot be matched.
fn parse_control_pane_update(value: &[u8]) -> Option<(PaneId, &[u8])> {
    if !value.starts_with(b"%") {
        return None;
    }
    let split_index = value
        .iter()
        .position(|byte| *byte == b':')?;
    let (pane_name, report) = value.split_at(split_index);
    let (pane_id, _) = scan_control_number(&c_string_bytes(pane_name)[1..])?;
    Some((PaneId::new(pane_id), &report[1..]))
}

/// Ports `cmd_refresh_client_update_offset()` from `cmd-refresh-client.c`.
/// Applies on/off/pause/continue to a control pane; malformed requests and unknown panes/states are ignored.
fn cmd_refresh_client_update_control_pane(
    mux: &MuxState,
    command: CommandBorrow<'_>,
    client: ClientKey,
    value: &[u8],
) {
    let Some((pane_id, update)) = parse_control_pane_update(value) else {
        return;
    };
    let pane = mux
        .borrow_registry()
        .pane_key_by_id(pane_id);
    let Some(pane) = pane else {
        return;
    };
    let controls = ControlClients::new(
        command
            .server()
            .control(),
    );
    match update {
        b"on" => controls
            .context(client)
            .set_pane_on(pane),
        b"off" => controls
            .context(client)
            .set_pane_off(pane),
        b"continue" => controls
            .context(client)
            .continue_pane(pane),
        b"pause" => controls
            .context(client)
            .pause_pane(pane),
        _ => {}
    }
}

/// Ports `cmd_refresh_report()` from `cmd-refresh-client.c`.
/// Parses a pane colour report, updates TTY flags and accepted colours, and marks background changes
/// for theme refresh. Malformed reports or missing panes leave pane colours unchanged.
fn cmd_refresh_client_report_control_pane(
    mux: &MuxState,
    clients: &ClientState,
    command: CommandBorrow<'_>,
    client: ClientKey,
    value: &[u8],
) {
    let Some((pane_id, report)) = parse_control_pane_update(value) else {
        return;
    };
    let pane = {
        let registry = mux.borrow_registry();
        let Some(pane) = registry.pane_key_by_id(pane_id) else {
            return;
        };
        if registry
            .pane(pane)
            .is_none()
        {
            return;
        }
        pane
    };
    let ui = command.ui();
    let (mut background, mut foreground) = ui
        .with_pane_ui(pane, |ui| ui.control_colours())
        .unwrap_or((None, None));
    let client_name = {
        clients.assert_registry_unborrowed();
        let clients = clients
            .registry()
            .borrow();
        let client = clients
            .client(client)
            .expect("registered client disappeared");
        client
            .name()
            .to_vec()
    };
    let parsed = {
        let mut clients = clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(client)
            .expect("registered client disappeared");
        let tty = client.tty_mut();
        let original = tty.flags();
        let mut flags = original;
        let parsed = tty_keys_colours(&mut flags, report, &mut foreground, &mut background, Some(&client_name));
        tty.remove_flags(original & !flags);
        tty.insert_flags(flags & !original);
        parsed.is_ok()
    };
    if !parsed {
        return;
    }
    let previous_background = ui
        .with_pane_ui(pane, |ui| ui.control_colours())
        .and_then(|colours| colours.0);
    let live = {
        let mut registry = mux
            .registry()
            .borrow_mut();
        match registry.pane_mut(pane) {
            Some(pane) => {
                if background != previous_background {
                    let mux = command.mux();
                    mux.screens()
                        .insert_flags(pane.model_key(), ScreenFlags::THEMECHANGED);
                }
                true
            }
            None => false,
        }
    };
    if live {
        ui.with_pane_ui_mut(pane, |ui| ui.set_control_colours(background, foreground));
    }
}
/// Executes `refresh-client`, port of `cmd_refresh_client_exec()` in `cmd-refresh-client.c`.
/// For `-t`, handles panning/reset (`-LRUDc`), clipboard query (`-l`), flags (`-f`/`-F`), colour reports
/// (`-r`), redraw (`-S`), or control pane/subscription/size updates (`-A`/`-B`/`-C`), in that order.
/// Reports invalid adjustments/sizes and rejects control updates on non-control clients.
/// # Panics
/// Panics if the resolved client, required pan window or parsed flag values are absent.
/// # Errors
/// Reports adjustment/size failures or a non-control client requesting control-only updates.
fn cmd_refresh_client_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let clients = command_pack.clients();
    let has = |flag| arguments.flag_count(flag) != 0;
    let target_client = ctx
        .target_client_key()
        .expect("command target client is not registered");
    let client = ClientView::new(clients, target_client);
    // Step 1: panning and clipboard requests return before flag/report/control updates.
    if has(b'c') || has(b'L') || has(b'R') || has(b'U') || has(b'D') {
        return refresh_client_pan(arguments, ctx);
    }
    if has(b'l') {
        client_terminal::clipboard_query(command_pack.server(), target_client);
        return Ok(QueueFlow::Normal);
    }
    // Step 2: flags and colour reports take effect even if a later control-only request fails.
    if let Some(flags) = arguments.get(b'F') {
        crate::server::client_flags::set_flags(command_pack.server(), target_client, flags);
    }
    if let Some(flags) = arguments.get(b'f') {
        crate::server::client_flags::set_flags(command_pack.server(), target_client, flags);
    }
    if let Some(report) = arguments.get(b'r') {
        cmd_refresh_client_report_control_pane(
            mux.mux(),
            clients.clients(),
            command_pack,
            target_client,
            report,
        );
    }
    // Step 3: ordinary redraws bypass the control-client requirement; control requests preserve A/B/C priority.
    if !has(b'A') && !has(b'B') && !has(b'C') {
        client.update(|client| {
            client.request_redraw_of(ClientFlags::STATUS_FORCE);
            if has(b'S') {
                client.request_status_redraw();
            } else {
                client.request_redraw();
            }
        });
        return Ok(QueueFlow::Normal);
    }
    if !client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::CONTROL)
    }) {
        let error = Error::from(ClientError::ConnectionControlRequired);
        ctx.report(&error);
        return Err(error);
    }
    if !has(b'A') && !has(b'B') {
        let result = apply_control_size(arguments, ctx);
        if result.is_ok() {
            WindowResizes::new(command_pack.server()).recalculate_all(true);
        }
        return result;
    }
    let update_flag = if has(b'A') { b'A' } else { b'B' };
    for value in arguments.flag_values(update_flag) {
        let value = value
            .string()
            .expect("the control flag requires a value");
        if update_flag == b'A' {
            cmd_refresh_client_update_control_pane(mux.mux(), command_pack, target_client, value);
        } else {
            cmd_refresh_client_update_subscription(command_pack, target_client, value);
        }
    }
    Ok(QueueFlow::Normal)
}

/// Applies the early panning branch of `cmd_refresh_client_exec()` before other refresh flags.
/// # Panics
/// Panics if validated arguments or the target client's current window are absent.
/// # Errors
/// Reports and returns an invalid adjustment before updating pan state or requesting redraw.
fn refresh_client_pan(arguments: &Args, ctx: &CmdCtx<'_, '_>) -> CmdResult {
    let command = ctx.command_borrow();
    let target_client = ctx
        .target_client_key()
        .expect("command target client is not registered");
    let client = ClientView::new(command.clients(), target_client);
    let has = |flag| arguments.flag_count(flag) != 0;
    let adjust = if arguments.count() == 0 {
        1
    } else {
        let adjustment = arguments
            .string(0)
            .expect("the argument count was checked");
        match parse_number(adjustment, 1, i64::from(i32::MAX)) {
            Ok(adjustment) => adjustment as u32,
            Err(refusal) => {
                let error = Error::from(CommandError::ArgumentsNumber {
                    argument: NumberArgument::Adjustment,
                    refusal,
                });
                ctx.report(&error);
                return Err(error);
            }
        }
    };
    if has(b'c') {
        client.update(|client| client.set_pan_window_key(None));
    } else {
        let (window, size) = command
            .clients()
            .with_registry_and_clients(|models, clients| {
                let window = clients
                    .client_current_window(models, target_client)
                    .expect("pan client has a current window");
                let key = window
                    .key()
                    .expect("pan window is registered");
                (key, window.size())
            });
        client.update(|client| {
            pan_client(client, window, size, arguments, adjust);
        });
    }
    terminal_viewport::update_client(command.server(), target_client);
    client.update(Client::request_redraw);
    Ok(QueueFlow::Normal)
}

/// Adjusts one client's pan offset in `cmd_refresh_client_exec()` without releasing its borrow.
/// Initializes offsets from the current viewport when switching pan windows and retains C unsigned room arithmetic.
fn pan_client(client: &mut Client, window: WindowKey, size: Size, arguments: &Args, adjust: u32) {
    let has = |flag| arguments.flag_count(flag) != 0;
    let mut pan = client.pan();
    let viewport = client
        .tty()
        .viewport()
        .area;
    if client.pan_window_key() != Some(window) {
        client.set_pan_window_key(Some(window));
        pan = viewport.origin;
    }
    // C's unsigned room wraps if the client fits one axis but exceeds the other.
    if has(b'L') {
        pan.x = pan
            .x
            .saturating_sub(adjust);
    } else if has(b'R') {
        pan.x += adjust;
        let room = size
            .width
            .wrapping_sub(
                viewport
                    .size
                    .width,
            );
        pan.x = pan
            .x
            .min(room);
    } else if has(b'U') {
        pan.y = pan
            .y
            .saturating_sub(adjust);
    } else if has(b'D') {
        pan.y += adjust;
        let room = size
            .height
            .wrapping_sub(
                viewport
                    .size
                    .height,
            );
        pan.y = pan
            .y
            .min(room);
    }
    client.set_pan(pan);
}

#[cfg(test)]
mod tests {
    use super::*;

    mod control_sizes {
        use super::*;

        /// Given scanf-compatible signs, whitespace and large numbers, when read, then the same u32 values survive.
        #[test]
        fn retains_unsigned_conversion_boundaries() {
            // Given
            let cases: &[(&[u8], u32, u32)] = &[
                (b" +80,\t24suffix", 80, 24),
                (b"4294967296x24", 0, 24),
                (b"18446744073709551615,24", u32::MAX, 24),
                (b"18446744073709551616,24", u32::MAX, 24),
                (b"-18446744073709551616,24", u32::MAX, 24),
                (b"80,24\xff", 80, 24),
            ];
            // When / Then
            for &(value, width, height) in cases {
                assert_eq!(
                    parse_control_size(value),
                    Some(ControlSizeUpdate::Client(Size {
                        width,
                        height
                    })),
                    "size bytes {value:?}"
                );
            }
        }

        /// Given control-client size text, when scanned, then suffixes and partial window matches retain scanf semantics.
        #[test]
        fn retains_partial_window_matches_and_suffixes() {
            // Given
            let size = Size {
                width: 80,
                height: 24,
            };
            let cases: &[(&[u8], ControlSizeUpdate)] = &[
                (b"@7:80x24tail", ControlSizeUpdate::Window(WindowId::new(7), Some(size))),
                (b"@7:", ControlSizeUpdate::Window(WindowId::new(7), None)),
                (b"@7", ControlSizeUpdate::Window(WindowId::new(7), None)),
                (b"@7:bad", ControlSizeUpdate::Window(WindowId::new(7), None)),
                (b"80,24tail", ControlSizeUpdate::Client(size)),
                (b"80x24\0ignored", ControlSizeUpdate::Client(size)),
                (
                    b"-1,24",
                    ControlSizeUpdate::Client(Size {
                        width: u32::MAX,
                        height: 24,
                    }),
                ),
            ];
            // When / Then
            for (bytes, expected) in cases {
                assert_eq!(parse_control_size(bytes).as_ref(), Some(expected), "size bytes {bytes:?}");
            }
        }

        /// Given incomplete client dimensions or a missing window number, when scanned, then parsing fails.
        #[test]
        fn rejects_missing_dimensions_and_window_numbers() {
            // Given
            for bytes in [b"".as_slice(), b"@", b"@x:80x24", b"80", b"80x", b"80 24"] {
                // When / Then
                assert_eq!(parse_control_size(bytes), None, "size bytes {bytes:?}");
            }
        }
    }

    mod control_panes {
        use super::*;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::kernel::colour::Colour;
        use crate::mux::test_support::model_registry;

        /// Missing panes stop before any effect or client state access, even for valid requests.
        #[test]
        fn missing_panes_do_not_trigger_effects() {
            let core = crate::command::test_support::test_core();
            let client = register_test_client(&core, b"missing-pane");
            let mux = MuxState::new();
            let clients = ClientState::new();

            // Conflicting real-store borrows make any unintended effect or client access fail.
            core.client_borrow()
                .with_clients_mut(|_| {
                    for update in [b"%7:on".as_slice(), b"%7:off", b"%7:continue", b"%7:pause"] {
                        cmd_refresh_client_update_control_pane(&mux, core.command_borrow(), client, update);
                    }
                });
            let _clients = clients
                .registry()
                .borrow_mut();
            cmd_refresh_client_report_control_pane(
                &mux,
                &clients,
                core.command_borrow(),
                client,
                b"%7:\x1b]11;rgb:00/00/00\x07",
            );
        }

        /// Unknown state tokens stop after the pane lookup without dispatching a control effect.
        #[test]
        fn unknown_pane_states_do_not_trigger_effects() {
            let core = crate::command::test_support::test_core();
            let (_, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let client = register_test_client(&core, b"unknown-state");
            let id = core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    let _ = model_registry::index_pane(registry, pane);
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    pane.id()
                        .get()
                });

            core.client_borrow()
                .with_clients_mut(|_| {
                    for state in ["", "unknown", "ON", "on ", "off-extra"] {
                        let update = format!("%{id}:{state}");
                        cmd_refresh_client_update_control_pane(
                            core.mux_borrow()
                                .mux(),
                            core.command_borrow(),
                            client,
                            update.as_bytes(),
                        );
                    }
                });
        }

        /// Given pending foreground and background queries, when one colour is reported, then only its wait bit clears.
        #[test]
        fn colour_reports_preserve_unrelated_tty_flags() {
            use crate::tty::TtyFlags;

            // Given
            let core = crate::command::test_support::test_core();
            let clients = core.client_borrow();
            let (_, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let client = register_test_client(&core, b"colours");
            let flags = TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND | TtyFlags::FREEZE;
            let id = clients.with_registry_and_clients_mut(|models, clients| {
                let _ = model_registry::index_pane(models, pane);
                clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .insert_flags(flags);
                models
                    .pane(pane)
                    .unwrap()
                    .id()
                    .get()
            });

            // When
            let report = format!("%{id}:\x1b]10;rgb:ff/00/00\x07");
            cmd_refresh_client_report_control_pane(
                core.mux_borrow()
                    .mux(),
                clients.clients(),
                core.command_borrow(),
                client,
                report.as_bytes(),
            );

            // Then
            clients.with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(client)
                        .unwrap()
                        .tty()
                        .flags(),
                    flags & !TtyFlags::WAIT_FOREGROUND
                );
            });
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.control_colours()),
                Some((None, Some(Colour::Rgb(255, 0, 0))))
            );
        }

        /// Given a malformed colour reply, when refreshing its pane, then both colours and pending flags remain intact.
        #[test]
        fn malformed_colour_reports_leave_state_unchanged() {
            use crate::tty::TtyFlags;

            // Given
            let core = crate::command::test_support::test_core();
            let clients = core.client_borrow();
            let (_, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let client = register_test_client(&core, b"colours");
            let flags = TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND;
            let id = clients.with_registry_and_clients_mut(|models, clients| {
                let _ = model_registry::index_pane(models, pane);
                clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .insert_flags(flags);
                models
                    .pane(pane)
                    .unwrap()
                    .id()
                    .get()
            });

            // When
            let report = format!("%{id}:\x1b]10;rgb:ff/00/00");
            cmd_refresh_client_report_control_pane(
                core.mux_borrow()
                    .mux(),
                clients.clients(),
                core.command_borrow(),
                client,
                report.as_bytes(),
            );

            // Then
            clients.with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(client)
                        .unwrap()
                        .tty()
                        .flags(),
                    flags
                );
            });
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.control_colours()),
                Some((None, None))
            );
        }

        /// Background changes mark theme refresh, while a repeated report leaves the cleared flag untouched.
        #[test]
        fn background_reports_only_mark_changed_colours() {
            let core = crate::command::test_support::test_core();
            let mux = core.mux_borrow();
            let (_, pane, _) = crate::command::test_support::root::split_window(&core, 81, 24);
            let client = register_test_client(&core, b"colours");
            let id = mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                pane.id()
                    .get()
            });
            let report = format!("%{id}:\x1b]11;rgb:00/00/00\x07");
            cmd_refresh_client_report_control_pane(
                mux.mux(),
                core.client_borrow()
                    .clients(),
                core.command_borrow(),
                client,
                report.as_bytes(),
            );
            assert_eq!(
                core.ui_borrow()
                    .with_pane_ui(pane, |ui| ui.control_colours()),
                Some((Some(Colour::Rgb(0, 0, 0)), None))
            );
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane)
                    .unwrap();
                assert!(
                    mux.screens()
                        .flags(pane.model_key())
                        .contains(crate::emulator::pane_screens::ScreenFlags::THEMECHANGED)
                );
                mux.screens()
                    .remove_flags(pane.model_key(), crate::emulator::pane_screens::ScreenFlags::THEMECHANGED);
            });
            cmd_refresh_client_report_control_pane(
                mux.mux(),
                core.client_borrow()
                    .clients(),
                core.command_borrow(),
                client,
                report.as_bytes(),
            );
            mux.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert!(
                    !mux.screens()
                        .flags(pane.model_key())
                        .contains(crate::emulator::pane_screens::ScreenFlags::THEMECHANGED)
                );
            });
        }

        /// Given pane IDs with suffixes or C unsigned syntax, when split, then only the first colon separates the report.
        #[test]
        fn retains_id_prefixes_and_report_bytes() {
            // Given
            let cases: &[(&[u8], u32, &[u8])] = &[
                (b"%7:on", 7, b"on"),
                (b"%7suffix:off", 7, b"off"),
                (b"% -1:continue", u32::MAX, b"continue"),
                (b"%+4294967296:fg:bg\xff", 0, b"fg:bg\xff"),
                (b"%7:", 7, b""),
            ];
            // When / Then
            for &(value, id, report) in cases {
                assert_eq!(parse_control_pane_update(value), Some((PaneId::new(id), report)), "{value:?}");
            }
        }

        /// Given missing digits, prefixes or separators, when split, then the malformed update is ignored.
        #[test]
        fn rejects_incomplete_pane_updates() {
            // Given
            for value in [b"".as_slice(), b"7:on", b"%:on", b"%+:on", b"%7", b"%\0 7:on"] {
                // When / Then
                assert_eq!(parse_control_pane_update(value), None, "{value:?}");
            }
        }
    }
}
