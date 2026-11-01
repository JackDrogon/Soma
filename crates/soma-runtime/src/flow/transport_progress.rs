use std::cell::RefCell;
use std::collections::VecDeque;

/// Submission identity for one output chunk in a transport progress ledger.
/// Sequence order survives partial writes and lets discard fences exclude newer output.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::transport_progress::TransportProgress;
///
/// let progress = TransportProgress::default();
/// let first = progress
///     .submit(4)
///     .unwrap();
/// assert!(progress.record_physical(first, 2));
/// let second = progress
///     .submit(3)
///     .unwrap();
/// assert!(first < second);
/// assert_eq!(progress.write_cursor(first), Some(2));
/// assert_eq!(progress.write_cursor(second), Some(0));
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkSequence(u64);

/// Result of discarding unwritten submitted output, not a physical write acknowledgement.
/// `cutoff` is the last affected submission, or `None` when no chunk remains tracked;
/// `bytes` counts only newly discarded bytes.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::transport_progress::{ChunkDiscard, TransportProgress};
///
/// let progress = TransportProgress::default();
/// let chunk = progress
///     .submit(5)
///     .unwrap();
/// assert!(progress.record_physical(chunk, 2));
/// assert_eq!(
///     progress.discard_submitted(),
///     ChunkDiscard {
///         cutoff: Some(chunk),
///         bytes: 3
///     }
/// );
/// assert_eq!(progress.discard_submitted(), ChunkDiscard::default());
/// ```
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChunkDiscard {
    /// Last tracked submission covered by this discard; `None` means no chunk remained tracked.
    pub cutoff: Option<ChunkSequence>,
    /// Unwritten bytes newly settled as discarded, excluding earlier writes and earlier discards.
    pub bytes: usize,
}

/// Authoritative chunk transport accounting shared by the resource entry and its
/// current task. The single-thread role driver never holds a borrow across an
/// await; the task records a successful syscall before publishing its ACK.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::transport_progress::TransportProgress;
///
/// let progress = TransportProgress::default();
/// let chunk = progress
///     .submit(8)
///     .unwrap();
/// assert_eq!(progress.outstanding(), 8);
/// assert!(progress.record_physical(chunk, 3));
/// assert_eq!(progress.outstanding(), 5);
/// progress.retire(chunk);
/// assert_eq!(progress.outstanding(), 0);
/// ```
#[derive(Debug, Default)]
pub struct TransportProgress {
    state: RefCell<TransportProgressState>,
}

/// Byte settlement for one submitted chunk; physical plus discarded never exceeds length.
/// Settled chunks leave the ledger in submission order, independently of their buffers' owners.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ChunkProgress {
    sequence: ChunkSequence,
    length: usize,
    physical: usize,
    discarded: usize,
}

/// Cumulative submitted, physically written, and discarded byte totals for one transport.
/// The chunk queue retains per-submission cursors until the settled prefix can retire.
#[derive(Debug, Default)]
struct TransportProgressState {
    submitted: u64,
    physical: u64,
    discarded: u64,
    next_sequence: u64,
    chunks: VecDeque<ChunkProgress>,
}

impl TransportProgressState {
    /// Chunks retire in submission order, so a settled chunk is only reachable
    /// once every chunk before it has settled too.
    fn forget_settled_chunks(&mut self) {
        while self
            .chunks
            .front()
            .is_some_and(|chunk| chunk.physical + chunk.discarded == chunk.length)
        {
            self.chunks
                .pop_front();
        }
    }
}

impl TransportProgress {
    /// Account for an accepted output chunk and allocate its submission sequence.
    /// Returns `None` without changing the ledger if submitted bytes or the sequence would overflow.
    /// Buffer ownership remains with the caller until it hands the chunk to the task.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transport_progress::TransportProgress;
    ///
    /// let progress = TransportProgress::default();
    /// let first = progress
    ///     .submit(4)
    ///     .unwrap();
    /// let second = progress
    ///     .submit(6)
    ///     .unwrap();
    /// assert!(second > first);
    /// assert_eq!(progress.write_cursor(first), Some(0));
    /// assert_eq!(progress.outstanding(), 10);
    /// ```
    pub fn submit(&self, length: usize) -> Option<ChunkSequence> {
        let mut state = self
            .state
            .borrow_mut();
        let submitted = state
            .submitted
            .checked_add(length as u64)?;
        let next_sequence = state
            .next_sequence
            .checked_add(1)?;
        let sequence = ChunkSequence(state.next_sequence);
        state.submitted = submitted;
        state.next_sequence = next_sequence;
        state
            .chunks
            .push_back(ChunkProgress {
                sequence,
                length,
                physical: 0,
                discarded: 0,
            });
        Some(sequence)
    }

    /// Locate the already settled prefix (written plus discarded) of a tracked chunk.
    /// `None` means the chunk is absent or has retired, not that its cursor is zero.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transport_progress::TransportProgress;
    ///
    /// let progress = TransportProgress::default();
    /// let chunk = progress
    ///     .submit(5)
    ///     .unwrap();
    /// assert_eq!(progress.write_cursor(chunk), Some(0));
    /// assert!(progress.record_physical(chunk, 2));
    /// assert_eq!(progress.write_cursor(chunk), Some(2));
    /// assert!(progress.record_physical(chunk, 3));
    /// assert_eq!(progress.write_cursor(chunk), None);
    /// ```
    pub fn write_cursor(&self, sequence: ChunkSequence) -> Option<usize> {
        self.state
            .borrow()
            .chunks
            .iter()
            .find(|chunk| chunk.sequence == sequence)
            .map(|chunk| chunk.physical + chunk.discarded)
    }

    /// Account for bytes a successful syscall actually wrote before publishing an acknowledgement.
    /// Returns false without changes for an unknown chunk or progress beyond its remaining tail;
    /// successful settlement also retires any fully settled prefix of the chunk queue.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transport_progress::TransportProgress;
    ///
    /// let progress = TransportProgress::default();
    /// let chunk = progress
    ///     .submit(4)
    ///     .unwrap();
    /// assert!(progress.record_physical(chunk, 1));
    /// assert!(!progress.record_physical(chunk, 4));
    /// assert_eq!(progress.write_cursor(chunk), Some(1));
    /// assert_eq!(progress.outstanding(), 3);
    /// assert!(progress.record_physical(chunk, 3));
    /// assert!(!progress.record_physical(chunk, 1));
    /// ```
    pub fn record_physical(&self, sequence: ChunkSequence, bytes: usize) -> bool {
        let mut state = self
            .state
            .borrow_mut();
        let Some(index) = state
            .chunks
            .iter()
            .position(|chunk| chunk.sequence == sequence)
        else {
            return false;
        };
        let chunk = &state.chunks[index];
        if chunk.physical + chunk.discarded + bytes > chunk.length {
            return false;
        }
        state.chunks[index].physical += bytes;
        state.physical += bytes as u64;
        state.forget_settled_chunks();
        true
    }

    /// Give up the tail of one chunk whose buffer is going away.
    ///
    /// A chunk belongs to the task that took it until the descriptor takes the
    /// bytes, and only this progress still reports it in the meantime. When
    /// that task ends first the unwritten tail no longer exists anywhere, so it
    /// has to stop being outstanding. Bytes already at the descriptor stay
    /// counted, and a chunk the owner has already dropped wholesale is gone
    /// from here, so retiring it again retires nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transport_progress::TransportProgress;
    ///
    /// let progress = TransportProgress::default();
    /// let first = progress
    ///     .submit(6)
    ///     .unwrap();
    /// let second = progress
    ///     .submit(4)
    ///     .unwrap();
    /// assert!(progress.record_physical(first, 2));
    /// progress.retire(first);
    /// assert_eq!(progress.write_cursor(first), None);
    /// assert_eq!(progress.outstanding(), 4);
    /// progress.retire(first);
    /// assert_eq!(progress.outstanding(), 4);
    /// assert_eq!(progress.write_cursor(second), Some(0));
    /// ```
    pub fn retire(&self, sequence: ChunkSequence) {
        let mut state = self
            .state
            .borrow_mut();
        let Some(index) = state
            .chunks
            .iter()
            .position(|chunk| chunk.sequence == sequence)
        else {
            return;
        };
        let chunk = &mut state.chunks[index];
        let unwritten = chunk.length - chunk.physical - chunk.discarded;
        chunk.discarded += unwritten;
        state.discarded += unwritten as u64;
        state.forget_settled_chunks();
    }

    /// Settle every currently tracked unwritten tail as discarded and return the submission cutoff.
    /// Already written bytes stay physical; repeated discard counts no bytes twice, and later
    /// submissions are not covered by the returned cutoff. This does not itself drop buffers.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transport_progress::TransportProgress;
    ///
    /// let progress = TransportProgress::default();
    /// let first = progress
    ///     .submit(5)
    ///     .unwrap();
    /// let second = progress
    ///     .submit(3)
    ///     .unwrap();
    /// assert!(progress.record_physical(first, 2));
    /// let discarded = progress.discard_submitted();
    /// assert_eq!(discarded.cutoff, Some(second));
    /// assert_eq!(discarded.bytes, 6);
    /// let later = progress
    ///     .submit(4)
    ///     .unwrap();
    /// assert!(
    ///     later
    ///         > discarded
    ///             .cutoff
    ///             .unwrap()
    /// );
    /// assert_eq!(progress.write_cursor(later), Some(0));
    /// assert_eq!(progress.outstanding(), 4);
    /// ```
    pub fn discard_submitted(&self) -> ChunkDiscard {
        let mut state = self
            .state
            .borrow_mut();
        let cutoff = state
            .chunks
            .back()
            .map(|chunk| chunk.sequence);
        let mut newly_discarded = 0usize;
        for chunk in &mut state.chunks {
            if cutoff.is_some_and(|cutoff| chunk.sequence <= cutoff) {
                let bytes = chunk.length - chunk.physical - chunk.discarded;
                chunk.discarded += bytes;
                newly_discarded += bytes;
            }
        }
        state.discarded += newly_discarded as u64;
        state.forget_settled_chunks();
        ChunkDiscard {
            cutoff,
            bytes: newly_discarded,
        }
    }

    /// Count submitted bytes not yet settled by a physical write or explicit discard.
    /// This is payload accounting, not the allocation capacity of queued chunks.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::transport_progress::TransportProgress;
    ///
    /// let progress = TransportProgress::default();
    /// assert_eq!(progress.outstanding(), 0);
    /// let first = progress
    ///     .submit(5)
    ///     .unwrap();
    /// let second = progress
    ///     .submit(3)
    ///     .unwrap();
    /// assert!(progress.record_physical(first, 2));
    /// assert_eq!(progress.outstanding(), 6);
    /// progress.retire(second);
    /// assert_eq!(progress.outstanding(), 3);
    /// assert_eq!(
    ///     progress
    ///         .discard_submitted()
    ///         .bytes,
    ///     3
    /// );
    /// assert_eq!(progress.outstanding(), 0);
    /// ```
    pub fn outstanding(&self) -> usize {
        let state = self
            .state
            .borrow();
        (state.submitted - state.physical - state.discarded) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::TransportProgress;

    fn transport_totals(progress: &TransportProgress) -> (u64, u64, u64) {
        let state = progress
            .state
            .borrow();
        (state.submitted, state.physical, state.discarded)
    }

    #[test]
    fn tty_transport_progress_accounts_partial_write_and_repeated_discard_once() {
        let progress = TransportProgress::default();
        let first = progress
            .submit(8)
            .expect("first chunk");
        let second = progress
            .submit(5)
            .expect("second chunk");

        assert!(progress.record_physical(first, 3));
        assert_eq!(progress.write_cursor(first), Some(3));
        assert_eq!(transport_totals(&progress), (13, 3, 0));

        let discarded = progress.discard_submitted();
        assert_eq!(discarded.cutoff, Some(second));
        assert_eq!(discarded.bytes, 10);
        assert_eq!(transport_totals(&progress), (13, 3, 10));
        assert_eq!(progress.outstanding(), 0);

        assert_eq!(
            progress
                .discard_submitted()
                .bytes,
            0
        );
        assert_eq!(transport_totals(&progress), (13, 3, 10));
    }

    #[test]
    fn tty_transport_discard_cutoff_does_not_touch_new_output() {
        let progress = TransportProgress::default();
        let old = progress
            .submit(4)
            .expect("old chunk");
        assert!(progress.record_physical(old, 2));
        assert_eq!(
            progress
                .discard_submitted()
                .bytes,
            2
        );

        let new = progress
            .submit(7)
            .expect("new chunk");
        assert!(new > old);
        assert_eq!(progress.write_cursor(new), Some(0));
        assert_eq!(progress.outstanding(), 7);
        assert_eq!(transport_totals(&progress), (11, 2, 2));
    }

    mod submission {
        use super::{TransportProgress, transport_totals};

        /// Given many submitted chunks, when written in order, then growth preserves every cursor and total.
        #[test]
        fn growing_chunk_queue_preserves_submission_order() {
            // Given
            let progress = TransportProgress::default();
            let chunks: Vec<_> = (1..=128)
                .map(|length| {
                    (
                        progress
                            .submit(length)
                            .unwrap(),
                        length,
                    )
                })
                .collect();

            // When
            for (sequence, length) in chunks {
                assert_eq!(progress.write_cursor(sequence), Some(0));
                assert!(progress.record_physical(sequence, length));
                assert_eq!(progress.write_cursor(sequence), None);
            }

            // Then
            assert_eq!(progress.outstanding(), 0);
            assert_eq!(transport_totals(&progress), (8256, 8256, 0));
        }
    }
}
