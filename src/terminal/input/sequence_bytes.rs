/// Bytes collected for one sequence, refused past `LIMIT` like tmux's fixed arrays.
#[derive(Default)]
pub(super) struct SequenceBytes<const LIMIT: usize> {
    bytes: Vec<u8>,
}

impl<const LIMIT: usize> SequenceBytes<LIMIT> {
    /// Appends `byte`, or returns false when the bound is reached.
    pub(super) fn push(&mut self, byte: u8) -> bool {
        if self
            .bytes
            .len()
            == LIMIT
        {
            return false;
        }
        self.bytes
            .push(byte);
        true
    }

    pub(super) fn clear(&mut self) {
        self.bytes
            .clear();
    }

    #[inline]
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    mod sequence_bounds {
        use super::super::*;

        /// Given a fixed collector, when its bound is reached, then another byte is refused unchanged.
        #[test]
        fn full_collection_refuses_the_next_byte() {
            // Given
            let mut bytes = SequenceBytes::<3>::default();
            for byte in b"? $" {
                assert!(bytes.push(*byte), "byte {byte} was refused before the bound");
            }
            // When
            let accepted = bytes.push(b'!');
            // Then
            assert!(!accepted, "the fourth byte passed a three-byte bound");
            assert_eq!(bytes.as_bytes(), b"? $", "a refused byte changed the collector");
        }

        /// Given a full collector, when cleared, then the next sequence can use the entire bound.
        #[test]
        fn clearing_reuses_the_collection() {
            // Given
            let mut bytes = SequenceBytes::<3>::default();
            assert!(bytes.push(b'?'));
            // When
            bytes.clear();
            assert!(bytes.push(b'$'));
            // Then
            assert_eq!(bytes.as_bytes(), b"$", "the previous sequence survived clear");
        }
    }
}
