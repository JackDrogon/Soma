use crate::witness::payload::Payload;

/// Bytes a transport task is writing out, with the cursor marking what the
/// descriptor has already taken.
///
/// Nothing the role can walk to points at these bytes: they left their owner's
/// queue to reach the task, and the task is not a table. So the witness here is
/// their whole count. A partial write moves the cursor, which shortens the
/// payload without returning any of the allocation -- and keeping the cursor
/// inside the carrier is what makes the two impossible to disagree.
///
/// # Examples
///
/// ```
/// use soma_runtime::flow::pending_write::PendingWrite;
///
/// let mut pending = PendingWrite::hold(b"frame".to_vec());
/// pending.advance(2);
/// assert_eq!(pending.remaining(), b"ame");
/// assert!(!pending.is_drained());
/// pending.advance(3);
/// assert!(pending.is_drained());
/// ```
pub struct PendingWrite {
    bytes: Vec<u8>,
    cursor: usize,
    witness: Payload,
}

impl PendingWrite {
    /// Take ownership of an output buffer, initially accounting every byte as unwritten.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::pending_write::PendingWrite;
    ///
    /// let bytes = vec![0, 0xff, b'\n'];
    /// let allocation = bytes.as_ptr();
    /// let pending = PendingWrite::hold(bytes);
    /// assert_eq!(pending.remaining(), &[0, 0xff, b'\n']);
    /// assert_eq!(
    ///     pending
    ///         .remaining()
    ///         .as_ptr(),
    ///     allocation
    /// );
    /// ```
    pub fn hold(bytes: Vec<u8>) -> Self {
        Self {
            witness: Payload::hold(bytes.len(), bytes.capacity()),
            bytes,
            cursor: 0,
        }
    }

    /// Borrows the binary suffix not yet taken by the descriptor; successful writes advance this cursor.
    ///
    /// # Panics
    /// Panics if a prior `advance` exceeded the then-remaining byte count.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::pending_write::PendingWrite;
    ///
    /// let mut pending = PendingWrite::hold(b"sent\0\xff".to_vec());
    /// pending.advance(4);
    /// assert_eq!(pending.remaining(), b"\0\xff");
    /// pending.advance(2);
    /// assert!(
    ///     pending
    ///         .remaining()
    ///         .is_empty()
    /// );
    /// ```
    pub fn remaining(&self) -> &[u8] {
        &self.bytes[self.cursor..]
    }

    /// Check whether the descriptor has taken the whole payload; retained storage may still be nonzero.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::pending_write::PendingWrite;
    ///
    /// assert!(PendingWrite::hold(Vec::new()).is_drained());
    /// let mut pending = PendingWrite::hold(b"ok".to_vec());
    /// pending.advance(1);
    /// assert!(!pending.is_drained());
    /// pending.advance(1);
    /// assert!(pending.is_drained());
    /// ```
    pub fn is_drained(&self) -> bool {
        self.cursor
            == self
                .bytes
                .len()
    }

    /// Advance after a successful write and shorten the witnessed payload without freeing storage.
    /// The caller must supply no more than the remaining byte count.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::pending_write::PendingWrite;
    ///
    /// let mut pending = PendingWrite::hold(b"frame".to_vec());
    /// pending.advance(2);
    /// assert_eq!(pending.remaining(), b"ame");
    /// pending.advance(1);
    /// assert_eq!(pending.remaining(), b"me");
    /// ```
    pub fn advance(&mut self, written: usize) {
        self.cursor += written;
        self.restate();
    }

    /// Coalesce a newly queued chunk into this one, dropping the prefix the
    /// descriptor has already taken so that it is never written twice.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::flow::pending_write::PendingWrite;
    ///
    /// let mut pending = PendingWrite::hold(b"sent\0\xff".to_vec());
    /// pending.advance(4);
    /// let mut queued = b"next".to_vec();
    /// pending.absorb(&mut queued);
    /// assert!(queued.is_empty());
    /// assert_eq!(pending.remaining(), b"\0\xffnext");
    /// pending.advance(6);
    /// assert!(pending.is_drained());
    /// ```
    pub fn absorb(&mut self, bytes: &mut Vec<u8>) {
        self.bytes
            .drain(..self.cursor);
        self.cursor = 0;
        self.bytes
            .append(bytes);
        self.restate();
    }

    /// Reconcile the witness with the unwritten tail and the buffer's actual allocation capacity.
    fn restate(&mut self) {
        self.witness
            .reshape(
                self.remaining()
                    .len(),
                self.bytes
                    .capacity(),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::PendingWrite;
    #[cfg(soma_internal_resource_probe)]
    use crate::witness::ledger::LiveCounts;
    #[cfg(soma_internal_resource_probe)]
    use crate::witness::ledger::live_counts;

    mod pending_write {
        use super::PendingWrite;

        /// Given partially written non-UTF-8 bytes, when output is coalesced, then only the unwritten tail remains.
        #[test]
        fn coalescing_preserves_only_unwritten_bytes() {
            // Given
            let mut pending = PendingWrite::hold(b"sent\0\xff".to_vec());
            pending.advance(4);
            let mut queued = b"next".to_vec();

            // When
            pending.absorb(&mut queued);

            // Then
            assert_eq!(pending.remaining(), b"\0\xffnext");
            assert!(queued.is_empty());
            pending.advance(6);
            assert!(pending.is_drained());
        }
    }

    /// A buffer with a capacity the test knows exactly, so the storage side of the
    /// census can be compared against a real `Vec` rather than against itself.
    #[cfg(soma_internal_resource_probe)]
    fn sized_chunk(length: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(length);
        bytes.resize(length, b'w');
        assert_eq!(bytes.capacity(), length);
        bytes
    }

    /// What the witnesses on this thread hold beyond `baseline`.
    #[cfg(soma_internal_resource_probe)]
    fn payload_delta(baseline: LiveCounts) -> (usize, usize) {
        let now = live_counts();
        (now.payload_bytes - baseline.payload_bytes, now.payload_storage - baseline.payload_storage)
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_partial_write_shortens_the_pending_payload_without_returning_its_storage() {
        let baseline = live_counts();
        let mut pending = PendingWrite::hold(sized_chunk(64));
        assert_eq!(payload_delta(baseline), (64, 64));

        pending.advance(24);
        assert_eq!(
            pending
                .remaining()
                .len(),
            40
        );
        assert_eq!(
            payload_delta(baseline),
            (40, 64),
            "a partial write must move the cursor, not the allocation"
        );

        pending.advance(40);
        assert!(pending.is_drained());
        assert_eq!(payload_delta(baseline), (0, 64));

        drop(pending);
        assert_eq!(payload_delta(baseline), (0, 0));
        assert_eq!(live_counts().imbalances, baseline.imbalances);
    }

    /// Coalescing drops the prefix the descriptor already took, so the count has to
    /// follow the buffer that is really left rather than the one it started with.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn coalescing_a_queued_chunk_recounts_the_buffer_it_leaves_behind() {
        let baseline = live_counts();
        let mut pending = PendingWrite::hold(sized_chunk(16));
        pending.advance(10);
        assert_eq!(payload_delta(baseline), (6, 16));

        let mut queued = sized_chunk(4);
        pending.absorb(&mut queued);
        assert_eq!(
            pending
                .bytes
                .len(),
            10
        );
        assert_eq!(pending.cursor, 0);

        // Draining the written prefix and appending four bytes into the room it
        // freed reuses the original allocation, so only the payload moved.
        assert_eq!(payload_delta(baseline), (10, 16));

        drop(pending);
        assert_eq!(payload_delta(baseline), (0, 0));
    }
}
