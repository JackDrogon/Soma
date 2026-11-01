/*
 * Copyright (c) 2023 Claudio Jeker <claudio@openbsd.org>
 * Copyright (c) 2006, 2007 Pierre-Yves Ritschard <pyr@openbsd.org>
 * Copyright (c) 2006, 2007, 2008 Reyk Floeter <reyk@openbsd.org>
 * Copyright (c) 2003, 2004 Henning Brauer <henning@openbsd.org>
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
 * ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 */
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use soma_runtime::witness::descriptor::Descriptor;
use soma_runtime::witness::payload::Payload;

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

/// A write count beyond the encoded frame's remaining bytes; the frame is left unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FrameProgressError;

impl EncodedPeerFrame {
    /// Takes the encoded bytes, progress and witnessed resources in field order.
    pub(crate) fn new(
        bytes: Vec<u8>,
        written: usize,
        descriptor: Option<Descriptor<OwnedFd>>,
        witness: Payload,
    ) -> Self {
        Self {
            bytes,
            written,
            descriptor,
            witness,
        }
    }

    /// Borrows the unwritten wire suffix; empty means the frame may leave the write queue.
    pub(crate) fn remaining_bytes(&self) -> &[u8] {
        &self.bytes[self.written..]
    }

    /// Borrows the descriptor until the first nonzero write closes the sender's copy.
    pub(crate) fn descriptor_for_next_write(&self) -> Option<BorrowedFd<'_>> {
        self.descriptor
            .as_ref()
            .map(|descriptor| descriptor.as_fd())
    }

    /// Accounts for a completed write, closing the descriptor on the first nonzero progress.
    /// Port of the frame accounting in `msgbuf_write()` and `msgbuf_drain()`.
    /// Excess progress is rejected before mutation; valid progress shortens witnessed bytes, not storage.
    pub(crate) fn advance(&mut self, written: usize) -> Result<(), FrameProgressError> {
        if written
            > self
                .remaining_bytes()
                .len()
        {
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
            .reshape(
                self.remaining_bytes()
                    .len(),
                self.bytes
                    .capacity(),
            );
        Ok(())
    }

    /// Whether all frame bytes were written; allocation accounting lasts until the frame is dropped.
    pub(crate) fn is_complete(&self) -> bool {
        self.written
            == self
                .bytes
                .len()
    }
}
