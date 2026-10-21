/*
 * Copyright (c) 2007, 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
 * IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
 * OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 */

//! `MSG_COMMAND` and both directions of `MSG_SHELL`.

use std::{ffi::CStr, fmt};

use crate::payload::{c_string, empty, push_c_string};
use crate::{MAX_IMSGSIZE, MessageType, Outgoing, PayloadError};

const COMMAND_HEADER_LEN: usize = size_of::<i32>();

/// `MSG_COMMAND`: upstream `struct msg_command` (a native-endian `int argc`) followed by packed argv.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command<'a> {
    /// The `MSG_COMMAND` words in argv order, without their NUL terminators.
    pub arguments: Vec<&'a [u8]>,
}

impl<'a> Command<'a> {
    /// Packs `MSG_COMMAND` argv as adjacent NUL-terminated words after the count, as in `cmd_pack_argv`.
    ///
    /// Fails when packed argv exceeds `MAX_IMSGSIZE - 4` bytes or its count does not fit an `i32`
    /// (upstream "command too long", client.c:374). The sender separately rejects payloads exceeding
    /// one frame ("failed to send command", client.c:390); encoding does not enforce that limit.
    pub fn encode(arguments: &[&CStr]) -> Result<Outgoing, CommandTooLong> {
        let argc = i32::try_from(arguments.len()).map_err(|_| CommandTooLong)?;
        let mut payload = argc
            .to_ne_bytes()
            .to_vec();
        for argument in arguments {
            if argument
                .to_bytes_with_nul()
                .len()
                > MAX_IMSGSIZE as usize - payload.len()
            {
                return Err(CommandTooLong);
            }
            push_c_string(&mut payload, argument.to_bytes());
        }
        Ok(Outgoing::new(MessageType::MSG_COMMAND, payload))
    }

    /// Borrows `MSG_COMMAND` words in order, as in `server_client_dispatch_command` and `cmd_unpack_argv`.
    pub fn decode(payload: &'a [u8]) -> Result<Self, CommandDecodeError> {
        let (header, mut rest) = payload
            .split_first_chunk::<COMMAND_HEADER_LEN>()
            .ok_or(CommandDecodeError::Payload)?;
        let argc = i32::from_ne_bytes(*header);
        if !rest.is_empty() && rest.last() != Some(&0) {
            return Err(CommandDecodeError::Payload);
        }
        if argc == 0 {
            return Ok(Self {
                arguments: Vec::new(),
            });
        }
        if !(0..=1000).contains(&argc) {
            return Err(CommandDecodeError::Arguments);
        }

        let mut arguments = Vec::with_capacity(argc as usize);
        for _ in 0..argc {
            if rest.is_empty() {
                return Err(CommandDecodeError::Arguments);
            }
            let terminator = rest
                .iter()
                .position(|byte| *byte == 0)
                .expect("packed argv ends in NUL");
            arguments.push(&rest[..terminator]);
            rest = &rest[terminator + 1..];
        }
        Ok(Self {
            arguments,
        })
    }
}

/// The packed `MSG_COMMAND` does not fit (upstream "command too long").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandTooLong;

impl fmt::Display for CommandTooLong {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("command too long")
    }
}

impl std::error::Error for CommandTooLong {}

/// Why a `MSG_COMMAND` payload was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandDecodeError {
    /// `MSG_COMMAND` is shorter than its count or has non-empty argv without a final NUL: a protocol error.
    Payload,
    /// `MSG_COMMAND` has an invalid count or missing words: the server reports "command too long".
    Arguments,
}

impl fmt::Display for CommandDecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Payload => "invalid command message payload",
            Self::Arguments => "invalid command message arguments",
        })
    }
}

impl std::error::Error for CommandDecodeError {}

/// `MSG_SHELL` from the client: an empty request for the default shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellRequest;

impl ShellRequest {
    /// Encodes the empty client `MSG_SHELL` request.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_SHELL, Vec::new())
    }

    /// Decodes the client `MSG_SHELL` request, requiring an empty payload.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_SHELL` from the server: the shell path as a C string, without its NUL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shell<'a> {
    /// The `MSG_SHELL` path, without its trailing NUL.
    pub shell: &'a [u8],
}

impl<'a> Shell<'a> {
    /// Encodes the server `MSG_SHELL` response, appending one NUL.
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.shell);
        Outgoing::new(MessageType::MSG_SHELL, payload)
    }

    /// Decodes the server `MSG_SHELL` response, requiring a non-empty, NUL-terminated payload.
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            shell: c_string(payload)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    /// `client.c:381-387` and `cmd.c:290-295` send a native count followed by raw NUL-terminated words.
    #[test]
    fn encode_command_preserves_native_count_and_raw_words() {
        let message = Command::encode(&[c"display-message", c"raw-\xff"]).unwrap();
        let expected = [&2_i32.to_ne_bytes()[..], b"display-message\0raw-\xff\0"].concat();
        assert_eq!(u32::from(message.message_type()), 200);
        assert_eq!(message.payload(), expected);
    }

    /// `client.c:371-387` and `cmd.c:285-286` send only the zero count when there are no words.
    #[test]
    fn encode_command_without_words_has_only_the_count() {
        let message = Command::encode(&[]).unwrap();
        assert_eq!(u32::from(message.message_type()), 200);
        assert_eq!(message.payload(), 0_i32.to_ne_bytes());
    }

    /// `client.c:374,387,390` separates the inclusive argv packing limit from the later frame limit.
    #[test]
    fn encode_command_preserves_the_payload_limit() {
        let accepted = CString::new(vec![b'x'; MAX_IMSGSIZE as usize - 5]).unwrap();
        let message = Command::encode(&[accepted.as_c_str()]).unwrap();
        let mut expected = 1_i32
            .to_ne_bytes()
            .to_vec();
        expected.extend_from_slice(&vec![b'x'; MAX_IMSGSIZE as usize - 5]);
        expected.push(0);
        assert_eq!(message.payload(), expected);
        assert_eq!(
            message
                .payload()
                .len(),
            MAX_IMSGSIZE as usize
        );
        assert!(!message.fits());

        let rejected = CString::new(vec![b'x'; MAX_IMSGSIZE as usize - 4]).unwrap();
        assert_eq!(Command::encode(&[rejected.as_c_str()]), Err(CommandTooLong));
    }

    /// `client.c:374` limits packed bytes; `cmd.c:310` applies the 1000-word bound only on receipt.
    #[test]
    fn encode_command_does_not_apply_the_receive_count_limit() {
        let message = Command::encode(&vec![c""; 1001]).unwrap();
        let expected = [&1001_i32.to_ne_bytes()[..], &[0; 1001]].concat();
        assert_eq!(message.payload(), expected);
    }

    /// `server-client.c:2734-2735` rejects every header shorter than the native argument count.
    #[test]
    fn decode_command_rejects_short_headers() {
        for length in 0..4 {
            assert_eq!(Command::decode(&[0; 4][..length]), Err(CommandDecodeError::Payload));
        }
    }

    /// `server-client.c:2740-2743` validates the final NUL before `cmd.c:308-311` examines the count.
    #[test]
    fn decode_command_checks_termination_before_the_count() {
        for argc in [1_i32, 0, 1001, -1] {
            for argv in [&b"argument"[..], &b"a\0argument"[..]] {
                let payload = [&argc.to_ne_bytes()[..], argv].concat();
                assert_eq!(Command::decode(&payload), Err(CommandDecodeError::Payload));
            }
        }
    }

    /// `cmd.c:316-318` rejects exhaustion before all requested words have been unpacked.
    #[test]
    fn decode_command_rejects_missing_words() {
        let payload = [&2_i32.to_ne_bytes()[..], b"only-one\0"].concat();
        assert_eq!(Command::decode(&payload), Err(CommandDecodeError::Arguments));
    }

    /// `cmd.c:314-318` has the zero-length boundary fixed by DIFF.md: check before indexing, never panic.
    #[test]
    fn decode_command_rejects_empty_argv_for_a_positive_count() {
        assert_eq!(Command::decode(&1_i32.to_ne_bytes()), Err(CommandDecodeError::Arguments));
    }

    /// `cmd.c:310-311` rejects negative counts and counts above 1000, even when enough words follow.
    #[test]
    fn decode_command_rejects_out_of_range_counts() {
        for argc in [-1_i32, 1001] {
            let payload = [&argc.to_ne_bytes()[..], &[0; 1001]].concat();
            assert_eq!(Command::decode(&payload), Err(CommandDecodeError::Arguments));
        }
    }

    /// `cmd.c:310-311,315` accepts the inclusive 1000-word receive limit.
    #[test]
    fn decode_command_accepts_the_receive_count_limit() {
        let payload = [&1000_i32.to_ne_bytes()[..], &[0; 1000]].concat();
        assert_eq!(
            Command::decode(&payload),
            Ok(Command {
                arguments: vec![&b""[..]; 1000],
            })
        );
    }

    /// `cmd.c:308-309` ignores argv for a zero count after `server-client.c:2740` validates termination.
    #[test]
    fn decode_command_zero_count_ignores_argv() {
        for argv in [&b""[..], &b"ignored\0"[..]] {
            let payload = [&0_i32.to_ne_bytes()[..], argv].concat();
            assert_eq!(
                Command::decode(&payload),
                Ok(Command {
                    arguments: Vec::new(),
                })
            );
        }
    }

    /// `cmd.c:321-325` preserves empty words and stops each word at its next NUL.
    #[test]
    fn decode_command_preserves_empty_words() {
        let payload = [&2_i32.to_ne_bytes()[..], b"a\0\0"].concat();
        assert_eq!(
            Command::decode(&payload),
            Ok(Command {
                arguments: vec![&b"a"[..], &b""[..]],
            })
        );
    }

    /// `cmd.c:315,329` stops after argc words, ignoring any additional packed words.
    #[test]
    fn decode_command_ignores_words_beyond_the_count() {
        let payload = [&1_i32.to_ne_bytes()[..], b"a\0b\0"].concat();
        assert_eq!(
            Command::decode(&payload),
            Ok(Command {
                arguments: vec![&b"a"[..]],
            })
        );
    }

    /// `cmd.c:321-322` copies raw bytes, without UTF-8 decoding; this decoder borrows those same bytes.
    #[test]
    fn decode_command_borrows_raw_non_utf8_words_in_order() {
        let payload = [&2_i32.to_ne_bytes()[..], b"display-message\0raw-\xff\0"].concat();
        let command = Command::decode(&payload).unwrap();
        assert_eq!(command.arguments, [&b"display-message"[..], &b"raw-\xff"[..]]);
        assert_eq!(command.arguments[0].as_ptr(), payload[4..].as_ptr());
        assert_eq!(command.arguments[1].as_ptr(), payload[20..].as_ptr());
    }

    /// `client.c:375` reports packing failure; `server-client.c:2734-2745` distinguishes layout from argv failure.
    #[test]
    fn command_errors_preserve_their_diagnostics() {
        assert_eq!(CommandTooLong.to_string(), "command too long");
        assert_eq!(CommandDecodeError::Payload.to_string(), "invalid command message payload");
        assert_eq!(CommandDecodeError::Arguments.to_string(), "invalid command message arguments");
    }

    /// `client.c:396-397` sends `MSG_SHELL` with no payload bytes.
    #[test]
    fn encode_shell_request_is_empty() {
        let message = ShellRequest.encode();
        assert_eq!(u32::from(message.message_type()), 209);
        assert_eq!(message.payload(), b"");
    }

    /// `server-client.c:2645-2647` requires an empty shell request, rejecting even one byte.
    #[test]
    fn decode_shell_request_requires_an_empty_payload() {
        assert_eq!(ShellRequest::decode(b""), Ok(ShellRequest));
        assert_eq!(ShellRequest::decode(b"\0"), Err(PayloadError::Size));
    }

    /// `server-client.c:2955` sends the shell path as raw bytes followed by one NUL.
    #[test]
    fn encode_shell_appends_one_nul() {
        let message = Shell {
            shell: b"/bin/sh-\xff",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 209);
        assert_eq!(message.payload(), b"/bin/sh-\xff\0");
    }

    /// `client.c:678-679` rejects empty and unterminated shell responses, even with an earlier NUL.
    #[test]
    fn decode_shell_requires_a_final_nul() {
        for payload in [&b""[..], &b"/bin/sh"[..], &b"/bin/sh\0tail"[..]] {
            assert_eq!(Shell::decode(payload), Err(PayloadError::String));
        }
    }

    /// `client.c:678-681` treats the shell as a C string, taking raw bytes through only the first NUL.
    #[test]
    fn decode_shell_borrows_bytes_before_the_first_nul() {
        for (payload, shell) in [
            (&b"/bin/sh\0"[..], &b"/bin/sh"[..]),
            (&b"/bin/sh-\xff\0tail\0"[..], &b"/bin/sh-\xff"[..]),
            (&b"\0"[..], &b""[..]),
        ] {
            let message = Shell::decode(payload).unwrap();
            assert_eq!(message.shell, shell);
            assert_eq!(
                message
                    .shell
                    .as_ptr(),
                payload.as_ptr()
            );
        }
    }
}
