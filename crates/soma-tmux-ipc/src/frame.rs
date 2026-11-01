/*****************************************************************************
 * Copyright (c) 2023 Claudio Jeker <claudio@openbsd.org>
 * Copyright (c) 2006, 2007 Pierre-Yves Ritschard <pyr@openbsd.org>
 * Copyright (c) 2006, 2007, 2008 Reyk Floeter <reyk@openbsd.org>
 * Copyright (c) 2003, 2004 Henning Brauer <henning@openbsd.org>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
 * ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

//! The imsg frame header layout and its size limits.

use std::{error, fmt};

use crate::message_type::{MessageType, PROTOCOL_VERSION};

/// Bytes in the fixed frame header: message type, length, peer ID and process ID, each a native-endian `u32`.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};
/// use soma_tmux_ipc::message_type::MessageType;
///
/// assert_eq!(WIRE_HEADER_LEN, 16);
/// assert_eq!(
///     FrameHeader::outgoing(MessageType::MSG_READY, 0)
///         .encode(0, false)
///         .len(),
///     WIRE_HEADER_LEN
/// );
/// ```
pub const WIRE_HEADER_LEN: usize = 4 * size_of::<u32>();
/// Largest frame, header included, that upstream imsg accepts.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::{MAX_IMSGSIZE, MAX_PAYLOAD_LEN, WIRE_HEADER_LEN};
///
/// assert_eq!(MAX_IMSGSIZE as usize, WIRE_HEADER_LEN + MAX_PAYLOAD_LEN);
/// ```
pub const MAX_IMSGSIZE: i32 = 16_384;
/// High bit of the imsg length field, reserved for an attached descriptor rather than frame size.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::{FrameHeader, IMSG_FD_MARK};
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let with_fd = FrameHeader::outgoing(MessageType::MSG_IDENTIFY_STDOUT, 0).encode(0, true);
/// let without_fd = FrameHeader::outgoing(MessageType::MSG_IDENTIFY_STDOUT, 0).encode(0, false);
/// let length = |bytes: [u8; 16]| {
///     u32::from_ne_bytes(
///         bytes[4..8]
///             .try_into()
///             .unwrap(),
///     )
/// };
/// assert_eq!(length(with_fd) ^ length(without_fd), IMSG_FD_MARK);
/// ```
pub const IMSG_FD_MARK: u32 = 0x80000000;

/// Largest payload of one frame: upstream imsg_compose rejects a larger one.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::MAX_PAYLOAD_LEN;
///
/// assert_eq!(MAX_PAYLOAD_LEN, 16_368);
/// ```
pub const MAX_PAYLOAD_LEN: usize = MAX_IMSGSIZE as usize - WIRE_HEADER_LEN;

/// Fields of `struct imsg_hdr`; a header alone does not own or validate its payload.
///
/// # Examples
///
/// A header survives an encode/decode round trip, with `encoded_len` filled in from the payload length:
///
/// ```
/// use soma_tmux_ipc::frame::{FrameHeader, MAX_IMSGSIZE, WIRE_HEADER_LEN};
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let header = FrameHeader::outgoing(MessageType::MSG_READY, 42);
/// let bytes = header.encode(3, false);
///
/// let (decoded, descriptor) = FrameHeader::decode(bytes, MAX_IMSGSIZE as u32).unwrap();
/// assert_eq!(decoded.message_type, u32::from(MessageType::MSG_READY));
/// assert_eq!(decoded.encoded_len, (WIRE_HEADER_LEN + 3) as u32);
/// assert_eq!(decoded.process_id, 42);
/// assert!(!descriptor);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    /// The wire number of the message type, including unrecognized numbers on receipt.
    pub message_type: u32,
    /// Total frame length without the descriptor marker; recomputed when encoding.
    pub encoded_len: u32,
    /// Sender's peer ID, whose low byte carries the protocol version.
    pub peer_id: u32,
    /// Sender's process ID.
    pub process_id: u32,
}

impl FrameHeader {
    /// Creates an outgoing header carrying `PROTOCOL_VERSION`; `encode` computes its length later.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::FrameHeader;
    /// use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
    ///
    /// let header = FrameHeader::outgoing(MessageType::MSG_EXITING, 7);
    /// assert_eq!(header.message_type, 205);
    /// assert_eq!(header.encoded_len, 0);
    /// assert_eq!(header.version(), PROTOCOL_VERSION);
    /// ```
    pub fn outgoing(message_type: MessageType, process_id: u32) -> Self {
        Self {
            message_type: u32::from(message_type),
            encoded_len: 0,
            peer_id: PROTOCOL_VERSION,
            process_id,
        }
    }

    /// The sender's protocol version, restricted to the low peer-ID byte as in upstream `peerid & 0xff`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::FrameHeader;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let header = FrameHeader {
    ///     peer_id: 0x1208,
    ///     ..FrameHeader::outgoing(MessageType::MSG_READY, 0)
    /// };
    /// assert_eq!(header.version(), 8);
    /// ```
    pub fn version(self) -> u32 {
        self.peer_id & 0xff
    }

    /// Accepts version responses or a matching low peer-ID byte, as in upstream `peer_check_version()`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::FrameHeader;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let from_version_7 = |message_type| FrameHeader {
    ///     peer_id: 7,
    ///     ..FrameHeader::outgoing(message_type, 0)
    /// };
    /// assert!(!from_version_7(MessageType::MSG_READY).version_accepted());
    /// // A version reply is always read, whatever version the peer speaks.
    /// assert!(from_version_7(MessageType::MSG_VERSION).version_accepted());
    /// ```
    pub fn version_accepted(self) -> bool {
        self.message_type == u32::from(MessageType::MSG_VERSION) || self.version() == PROTOCOL_VERSION
    }

    /// Encodes native-endian fields, ignoring `self.encoded_len` and marking an attached descriptor.
    /// The written length includes the header; callers enforce their frame bound first.
    ///
    /// # Panics
    /// Panics if the total length cannot fit below the descriptor marker.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::{FrameHeader, IMSG_FD_MARK};
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let header = FrameHeader::outgoing(MessageType::MSG_IDENTIFY_STDIN, 1);
    /// let bytes = header.encode(0, true);
    /// let wire_len = u32::from_ne_bytes(
    ///     bytes[4..8]
    ///         .try_into()
    ///         .unwrap(),
    /// );
    /// assert_eq!(wire_len, 16 | IMSG_FD_MARK);
    /// ```
    pub fn encode(self, payload_len: usize, descriptor: bool) -> [u8; WIRE_HEADER_LEN] {
        let frame_len = WIRE_HEADER_LEN
            .checked_add(payload_len)
            .expect("frame length overflow");
        assert!(frame_len < IMSG_FD_MARK as usize, "frame length overlaps descriptor marker");
        let mut encoded_len = frame_len as u32;
        if descriptor {
            encoded_len |= IMSG_FD_MARK;
        }

        let mut bytes = [0; WIRE_HEADER_LEN];
        bytes[0..4].copy_from_slice(
            &self
                .message_type
                .to_ne_bytes(),
        );
        bytes[4..8].copy_from_slice(&encoded_len.to_ne_bytes());
        bytes[8..12].copy_from_slice(
            &self
                .peer_id
                .to_ne_bytes(),
        );
        bytes[12..16].copy_from_slice(
            &self
                .process_id
                .to_ne_bytes(),
        );
        bytes
    }

    /// Parses native-endian fields, clearing the descriptor marker from `encoded_len`.
    /// Returns the header and whether the descriptor marker was set.
    ///
    /// # Errors
    /// Returns `MalformedLength` unless the cleared length lies in `[WIRE_HEADER_LEN, max_frame_len]`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::{FrameHeader, MalformedLength};
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let bytes = FrameHeader::outgoing(MessageType::MSG_WRITE, 1).encode(48, true);
    /// let (header, descriptor) = FrameHeader::decode(bytes, 64).unwrap();
    /// assert_eq!(header.encoded_len, 64);
    /// assert!(descriptor);
    ///
    /// // The same frame is rejected under a smaller limit.
    /// assert_eq!(FrameHeader::decode(bytes, 63), Err(MalformedLength));
    /// ```
    pub fn decode(bytes: [u8; WIRE_HEADER_LEN], max_frame_len: u32) -> Result<(Self, bool), MalformedLength> {
        let (fields, _) = bytes.as_chunks::<4>();
        let wire_len = u32::from_ne_bytes(fields[1]);
        let encoded_len = wire_len & !IMSG_FD_MARK;
        if encoded_len < WIRE_HEADER_LEN as u32 || encoded_len > max_frame_len {
            return Err(MalformedLength);
        }
        let header = Self {
            message_type: u32::from_ne_bytes(fields[0]),
            encoded_len,
            peer_id: u32::from_ne_bytes(fields[2]),
            process_id: u32::from_ne_bytes(fields[3]),
        };
        Ok((header, wire_len & IMSG_FD_MARK != 0))
    }
}

/// The frame length was below the header size or above the limit.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::{FrameHeader, MalformedLength, WIRE_HEADER_LEN};
///
/// // A length field shorter than the header itself.
/// let mut bytes = [0; WIRE_HEADER_LEN];
/// bytes[4..8].copy_from_slice(&15_u32.to_ne_bytes());
/// let error = FrameHeader::decode(bytes, 64).unwrap_err();
/// assert_eq!(error, MalformedLength);
/// assert_eq!(error.to_string(), "malformed frame length");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MalformedLength;

impl fmt::Display for MalformedLength {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("malformed frame length")
    }
}

impl error::Error for MalformedLength {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent wire bytes keep the tests from comparing encode against itself.
    fn wire_header(wire_len: u32) -> [u8; WIRE_HEADER_LEN] {
        let mut bytes = [0; WIRE_HEADER_LEN];
        bytes[0..4].copy_from_slice(&207_u32.to_ne_bytes());
        bytes[4..8].copy_from_slice(&wire_len.to_ne_bytes());
        bytes[8..12].copy_from_slice(&0x1208_u32.to_ne_bytes());
        bytes[12..16].copy_from_slice(&0x1234_5678_u32.to_ne_bytes());
        bytes
    }

    /// Outgoing headers carry the fixed protocol version and defer their length to encoding.
    #[test]
    fn outgoing_header_sets_message_version_and_process() {
        assert_eq!(
            FrameHeader::outgoing(MessageType::MSG_READY, 42),
            FrameHeader {
                message_type: 207,
                encoded_len: 0,
                peer_id: PROTOCOL_VERSION,
                process_id: 42,
            }
        );
    }

    /// Both descriptor states preserve fields and replace a stale input length with header plus payload.
    #[test]
    fn encode_uses_native_fields_and_ignores_encoded_len() {
        let header = FrameHeader {
            message_type: 207,
            encoded_len: 0xfeed_beef,
            peer_id: 0x1208,
            process_id: 0x1234_5678,
        };
        assert_eq!(header.encode(4, false), wire_header(20));
        assert_eq!(header.encode(4, true), wire_header(20 | 0x8000_0000));
    }

    /// Decoding clears only the descriptor marker and accepts both inclusive length bounds.
    #[test]
    fn decode_preserves_fields_and_accepts_inclusive_bounds() {
        for length in [16, 20, 64] {
            for mark in [0, 0x8000_0000] {
                assert_eq!(
                    FrameHeader::decode(wire_header(length | mark), 64),
                    Ok((
                        FrameHeader {
                            message_type: 207,
                            encoded_len: length,
                            peer_id: 0x1208,
                            process_id: 0x1234_5678,
                        },
                        mark != 0,
                    ))
                );
            }
        }
    }

    /// Marked and unmarked frames obey the same lower and upper bounds.
    #[test]
    fn decode_rejects_lengths_outside_the_bounds() {
        for length in [WIRE_HEADER_LEN as u32 - 1, 65] {
            for mark in [0, 0x8000_0000] {
                assert_eq!(FrameHeader::decode(wire_header(length | mark), 64), Err(MalformedLength));
            }
        }
        assert_eq!(MalformedLength.to_string(), "malformed frame length");
    }

    /// The fixed frame and header sizes leave exactly 16,368 payload bytes.
    #[test]
    fn maximum_payload_matches_the_fixed_imsg_limit() {
        assert_eq!(MAX_PAYLOAD_LEN, 16_368);
    }

    /// Only the low peer-ID byte participates in the protocol version.
    #[test]
    fn version_uses_only_the_low_byte() {
        let header = FrameHeader {
            peer_id: 0x1208,
            ..FrameHeader::outgoing(MessageType::MSG_READY, 0)
        };
        assert_eq!(header.version(), 8);
    }

    /// Version responses bypass the version match; other messages must match the low byte.
    #[test]
    fn version_acceptance_exempts_only_version_messages() {
        for (message_type, peer_id, accepted) in [
            (MessageType::MSG_VERSION, 7, true),
            (MessageType::MSG_READY, PROTOCOL_VERSION, true),
            (MessageType::MSG_READY, 0x1208, true),
            (MessageType::MSG_READY, 7, false),
        ] {
            let header = FrameHeader {
                peer_id,
                ..FrameHeader::outgoing(message_type, 0)
            };
            assert_eq!(header.version_accepted(), accepted);
        }
    }
}
