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

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use crate::ipc::owned::{PeerMessage, PeerMessageHeader};
use crate::runtime::witness::{Descriptor, Payload};

pub(crate) const WIRE_HEADER_LEN: usize = 4 * size_of::<u32>();
pub(crate) const MAX_IMSGSIZE: ::core::ffi::c_int = 16_384;
pub(crate) const IMSG_FD_MARK: u32 = 0x80000000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CodecConfigurationError {
    InvalidMaximumFrameLength,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DecodeErrorKind {
    MalformedLength,
    StorageUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DecodeError {
    kind: DecodeErrorKind,
    consumed: usize,
}

impl DecodeError {
    pub(crate) const fn kind(self) -> DecodeErrorKind {
        self.kind
    }

    pub(crate) const fn consumed(self) -> usize {
        self.consumed
    }
}

#[derive(Debug)]
pub(crate) struct DecodeProgress {
    consumed: usize,
    message: Option<PeerMessage>,
}

impl DecodeProgress {
    pub(crate) const fn consumed(&self) -> usize {
        self.consumed
    }

    pub(crate) fn into_message(self) -> Option<PeerMessage> {
        self.message
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EncodeErrorKind {
    FrameTooLarge,
    StorageUnavailable,
}

#[derive(Debug)]
pub(crate) struct EncodeError {
    kind: EncodeErrorKind,
    message: PeerMessage,
}

impl EncodeError {
    pub(crate) const fn kind(&self) -> EncodeErrorKind {
        self.kind
    }

    pub(crate) fn into_message(self) -> PeerMessage {
        self.message
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FrameProgressError;

/// One message serialized for the wire, owned by its peer's write queue alone.
///
/// Encoding consumes the message the role queued, so from here on nothing the
/// census can walk to describes these bytes; the witness reports the unwritten
/// tail over the whole frame allocation, which a partial write shortens without
/// giving any of the allocation back.
#[derive(Debug)]
pub(crate) struct EncodedPeerFrame {
    bytes: Vec<u8>,
    written: usize,
    descriptor: Option<Descriptor<OwnedFd>>,
    witness: Payload,
}

impl EncodedPeerFrame {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn remaining_bytes(&self) -> &[u8] {
        &self.bytes[self.written..]
    }

    pub(crate) fn descriptor_for_next_write(&self) -> Option<BorrowedFd<'_>> {
        self.descriptor
            .as_ref()
            .map(|descriptor| descriptor.as_fd())
    }

    pub(crate) fn advance(&mut self, written: usize) -> Result<(), FrameProgressError> {
        if written > self.remaining_bytes().len() {
            return Err(FrameProgressError);
        }
        if written != 0 {
            // The first byte that reaches the peer carries the descriptor with
            // it, and the kernel gave the peer its own copy. Dropping ours here
            // is therefore a real close, not a handover, which is exactly what
            // the census should see.
            self.descriptor = None;
        }
        self.written += written;
        self.witness
            .reshape(self.remaining_bytes().len(), self.bytes.capacity());
        Ok(())
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.written == self.bytes.len()
    }

    pub(crate) fn into_parts(self) -> (Vec<u8>, usize, Option<Descriptor<OwnedFd>>) {
        (self.bytes, self.written, self.descriptor)
    }
}

#[derive(Debug)]
pub(crate) struct ReceivedDescriptors {
    descriptor: Option<Descriptor<OwnedFd>>,
    truncated: bool,
}

impl ReceivedDescriptors {
    /// Keep the one descriptor a frame can bind and close the rest, which is
    /// the existing wire behavior. The surplus descriptors are dropped as
    /// carriers, so each one is counted from the moment the role acquired it
    /// until this close, instead of disappearing untracked.
    pub(crate) fn new(
        descriptors: impl IntoIterator<Item = Descriptor<OwnedFd>>,
        truncated: bool,
    ) -> Self {
        let mut descriptors = descriptors.into_iter();
        let descriptor = descriptors.next();
        drop(descriptors);
        Self {
            descriptor,
            truncated,
        }
    }

    pub(crate) const fn was_truncated(&self) -> bool {
        self.truncated
    }

    pub(crate) fn has_descriptor(&self) -> bool {
        self.descriptor.is_some()
    }

    fn take(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.descriptor.take()
    }
}

/// A frame body the codec is still assembling out of successive reads.
///
/// The allocation is reserved in full when the header arrives, so the witness
/// reports a payload that grows towards a storage size that does not move.
#[derive(Debug)]
struct PartialBody {
    header: PeerMessageHeader,
    bytes: Vec<u8>,
    expected_len: usize,
    descriptor: Option<Descriptor<OwnedFd>>,
    witness: Payload,
}

#[derive(Debug)]
pub(crate) struct PeerMessageCodec {
    max_frame_len: u32,
    header: [u8; WIRE_HEADER_LEN],
    header_len: usize,
    body: Option<PartialBody>,
}

impl Default for PeerMessageCodec {
    fn default() -> Self {
        Self::with_max_frame_len(MAX_IMSGSIZE as u32)
            .expect("MAX_IMSGSIZE must be a valid imsg frame length")
    }
}

impl PeerMessageCodec {
    pub(crate) fn with_max_frame_len(max_frame_len: u32) -> Result<Self, CodecConfigurationError> {
        if max_frame_len < WIRE_HEADER_LEN as u32 || max_frame_len & IMSG_FD_MARK != 0 {
            return Err(CodecConfigurationError::InvalidMaximumFrameLength);
        }
        Ok(Self {
            max_frame_len,
            header: [0; WIRE_HEADER_LEN],
            header_len: 0,
            body: None,
        })
    }

    pub(crate) fn encode(&self, message: PeerMessage) -> Result<EncodedPeerFrame, EncodeError> {
        self.encode_with(message, |bytes, required| {
            bytes.try_reserve_exact(required).map_err(|_| ())
        })
    }

    fn encode_with(
        &self,
        message: PeerMessage,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), ()>,
    ) -> Result<EncodedPeerFrame, EncodeError> {
        let (header, payload, descriptor) = message.into_parts();
        let Some(frame_len) = WIRE_HEADER_LEN.checked_add(payload.len()) else {
            return Err(EncodeError {
                kind: EncodeErrorKind::FrameTooLarge,
                message: PeerMessage::from_parts(header, payload, descriptor),
            });
        };
        if frame_len > self.max_frame_len as usize {
            return Err(EncodeError {
                kind: EncodeErrorKind::FrameTooLarge,
                message: PeerMessage::from_parts(header, payload, descriptor),
            });
        }

        let mut bytes = Vec::new();
        if reserve(&mut bytes, frame_len).is_err() {
            return Err(EncodeError {
                kind: EncodeErrorKind::StorageUnavailable,
                message: PeerMessage::from_parts(header, payload, descriptor),
            });
        }

        let mut encoded_len = frame_len as u32;
        if descriptor.is_some() {
            encoded_len |= IMSG_FD_MARK;
        }
        append_host_u32(&mut bytes, header.message_type);
        append_host_u32(&mut bytes, encoded_len);
        append_host_u32(&mut bytes, header.peer_id);
        append_host_u32(&mut bytes, header.process_id);
        bytes.extend_from_slice(&payload);

        Ok(EncodedPeerFrame {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
            written: 0,
            descriptor,
        })
    }

    pub(crate) fn decode(
        &mut self,
        source: &[u8],
        descriptors: &mut ReceivedDescriptors,
    ) -> Result<DecodeProgress, DecodeError> {
        self.decode_with(source, descriptors, |bytes, required| {
            bytes.try_reserve_exact(required).map_err(|_| ())
        })
    }

    fn decode_with(
        &mut self,
        source: &[u8],
        descriptors: &mut ReceivedDescriptors,
        mut reserve: impl FnMut(&mut Vec<u8>, usize) -> Result<(), ()>,
    ) -> Result<DecodeProgress, DecodeError> {
        let mut consumed = 0;

        loop {
            if let Some(body) = self.body.as_mut() {
                let remaining = body.expected_len - body.bytes.len();
                let copied = remaining.min(source.len() - consumed);
                body.bytes
                    .extend_from_slice(&source[consumed..consumed + copied]);
                body.witness
                    .reshape(body.bytes.len(), body.bytes.capacity());
                consumed += copied;

                if body.bytes.len() != body.expected_len {
                    return Ok(DecodeProgress {
                        consumed,
                        message: None,
                    });
                }

                // The assembled bytes leave with the message, so the body's own
                // witness is released here rather than following them.
                let body = self.body.take().expect("complete body must be present");
                self.header_len = 0;
                return Ok(DecodeProgress {
                    consumed,
                    message: Some(PeerMessage::from_parts(
                        body.header,
                        body.bytes,
                        body.descriptor,
                    )),
                });
            }

            let copied = (WIRE_HEADER_LEN - self.header_len).min(source.len() - consumed);
            self.header[self.header_len..self.header_len + copied]
                .copy_from_slice(&source[consumed..consumed + copied]);
            self.header_len += copied;
            consumed += copied;

            if self.header_len != WIRE_HEADER_LEN {
                return Ok(DecodeProgress {
                    consumed,
                    message: None,
                });
            }

            let wire_len = read_host_u32(&self.header[4..8]);
            let frame_len = wire_len & !IMSG_FD_MARK;
            if frame_len < WIRE_HEADER_LEN as u32 || frame_len > self.max_frame_len {
                self.header_len = 0;
                return Err(DecodeError {
                    kind: DecodeErrorKind::MalformedLength,
                    consumed,
                });
            }

            let header = PeerMessageHeader {
                message_type: read_host_u32(&self.header[0..4]),
                encoded_len: frame_len,
                peer_id: read_host_u32(&self.header[8..12]),
                process_id: read_host_u32(&self.header[12..16]),
            };
            let body_len = frame_len as usize - WIRE_HEADER_LEN;
            let mut bytes = Vec::new();
            if reserve(&mut bytes, body_len).is_err() {
                self.header_len = 0;
                return Err(DecodeError {
                    kind: DecodeErrorKind::StorageUnavailable,
                    consumed,
                });
            }
            let descriptor = if wire_len & IMSG_FD_MARK != 0 {
                descriptors.take()
            } else {
                None
            };

            if body_len == 0 {
                self.header_len = 0;
                return Ok(DecodeProgress {
                    consumed,
                    message: Some(PeerMessage::from_parts(header, bytes, descriptor)),
                });
            }
            self.body = Some(PartialBody {
                witness: Payload::hold(bytes.len(), bytes.capacity()),
                header,
                bytes,
                expected_len: body_len,
                descriptor,
            });
        }
    }

    #[cfg(test)]
    pub(super) fn encode_with_reserve(
        &self,
        message: PeerMessage,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), ()>,
    ) -> Result<EncodedPeerFrame, EncodeError> {
        self.encode_with(message, reserve)
    }

    #[cfg(test)]
    pub(super) fn decode_with_reserve(
        &mut self,
        source: &[u8],
        descriptors: &mut ReceivedDescriptors,
        reserve: impl FnMut(&mut Vec<u8>, usize) -> Result<(), ()>,
    ) -> Result<DecodeProgress, DecodeError> {
        self.decode_with(source, descriptors, reserve)
    }
}

fn append_host_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_ne_bytes());
}

fn read_host_u32(bytes: &[u8]) -> u32 {
    u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}
