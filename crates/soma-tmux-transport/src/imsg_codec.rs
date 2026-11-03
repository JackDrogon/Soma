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

use std::io;

use bytes::{BufMut, BytesMut};
use soma_tmux_ipc::frame::{FrameHeader, MAX_IMSGSIZE, WIRE_HEADER_LEN};
use tokio_util::codec::Decoder;

use crate::peer_message::PeerMessage;

/// tmux imsg framing (upstream `imsg_parse_hdr()` with `ibuf_read_process()`, and `imsg_compose()`).
///
/// Decoding works on a peer socket's retained input, one whole frame at a time; a passed descriptor travels beside
/// the bytes and is paired with the frame by the socket (see [`DescriptorFrame`]).
///
/// [`DescriptorFrame`]: soma_resource::port::DescriptorFrame
#[derive(Debug, Default)]
pub(crate) struct ImsgCodec;

impl ImsgCodec {
    /// Appends one frame in host byte order; `descriptor` marks that a descriptor travels with its first byte.
    pub(crate) fn encode(header: FrameHeader, payload: &[u8], descriptor: bool, dst: &mut BytesMut) {
        dst.reserve(WIRE_HEADER_LEN + payload.len());
        dst.put_slice(&header.encode(payload.len(), descriptor));
        dst.put_slice(payload);
    }
}

impl Decoder for ImsgCodec {
    type Item = PeerMessage;
    type Error = io::Error;

    /// Takes one complete frame; a partial frame stays in `src`, with room reserved for the rest.
    fn decode(&mut self, src: &mut BytesMut) -> io::Result<Option<PeerMessage>> {
        let Some(header) = src
            .first_chunk::<WIRE_HEADER_LEN>()
            .copied()
        else {
            return Ok(None);
        };
        let (header, descriptor) = FrameHeader::decode(header, MAX_IMSGSIZE as u32)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "malformed peer frame"))?;
        let frame_len = header.encoded_len as usize;
        if src.len() < frame_len {
            src.reserve(frame_len - src.len());
            return Ok(None);
        }
        let frame = src.split_to(frame_len);
        Ok(Some(PeerMessage::received(header, &frame[WIRE_HEADER_LEN..], descriptor)))
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use bytes::BytesMut;
    use soma_tmux_ipc::frame::{FrameHeader, IMSG_FD_MARK, MAX_IMSGSIZE, WIRE_HEADER_LEN};
    use tokio_util::codec::Decoder;

    use super::ImsgCodec;

    fn header() -> FrameHeader {
        FrameHeader {
            message_type: 0x0102_0304,
            encoded_len: 0,
            peer_id: 0x1122_3308,
            process_id: 0xa1b2_c3d4,
        }
    }

    fn wire_header(message_type: u32, wire_len: u32, peer_id: u32, process_id: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&message_type.to_ne_bytes());
        bytes.extend_from_slice(&wire_len.to_ne_bytes());
        bytes.extend_from_slice(&peer_id.to_ne_bytes());
        bytes.extend_from_slice(&process_id.to_ne_bytes());
        bytes
    }

    #[test]
    fn encode_writes_the_baseline_wire_layout_with_the_descriptor_mark() {
        const { assert!(cfg!(target_endian = "little"), "the fixed baseline is little-endian") };
        let mut wire = BytesMut::new();
        ImsgCodec::encode(header(), b"ab", true, &mut wire);
        let mut expected =
            wire_header(0x0102_0304, (WIRE_HEADER_LEN as u32 + 2) | IMSG_FD_MARK, 0x1122_3308, 0xa1b2_c3d4);
        expected.extend_from_slice(b"ab");
        assert_eq!(&wire[..], &expected[..]);
    }

    #[test]
    fn decode_waits_for_a_whole_frame_at_every_split_point() {
        let mut wire = BytesMut::new();
        ImsgCodec::encode(header(), b"payload", false, &mut wire);
        ImsgCodec::encode(header(), b"", true, &mut wire);
        for split in 0..wire.len() {
            let mut src = BytesMut::from(&wire[..split]);
            let mut decoded = Vec::new();
            while let Some(frame) = ImsgCodec
                .decode(&mut src)
                .unwrap()
            {
                decoded.push(frame);
            }
            src.extend_from_slice(&wire[split..]);
            while let Some(frame) = ImsgCodec
                .decode(&mut src)
                .unwrap()
            {
                decoded.push(frame);
            }
            assert!(src.is_empty(), "split {split} left bytes behind");
            let payloads: Vec<&[u8]> = decoded
                .iter()
                .map(|frame| frame.payload())
                .collect();
            assert_eq!(payloads, [&b"payload"[..], b""], "split {split}");
            assert_eq!(
                decoded[1]
                    .header()
                    .peer_id,
                0x1122_3308
            );
        }
    }

    #[test]
    fn decode_rejects_lengths_outside_the_imsg_bounds() {
        for wire_len in [WIRE_HEADER_LEN as u32 - 1, MAX_IMSGSIZE as u32 + 1] {
            let mut src = BytesMut::from(&wire_header(1, wire_len, 8, 0)[..]);
            let error = ImsgCodec
                .decode(&mut src)
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
        let mut src = BytesMut::from(&wire_header(1, MAX_IMSGSIZE as u32, 8, 0)[..]);
        assert!(
            ImsgCodec
                .decode(&mut src)
                .unwrap()
                .is_none(),
            "a maximal frame is valid and waits for its body"
        );
    }
}
