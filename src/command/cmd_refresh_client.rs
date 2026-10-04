use crate::app::core::CoreState;
use crate::app::log::LogBytes;
pub use crate::app::server_client::Client;
use crate::app::server_client::ClientView;
use crate::platform::bytes::c_string_bytes;
use crate::terminal::tty::{TtyClient, TtyViewport};
use crate::terminal::tty_keys::tty_keys_colours;

use crate::command::arguments::{Args, parse_number};
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::control::ControlWindowSize;
use crate::error::{ClientError, CommandError, Error, NumberArgument};
use crate::events::monitor::monitor_parse;
use crate::geometry::Size;
use crate::mux::PaneId;
use crate::mux::WindowId;
use crate::mux::model::ClientKey;
use crate::mux::resize::{WINDOW_MAXIMUM, WINDOW_MINIMUM, WindowResizes};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;

pub static CMD_REFRESH_CLIENT_ENTRY: CommandEntry = CommandEntry {
    name: c"refresh-client",
    alias: Some(c"refresh"),
    args: ArgumentParseSpec {
        template: c"A:B:cC:Df:r:F:lLRSt:U",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK.union(CmdEntryFlags::CLIENT_T_FLAG),
    exec: cmd_refresh_client_exec,
};
fn cmd_refresh_client_update_subscription(core: &CoreState, target_client: ClientKey, value: &[u8]) {
    let Some(subscription) = monitor_parse(value) else {
        core.control_clients()
            .context(target_client)
            .unsubscribe(value);
        return;
    };
    core.control_clients()
        .context(target_client)
        .subscribe(subscription);
}
#[derive(Debug, PartialEq, Eq)]
enum ControlSizeUpdate {
    Window(WindowId, Option<Size>),
    Client(Size),
}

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
    let core = ctx.core();
    let (target_client, _) = core
        .command_queues()
        .item(ctx.item_id())
        .target_keys();
    let target_client = target_client.expect("control size target is registered");
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(target_client)
            .expect("control size client disappeared");
        match update {
            ControlSizeUpdate::Window(window, Some(size)) => {
                crate::log_debug!(
                    "cmd_refresh_client_control_client_size: client {} window @{}: size {}x{}",
                    LogBytes::new(client.name()),
                    window.get(),
                    size.width,
                    size.height
                );
                if let Some(state) = client.control_state_mut() {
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
                if let Some(state) = client.control_state_mut() {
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
    });
    Ok(CmdFlow::Normal)
}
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

fn cmd_refresh_client_update_control_pane(core: &CoreState, client: ClientKey, value: &[u8]) {
    let Some((pane_id, update)) = parse_control_pane_update(value) else {
        return;
    };
    let Some(pane) = core.with_registry(|registry| registry.pane_key_by_id(pane_id)) else {
        return;
    };
    let control = core
        .control_clients()
        .context(client);
    match update {
        b"on" => control.set_pane_on(pane),
        b"off" => control.set_pane_off(pane),
        b"continue" => control.continue_pane(pane),
        b"pause" => control.pause_pane(pane),
        _ => {}
    }
}

fn cmd_refresh_client_report_control_pane(core: &CoreState, client: ClientKey, value: &[u8]) {
    let Some((pane_id, report)) = parse_control_pane_update(value) else {
        return;
    };
    let Some((pane, mut foreground, mut background)) = core.with_registry(|registry| {
        let pane = registry.pane_key_by_id(pane_id)?;
        let pane_state = registry.pane(pane)?;
        let (background, foreground) = pane_state.control_colours();
        Some((pane, foreground, background))
    }) else {
        return;
    };
    let client = ClientView::new(core, client);
    let client_name = client.read(|client| {
        client
            .name()
            .to_vec()
    });
    let parsed = client.update(|client| {
        let tty = client.tty_mut();
        let original = tty.flags();
        let mut flags = original;
        let parsed = tty_keys_colours(&mut flags, report, &mut foreground, &mut background, Some(&client_name));
        tty.remove_flags(original & !flags);
        tty.insert_flags(flags & !original);
        parsed.is_ok()
    });
    if !parsed {
        return;
    }
    core.with_registry_mut(|registry| {
        let Some(pane) = registry.pane_mut(pane) else {
            return;
        };
        if background
            != pane
                .control_colours()
                .0
        {
            pane.insert_flags(crate::mux::window::PaneFlags::THEMECHANGED);
        }
        pane.set_control_colours(background, foreground);
    });
}
fn cmd_refresh_client_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let has = |flag| arguments.flag_count(flag) != 0;
    let target_client = ctx
        .target_client_key()
        .expect("command target client is not registered");
    let client = ClientView::new(core, target_client);
    if has(b'c') || has(b'L') || has(b'R') || has(b'U') || has(b'D') {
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
            let (window, size) = core.with_registry(|registry| {
                let window = registry
                    .client_current_window(target_client)
                    .expect("pan client has a current window");
                let key = window
                    .key()
                    .expect("pan window is registered");
                (key, window.size())
            });
            client.update(|client| {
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
            });
        }
        TtyViewport::update_client(core, target_client);
        client.update(Client::request_redraw);
        return Ok(CmdFlow::Normal);
    }
    if has(b'l') {
        TtyClient::new(core, target_client).clipboard_query();
        return Ok(CmdFlow::Normal);
    }
    if let Some(flags) = arguments.get(b'F') {
        client.set_flags(flags);
    }
    if let Some(flags) = arguments.get(b'f') {
        client.set_flags(flags);
    }
    if let Some(report) = arguments.get(b'r') {
        cmd_refresh_client_report_control_pane(core, target_client, report);
    }
    if !has(b'A') && !has(b'B') && !has(b'C') {
        client.update(|client| {
            client.request_redraw_of(crate::app::server_client::ClientFlags::STATUS_FORCE);
            if has(b'S') {
                client.request_status_redraw();
            } else {
                client.request_redraw();
            }
        });
        return Ok(CmdFlow::Normal);
    }
    if !client.read(|client| {
        client
            .flags()
            .contains(crate::app::server_client::ClientFlags::CONTROL)
    }) {
        let error = Error::from(ClientError::ConnectionControlRequired);
        ctx.report(&error);
        return Err(error);
    }
    if !has(b'A') && !has(b'B') {
        let result = apply_control_size(arguments, ctx);
        if result.is_ok() {
            WindowResizes::new(core).recalculate_all(true);
        }
        return result;
    }
    let update_flag = if has(b'A') { b'A' } else { b'B' };
    for value in arguments.flag_values(update_flag) {
        let value = value
            .string()
            .expect("the control flag requires a value");
        if update_flag == b'A' {
            cmd_refresh_client_update_control_pane(core, target_client, value);
        } else {
            cmd_refresh_client_update_subscription(core, target_client, value);
        }
    }
    Ok(CmdFlow::Normal)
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
        use crate::terminal::colour::Colour;

        /// Given pending foreground and background queries, when one colour is reported, then only its wait bit clears.
        #[test]
        fn colour_reports_preserve_unrelated_tty_flags() {
            use crate::terminal::tty::TtyFlags;

            // Given
            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let client = crate::app::server_client::test_support::register_test_client(&core, b"colours");
            let flags = TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND | TtyFlags::FREEZE;
            let id = core.with_registry_mut(|registry| {
                let _ = registry.index_pane(pane);
                registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .insert_flags(flags);
                registry
                    .pane(pane)
                    .unwrap()
                    .id()
                    .get()
            });

            // When
            let report = format!("%{id}:\x1b]10;rgb:ff/00/00\x07");
            cmd_refresh_client_report_control_pane(&core, client, report.as_bytes());

            // Then
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .client(client)
                        .unwrap()
                        .tty()
                        .flags(),
                    flags & !TtyFlags::WAIT_FOREGROUND
                );
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .control_colours(),
                    (None, Some(Colour::Rgb(255, 0, 0)))
                );
            });
        }

        /// Given a malformed colour reply, when refreshing its pane, then both colours and pending flags remain intact.
        #[test]
        fn malformed_colour_reports_leave_state_unchanged() {
            use crate::terminal::tty::TtyFlags;

            // Given
            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let client = crate::app::server_client::test_support::register_test_client(&core, b"colours");
            let flags = TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND;
            let id = core.with_registry_mut(|registry| {
                let _ = registry.index_pane(pane);
                registry
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .insert_flags(flags);
                registry
                    .pane(pane)
                    .unwrap()
                    .id()
                    .get()
            });

            // When
            let report = format!("%{id}:\x1b]10;rgb:ff/00/00");
            cmd_refresh_client_report_control_pane(&core, client, report.as_bytes());

            // Then
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .client(client)
                        .unwrap()
                        .tty()
                        .flags(),
                    flags
                );
                assert_eq!(
                    registry
                        .pane(pane)
                        .unwrap()
                        .control_colours(),
                    (None, None)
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
