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

//! Connection setup: the identify messages a client sends before its first command (upstream
//! `client_send_identify`, `server_client_dispatch_identify`).

use crate::payload::{c_string, empty, exact, push_c_string};
use crate::{MAX_PAYLOAD_LEN, MessageType, Outgoing, PayloadError};

/// `MSG_IDENTIFY_FLAGS`: legacy 32-bit client flags, received but never sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyFlags {
    /// The `MSG_IDENTIFY_FLAGS` client flag bits.
    pub flags: i32,
}

impl IdentifyFlags {
    /// Decodes `MSG_IDENTIFY_FLAGS`, requiring exactly four native-endian bytes.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            flags: i32::from_ne_bytes(exact::<4>(payload)?),
        })
    }
}

/// `MSG_IDENTIFY_TERM`: the client's terminal name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyTerm<'a> {
    /// The `MSG_IDENTIFY_TERM` name, without its trailing NUL.
    pub term: &'a [u8],
}

impl<'a> IdentifyTerm<'a> {
    /// Encodes `MSG_IDENTIFY_TERM`, appending one NUL.
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.term);
        Outgoing::new(MessageType::MSG_IDENTIFY_TERM, payload)
    }

    /// Decodes `MSG_IDENTIFY_TERM`, requiring a non-empty, NUL-terminated payload.
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            term: c_string(payload)?,
        })
    }
}

/// `MSG_IDENTIFY_TTYNAME`: the client's terminal device name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyTtyName<'a> {
    /// The `MSG_IDENTIFY_TTYNAME` device name, without its trailing NUL.
    pub name: &'a [u8],
}

impl<'a> IdentifyTtyName<'a> {
    /// Encodes `MSG_IDENTIFY_TTYNAME`, appending one NUL.
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.name);
        Outgoing::new(MessageType::MSG_IDENTIFY_TTYNAME, payload)
    }

    /// Decodes `MSG_IDENTIFY_TTYNAME`, requiring a non-empty, NUL-terminated payload.
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            name: c_string(payload)?,
        })
    }
}

/// `MSG_IDENTIFY_STDIN`: an empty payload accompanying the client's standard input descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyStdin;

impl IdentifyStdin {
    /// Encodes the empty `MSG_IDENTIFY_STDIN` payload; the transport carries its descriptor separately.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_IDENTIFY_STDIN, Vec::new())
    }

    /// Decodes `MSG_IDENTIFY_STDIN`, requiring an empty payload.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_IDENTIFY_ENVIRON`: one entry of the client's environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyEnviron<'a> {
    /// The `MSG_IDENTIFY_ENVIRON` entry, without its trailing NUL.
    pub entry: &'a [u8],
}

impl<'a> IdentifyEnviron<'a> {
    /// Encodes `MSG_IDENTIFY_ENVIRON`, appending one NUL.
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.entry);
        Outgoing::new(MessageType::MSG_IDENTIFY_ENVIRON, payload)
    }

    /// Decodes `MSG_IDENTIFY_ENVIRON`, requiring a non-empty, NUL-terminated payload.
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            entry: c_string(payload)?,
        })
    }

    /// Whether `MSG_IDENTIFY_ENVIRON` fits one frame including its NUL, without allocating.
    pub fn fits(&self) -> bool {
        let payload_len = self
            .entry
            .len()
            + 1;
        payload_len <= MAX_PAYLOAD_LEN
    }
}

/// `MSG_IDENTIFY_DONE`: the end of identification, with no receive-side payload validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyDone;

impl IdentifyDone {
    /// Encodes the empty `MSG_IDENTIFY_DONE` payload.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_IDENTIFY_DONE, Vec::new())
    }
}

/// `MSG_IDENTIFY_CLIENTPID`: the client's process ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyClientPid {
    /// The `MSG_IDENTIFY_CLIENTPID` process ID.
    pub pid: i32,
}

impl IdentifyClientPid {
    /// Encodes `MSG_IDENTIFY_CLIENTPID` as four native-endian bytes.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(
            MessageType::MSG_IDENTIFY_CLIENTPID,
            self.pid
                .to_ne_bytes()
                .to_vec(),
        )
    }

    /// Decodes `MSG_IDENTIFY_CLIENTPID`, requiring exactly four native-endian bytes.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            pid: i32::from_ne_bytes(exact::<4>(payload)?),
        })
    }
}

/// `MSG_IDENTIFY_CWD`: the client's working directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyCwd<'a> {
    /// The `MSG_IDENTIFY_CWD` path, without its trailing NUL.
    pub cwd: &'a [u8],
}

impl<'a> IdentifyCwd<'a> {
    /// Encodes `MSG_IDENTIFY_CWD`, appending one NUL.
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.cwd);
        Outgoing::new(MessageType::MSG_IDENTIFY_CWD, payload)
    }

    /// Decodes `MSG_IDENTIFY_CWD`, requiring a non-empty, NUL-terminated payload.
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            cwd: c_string(payload)?,
        })
    }
}

/// `MSG_IDENTIFY_FEATURES`: the client's terminal feature bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyFeatures {
    /// The `MSG_IDENTIFY_FEATURES` terminal feature bits.
    pub features: i32,
}

impl IdentifyFeatures {
    /// Encodes `MSG_IDENTIFY_FEATURES` as four native-endian bytes.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(
            MessageType::MSG_IDENTIFY_FEATURES,
            self.features
                .to_ne_bytes()
                .to_vec(),
        )
    }

    /// Decodes `MSG_IDENTIFY_FEATURES`, requiring exactly four native-endian bytes.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            features: i32::from_ne_bytes(exact::<4>(payload)?),
        })
    }
}

/// `MSG_IDENTIFY_STDOUT`: an empty payload accompanying the client's standard output descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyStdout;

impl IdentifyStdout {
    /// Encodes the empty `MSG_IDENTIFY_STDOUT` payload; the transport carries its descriptor separately.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_IDENTIFY_STDOUT, Vec::new())
    }

    /// Decodes `MSG_IDENTIFY_STDOUT`, requiring an empty payload.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_IDENTIFY_LONGFLAGS`: 64-bit client flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyLongFlags {
    /// The `MSG_IDENTIFY_LONGFLAGS` client flag bits.
    pub flags: u64,
}

impl IdentifyLongFlags {
    /// Encodes `MSG_IDENTIFY_LONGFLAGS` as eight native-endian bytes.
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(
            MessageType::MSG_IDENTIFY_LONGFLAGS,
            self.flags
                .to_ne_bytes()
                .to_vec(),
        )
    }

    /// Decodes `MSG_IDENTIFY_LONGFLAGS`, requiring exactly eight native-endian bytes.
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            flags: u64::from_ne_bytes(exact::<8>(payload)?),
        })
    }
}

/// `MSG_IDENTIFY_TERMINFO`: one terminal capability read by the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentifyTermInfo<'a> {
    /// The `MSG_IDENTIFY_TERMINFO` capability, without its trailing NUL.
    pub capability: &'a [u8],
}

impl<'a> IdentifyTermInfo<'a> {
    /// Encodes `MSG_IDENTIFY_TERMINFO`, appending one NUL.
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.capability);
        Outgoing::new(MessageType::MSG_IDENTIFY_TERMINFO, payload)
    }

    /// Decodes `MSG_IDENTIFY_TERMINFO`, requiring a non-empty, NUL-terminated payload.
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            capability: c_string(payload)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `client.c:457-458` sends TERM including one trailing NUL.
    #[test]
    fn encode_term() {
        let message = IdentifyTerm {
            term: b"xterm",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 101);
        assert_eq!(message.payload(), b"xterm\0");
    }

    /// `client.c:461-462` sends the terminal device name including its NUL.
    #[test]
    fn encode_tty_name() {
        let message = IdentifyTtyName {
            name: b"/dev/pts/7",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 102);
        assert_eq!(message.payload(), b"/dev/pts/7\0");
    }

    /// `client.c:472` sends stdin's descriptor with no payload bytes.
    #[test]
    fn encode_stdin() {
        let message = IdentifyStdin.encode();
        assert_eq!(u32::from(message.message_type()), 104);
        assert_eq!(message.payload(), b"");
    }

    /// `client.c:481-484` sends raw environment bytes including one trailing NUL.
    #[test]
    fn encode_environ() {
        let message = IdentifyEnviron {
            entry: b"NAME=value-\xff",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 105);
        assert_eq!(message.payload(), b"NAME=value-\xff\0");
    }

    /// `client.c:487` ends identification with no payload bytes.
    #[test]
    fn encode_done() {
        let message = IdentifyDone.encode();
        assert_eq!(u32::from(message.message_type()), 106);
        assert_eq!(message.payload(), b"");
    }

    /// `client.c:477-478` sends the process ID in its native integer representation.
    #[test]
    fn encode_client_pid() {
        let message = IdentifyClientPid {
            pid: 0x0102_0304,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 107);
        assert_eq!(message.payload(), 0x0102_0304_i32.to_ne_bytes());
    }

    /// `client.c:463` sends the working directory including its NUL.
    #[test]
    fn encode_cwd() {
        let message = IdentifyCwd {
            cwd: b"/tmp/dir-\xff",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 108);
        assert_eq!(message.payload(), b"/tmp/dir-\xff\0");
    }

    /// `client.c:459` sends native-endian terminal feature bits.
    #[test]
    fn encode_features() {
        let message = IdentifyFeatures {
            features: -7,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 109);
        assert_eq!(message.payload(), (-7_i32).to_ne_bytes());
    }

    /// `client.c:475` sends stdout's descriptor with no payload bytes.
    #[test]
    fn encode_stdout() {
        let message = IdentifyStdout.encode();
        assert_eq!(u32::from(message.message_type()), 110);
        assert_eq!(message.payload(), b"");
    }

    /// `client.c:453-455` sends the full native-endian 64-bit client flags.
    #[test]
    fn encode_long_flags() {
        let message = IdentifyLongFlags {
            flags: 0x0102_0304_0506_0708,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 111);
        assert_eq!(message.payload(), 0x0102_0304_0506_0708_u64.to_ne_bytes());
    }

    /// `client.c:465-467` sends each terminal capability including its NUL.
    #[test]
    fn encode_term_info() {
        let message = IdentifyTermInfo {
            capability: b"clear=\x1b[H\x1b[2J",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 112);
        assert_eq!(message.payload(), b"clear=\x1b[H\x1b[2J\0");
    }

    /// `server-client.c:2805-2808,2813-2816,2878-2881` requires exactly four bytes for each integer.
    #[test]
    fn decode_i32_fields_requires_exact_width_and_uses_native_endian() {
        for payload in [&b""[..], &[0; 3][..], &[0; 5][..]] {
            assert_eq!(IdentifyFlags::decode(payload), Err(PayloadError::Size));
            assert_eq!(IdentifyClientPid::decode(payload), Err(PayloadError::Size));
            assert_eq!(IdentifyFeatures::decode(payload), Err(PayloadError::Size));
        }
        let payload = (-0x0102_0304_i32).to_ne_bytes();
        assert_eq!(
            IdentifyFlags::decode(&payload),
            Ok(IdentifyFlags {
                flags: -0x0102_0304
            })
        );
        assert_eq!(
            IdentifyClientPid::decode(&payload),
            Ok(IdentifyClientPid {
                pid: -0x0102_0304
            })
        );
        assert_eq!(
            IdentifyFeatures::decode(&payload),
            Ok(IdentifyFeatures {
                features: -0x0102_0304
            })
        );
    }

    /// `server-client.c:2820-2823` requires exactly eight bytes for long flags.
    #[test]
    fn decode_long_flags_requires_exact_width_and_uses_native_endian() {
        for payload in [&b""[..], &[0; 7][..], &[0; 9][..]] {
            assert_eq!(IdentifyLongFlags::decode(payload), Err(PayloadError::Size));
        }
        let payload = 0x8102_0304_0506_0708_u64.to_ne_bytes();
        assert_eq!(
            IdentifyLongFlags::decode(&payload),
            Ok(IdentifyLongFlags {
                flags: 0x8102_0304_0506_0708
            })
        );
    }

    /// `server-client.c:2829,2835,2843,2849,2872` rejects empty or non-NUL-terminated string payloads.
    #[test]
    fn decode_strings_requires_a_final_nul() {
        for payload in [&b""[..], &b"abc"[..], &b"a\0tail"[..]] {
            assert_eq!(IdentifyTerm::decode(payload), Err(PayloadError::String));
            assert_eq!(IdentifyTtyName::decode(payload), Err(PayloadError::String));
            assert_eq!(IdentifyEnviron::decode(payload), Err(PayloadError::String));
            assert_eq!(IdentifyCwd::decode(payload), Err(PayloadError::String));
            assert_eq!(IdentifyTermInfo::decode(payload), Err(PayloadError::String));
        }
    }

    /// `server-client.c:2831,2839,2845,2852,2875` consumes bytes only through the first NUL, not UTF-8.
    #[test]
    fn decode_strings_borrows_raw_bytes_before_the_first_nul() {
        for (payload, value) in
            [(&b"a\0"[..], &b"a"[..]), (&b"term-\xff\0tail\0"[..], &b"term-\xff"[..]), (&b"\0"[..], &b""[..])]
        {
            assert_eq!(
                IdentifyTerm::decode(payload),
                Ok(IdentifyTerm {
                    term: value
                })
            );
            assert_eq!(
                IdentifyTtyName::decode(payload),
                Ok(IdentifyTtyName {
                    name: value
                })
            );
            assert_eq!(
                IdentifyEnviron::decode(payload),
                Ok(IdentifyEnviron {
                    entry: value
                })
            );
            assert_eq!(
                IdentifyCwd::decode(payload),
                Ok(IdentifyCwd {
                    cwd: value
                })
            );
            assert_eq!(
                IdentifyTermInfo::decode(payload),
                Ok(IdentifyTermInfo {
                    capability: value
                })
            );
        }
    }

    /// `server-client.c:2860-2861,2866-2867` requires empty stdin and stdout payloads.
    #[test]
    fn decode_descriptors_requires_empty_payloads() {
        assert_eq!(IdentifyStdin::decode(b""), Ok(IdentifyStdin));
        assert_eq!(IdentifyStdout::decode(b""), Ok(IdentifyStdout));
        assert_eq!(IdentifyStdin::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(IdentifyStdout::decode(b"\0"), Err(PayloadError::Size));
    }

    /// `client.c:481-483` includes the trailing NUL in the inclusive imsg payload bound.
    #[test]
    fn environ_fits_includes_its_terminator() {
        assert!(
            IdentifyEnviron {
                entry: &vec![b'x'; MAX_PAYLOAD_LEN - 1]
            }
            .fits()
        );
        assert!(
            !IdentifyEnviron {
                entry: &vec![b'x'; MAX_PAYLOAD_LEN]
            }
            .fits()
        );
    }
}
