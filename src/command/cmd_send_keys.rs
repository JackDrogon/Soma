use crate::app::server_client::server_client_handle_key;
use crate::app::server_client::{ClientFlags, ClientView, KeyEvent};
use crate::config::key_bindings::{KeyTableRef, key_bindings_dispatch};
use crate::error::{ClientError, CommandError, Error, NumberArgument, UiError};
use crate::platform::bytes::c_string_bytes;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{CmdCtx, QueueItemId};
use crate::config::options::number as option_number;
use crate::mux::window::PaneFlags;
use crate::mux::window::{ModeCommandArgs, ModeKeyArgs};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::target_finder::TargetFinder;

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::terminal::input::input_reset_pane;
use crate::terminal::utf8::Utf8DecodeStatus;

pub static CMD_SEND_KEYS_ENTRY: CommandEntry = CommandEntry {
    name: c"send-keys",
    alias: Some(c"send"),
    args: ArgumentParseSpec {
        template: c"c:FHKlMN:Rt:X",
        lower: 0,
        upper: u32::MAX,
        cb: None,
    },
    usage: c"[-FHKlMRX] [-c target-client] [-N repeat-count] [-t target-pane] [key ...]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_C_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL)
        .union(CmdEntryFlags::READ_ONLY),
    exec: cmd_send_keys_exec,
};
pub static CMD_SEND_PREFIX_ENTRY: CommandEntry = CommandEntry {
    name: c"send-prefix",
    alias: None,
    args: ArgumentParseSpec {
        template: c"2t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-2] [-t target-pane]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_send_keys_exec,
};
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
            if server_client_handle_key(ctx.core(), client, event, None).is_some() {
                return Some(item);
            }
        } else if let Some(new_after) = server_client_handle_key(ctx.core(), client, event, after) {
            return Some(new_after);
        }
        return Some(item);
    }
    let pane = target
        .pane_key()
        .expect("key target pane is registered");
    let mode_id = ctx
        .core()
        .with_registry(|registry| {
            registry
                .pane(pane)
                .expect("key target pane is live")
                .current_mode_id()
        });
    let mode_table = if let Some(mode_id) = mode_id {
        ctx.core()
            .modes()
            .with_mode(mode_id, |mode| mode.key_table())
            .flatten()
    } else {
        None
    };
    let Some(mode_table) = mode_table else {
        if ctx
            .core()
            .panes()
            .send_key(
                pane,
                ModeKeyArgs {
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
    let table = KeyTableRef::lookup(ctx.core(), mode_table.to_bytes(), true)
        .expect("created mode key table should exist");
    let binding = table
        .table()
        .binding_cloned(key.without_flags());
    if let Some(binding) = binding {
        let dispatched = key_bindings_dispatch(ctx.core(), &binding, after, client, None, Some(target));
        after = Some(dispatched);
    }
    after
}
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
    if arguments.flag_count(b'l') == 0 {
        let key = Key::from_name(
            ctx.core()
                .utf8(),
            string,
        )
        .unwrap_or(Key::UNKNOWN);
        if key != Key::NONE && key != Key::UNKNOWN {
            after = cmd_send_keys_inject_key(ctx, after, arguments, key);
            if after.is_some() {
                return after;
            }
        }
    }
    let utf8 = ctx
        .core()
        .utf8();
    for character in utf8.characters(string) {
        let key = if character.len() == 1 && character.first_byte() <= 0x7f {
            Key::from(u64::from(character.first_byte()))
        } else if let (Utf8DecodeStatus::UTF8_DONE, packed) = utf8.pack_or_blank(&character) {
            Key::from(u64::from(packed))
        } else {
            continue;
        };
        after = cmd_send_keys_inject_key(ctx, after, arguments, key);
    }
    after
}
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
fn cmd_send_keys_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let client = ctx.target_client_key();
    let pane = target
        .pane_key()
        .expect("send-keys target pane");
    // Expansion and mode dispatch can re-enter the registry, so keep only values from the target.
    let (mode_id, session_owner) = core.with_registry(|registry| {
        let pane = target
            .pane_in(registry)
            .expect("send-keys target pane is live");
        let session_owner = target
            .session_in(registry)
            .map(|session| session.option_owner());
        (pane.current_mode_id(), session_owner)
    });
    let mut event = ctx.key_event();
    let mut after = Some(ctx.item_id());
    let mut repeats = 1;
    let count = arguments.count();
    let read_only = client.is_some_and(|key| {
        ClientView::new(core, key).read(|client| {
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
        repeats = match arguments.number_and_expand(core, ctx.item_id(), b'N', 1, i64::from(u32::MAX)) {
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
            let supports_command = core
                .modes()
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
    if arguments.flag_count(b'X') != 0 {
        let supports_command = mode_id.is_some_and(|mode_id| {
            core.modes()
                .with_mode(mode_id, |mode| mode.supports_command())
                .expect("active mode disappeared before command dispatch")
        });
        if !supports_command {
            let error = Error::from(UiError::ModeInactive);
            ctx.report(&error);
            return Err(error);
        }
        let mouse = if event
            .m
            .valid
        {
            Some(&mut event.m)
        } else {
            None
        };
        core.modes()
            .with_mode(mode_id.expect("command mode was checked"), |mode| {
                mode.command(ModeCommandArgs {
                    client,
                    session: target.session_key(),
                    winlink: target.winlink_key(),
                    arguments,
                    mouse,
                })
            });
        ctx.set_mouse_event(event.m);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'M') != 0 {
        let target = core.with_registry(|registry| TargetFinder::new(registry).mouse_pane_target(&event.m));
        let Some((pane, _, _)) = target else {
            let error = Error::from(CommandError::TargetMouseMissing);
            ctx.report(&error);
            return Err(error);
        };
        let _ = core
            .panes()
            .send_key(
                pane,
                ModeKeyArgs {
                    client,
                    key: event
                        .m
                        .key,
                    mouse: Some(&mut event.m),
                },
            );
        ctx.set_mouse_event(event.m);
        return Ok(CmdFlow::Normal);
    }
    if ptr::eq(command.entry(), &CMD_SEND_PREFIX_ENTRY) {
        let prefix: &[u8] = if arguments.flag_count(b'2') != 0 {
            b"prefix2"
        } else {
            b"prefix"
        };
        let key =
            Key::from(option_number(core, session_owner.expect("send-prefix target session"), prefix) as u64);
        let _ = cmd_send_keys_inject_key(ctx, Some(ctx.item_id()), arguments, key);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'R') != 0 {
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .expect("reset pane is live")
                .colour_palette_mut()
                .reset();
        });
        input_reset_pane(core, pane);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .expect("reset pane is live")
                .insert_flags(PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED | PaneFlags::REDRAW);
        });
    }
    if count == 0 {
        if arguments.flag_count(b'N') != 0 || arguments.flag_count(b'R') != 0 {
            return Ok(CmdFlow::Normal);
        }
        after = if arguments.flag_count(b'K') != 0 {
            Some(ctx.item_id())
        } else {
            None
        };
        for _ in 0..repeats {
            after = cmd_send_keys_inject_key(ctx, after, arguments, event.key);
        }
        return Ok(CmdFlow::Normal);
    }
    for _ in 0..repeats {
        for index in 0..count {
            after = cmd_send_keys_inject_string(ctx, after, arguments, index);
        }
    }
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;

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
