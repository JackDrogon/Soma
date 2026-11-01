/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use std::io;

use soma_runtime::channel;
use soma_runtime::channel::queued::Queued;
use soma_runtime::flow::transit_bytes::TransitBytes;
use soma_runtime::flow::transport_progress::ChunkSequence;
use soma_runtime::flow::write_protocol::ResourceEpoch;

const TTY_EVENT_CAPACITY: usize = 64;
pub(crate) const TTY_OUTPUT_CAPACITY: usize = 32;

/// Why a native terminal transport stopped; I/O failures retain both kind and optional OS errno.
/// Passed to the client and translated into the resource flow's terminal write fence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TtyTerminalCause {
    /// Reading the terminal returned end of file.
    Eof,
    /// Cancellation was requested or the terminal output channel closed.
    Cancelled,
    /// I/O or event delivery failed, preserving the error kind and optional OS errno.
    Failed(io::ErrorKind, Option<i32>),
}

/// Epoch-tagged transport facts delivered to the role: owned input, physical-write ACK or termination.
/// Input carries its own transit witness; stale epochs can be rejected before applying client effects.
pub enum TtyDriverEvent {
    /// Transfers one owned batch of terminal input to the role.
    Input {
        /// Resource and epoch that produced the bytes, checked before applying client effects.
        source: ResourceEpoch,
        /// Owned by the event until the client feeds it into its own key
        /// buffer, which then reports the same bytes from there.
        bytes: TransitBytes,
    },
    /// Reports output physically written after authoritative progress was updated.
    Ack {
        /// Resource and epoch whose terminal descriptor accepted the output.
        source: ResourceEpoch,
        /// Number of bytes accepted by this write, not cumulative progress.
        bytes: usize,
    },
    /// Reports why this epoch's transport stopped before its task returns the write fence.
    Terminal {
        /// Resource and epoch whose transport is terminating.
        source: ResourceEpoch,
        /// Terminal read, cancellation or I/O outcome observed by the transport.
        cause: TtyTerminalCause,
    },
}

/// A TTY event's bytes are already witnessed by the transit buffer inside it,
/// so the channel adds nothing of its own.
impl Queued for TtyDriverEvent {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

/// Bounded transport-to-role sender; queued input retains its own payload witness.
pub type TtyEventSender = channel::sender::Sender<TtyDriverEvent>;
/// Role-owned receiver for ordered terminal input, write ACK and termination facts.
pub type TtyEventReceiver = channel::receiver::Receiver<TtyDriverEvent>;

/// Creates the bounded terminal event path; backpressure parks input in the transport until space is available.
pub fn tty_event_channel() -> (TtyEventSender, TtyEventReceiver) {
    channel::sender::bounded(TTY_EVENT_CAPACITY)
}

/// Owned terminal output associated with an already submitted authoritative progress sequence.
/// The sequence owns byte accounting; this allocation moves from backlog through channel to transport.
pub struct TtyOutputChunk {
    sequence: ChunkSequence,
    bytes: Vec<u8>,
}

impl TtyOutputChunk {
    /// Takes ownership of bytes already registered with the terminal's authoritative write progress.
    pub(crate) fn new(sequence: ChunkSequence, bytes: Vec<u8>) -> Self {
        Self {
            sequence,
            bytes,
        }
    }

    /// The progress record that owns this chunk's authoritative write cursor.
    pub(crate) fn sequence(&self) -> ChunkSequence {
        self.sequence
    }

    /// The owned output bytes, borrowed without copying their allocation.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns the byte allocation's capacity for transport storage accounting.
    pub(crate) fn bytes_capacity(&self) -> usize {
        self.bytes
            .capacity()
    }
}

/// A queued chunk's bytes are already counted by the owner: submitting it
/// registered them with the shared [`TransportProgress`], which keeps reporting
/// them until the descriptor really takes them. What no owner can see is the
/// buffer they are sitting in, so that is all the channel adds.
impl Queued for TtyOutputChunk {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (
            0,
            self.bytes
                .capacity(),
        )
    }
}

/// Client-side bounded sender transferring ownership of submitted terminal output chunks.
pub type TtyOutputSender = channel::sender::Sender<TtyOutputChunk>;
/// Transport-owned receiver whose unwritten chunks are retired when the transport is dropped.
pub(crate) type TtyOutputReceiver = channel::receiver::Receiver<TtyOutputChunk>;

/// Creates the bounded output path; a full channel leaves unsent bytes in the terminal-owned backlog.
pub fn tty_output_channel() -> (TtyOutputSender, TtyOutputReceiver) {
    channel::sender::bounded(TTY_OUTPUT_CAPACITY)
}

#[cfg(test)]
mod tests {
    use soma_runtime::flow::transport_progress::TransportProgress;

    use super::*;

    #[cfg(soma_internal_resource_probe)]
    mod owner_channel_accounting {
        use soma_runtime::census::resource_census;
        use soma_runtime::channel::sender::bounded;

        use super::*;

        const CAPACITY: usize = 4;

        /// This thread's owner-channel payload (bytes, storage), read through the public ledger census.
        fn channel_payload() -> (usize, usize) {
            let snapshot = resource_census::collect_after_owners(&[]);
            (snapshot.payload_bytes, snapshot.payload_storage)
        }

        /// A chunk whose bytes and storage are deliberately different, so a report
        /// that confuses one for the other cannot pass.
        fn chunk(length: usize, storage: usize) -> Vec<u8> {
            let mut bytes = Vec::with_capacity(storage);
            bytes.resize(length, b'c');
            bytes
        }

        /// A TTY chunk's bytes are the owner's to report, through the write progress
        /// it registered them with. Counting them here as well would report one buffer
        /// twice, so the channel may only add the allocation.
        #[test]
        fn a_chunk_whose_bytes_an_owner_already_reports_only_adds_its_storage() {
            let progress = TransportProgress::default();
            let bytes = chunk(24, 96);
            let sequence = progress
                .submit(bytes.len())
                .expect("failed to submit the chunk");

            let (sender, _receiver) = bounded::<TtyOutputChunk>(CAPACITY);
            // The ledger is per-thread and cumulative, so compare against this test's own baseline.
            let (start_bytes, start_storage) = channel_payload();
            sender
                .try_send(TtyOutputChunk::new(sequence, bytes))
                .expect("the channel refused a chunk");

            let (bytes, storage) = channel_payload();
            assert_eq!(progress.outstanding(), 24);
            assert_eq!(bytes - start_bytes, 0, "the owner already reports these bytes");
            assert_eq!(storage - start_storage, 96);
        }
    }

    mod output_chunks {
        use super::*;

        /// Given a registered chunk with spare capacity, when queued, then storage and byte ownership stay intact.
        #[test]
        fn a_chunk_keeps_its_sequence_bytes_and_original_allocation() {
            // Given
            let progress = TransportProgress::default();
            let mut bytes = Vec::with_capacity(64);
            bytes.extend_from_slice(b"\xff\0\x1b[m");
            let allocation = bytes.as_ptr();
            let capacity = bytes.capacity();
            let sequence = progress
                .submit(bytes.len())
                .expect("register output");
            // When
            let chunk = TtyOutputChunk::new(sequence, bytes);
            // Then
            assert_eq!(chunk.sequence, sequence);
            assert_eq!(chunk.bytes, b"\xff\0\x1b[m");
            assert_eq!(
                chunk
                    .bytes
                    .as_ptr(),
                allocation,
                "chunk takes ownership without copying"
            );
            assert_eq!(
                chunk
                    .bytes
                    .capacity(),
                capacity,
                "chunk retains its storage"
            );
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(chunk.queued_payload(), (0, capacity), "the owner already counts logical bytes");
        }
    }
}
