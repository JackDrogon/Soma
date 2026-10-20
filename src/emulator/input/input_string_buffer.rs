use std::ffi::CStr;

use super::parser::INPUT_BUF_START;

/// The string payload of an OSC, DCS, APC or rename sequence (tmux
/// `input_buf`, `input_len` and `input_space`).
///
/// tmux doubles the allocation from `INPUT_BUF_START` and refuses a byte once
/// the next size would pass `input-buffer-size`. The logical space is independent
/// of Vec's capacity, and the payload stays NUL-terminated for C-string handlers.
pub(super) struct InputStringBuffer {
    bytes: Vec<u8>,
    space: usize,
}

impl Default for InputStringBuffer {
    fn default() -> Self {
        let mut bytes = Vec::with_capacity(INPUT_BUF_START);
        bytes.push(0);
        Self {
            bytes,
            space: INPUT_BUF_START,
        }
    }
}

impl InputStringBuffer {
    /// Payload length in bytes, excluding the maintained trailing NUL but including embedded NULs.
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.bytes
            .len()
            - 1
    }

    /// The whole payload, including any NUL a DCS carried.
    #[inline]
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len()]
    }

    /// The payload ending at the first NUL a DCS carried; only DCS can hold one.
    #[inline]
    pub(super) fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.bytes).expect("the payload is NUL-terminated")
    }

    /// Appends `byte`, or returns false when doubling the space would pass `limit`.
    pub(super) fn push(&mut self, byte: u8, limit: usize) -> bool {
        let mut available = self.space;
        while self.len() + 1 >= available {
            available *= 2;
            if available > limit {
                return false;
            }
            self.space = available;
        }
        let terminator = self.len();
        self.bytes[terminator] = byte;
        self.bytes
            .push(0);
        true
    }

    /// Empties the payload; the space stays as grown, as in tmux.
    pub(super) fn clear(&mut self) {
        self.bytes
            .clear();
        self.bytes
            .push(0);
    }

    /// Ground restores the initial space; every string state clears before collecting.
    pub(super) fn release(&mut self) {
        if self.space > INPUT_BUF_START {
            self.space = INPUT_BUF_START;
            self.clear();
            self.bytes
                .shrink_to(INPUT_BUF_START);
        }
    }
}

#[cfg(test)]
mod tests {
    mod string_bounds {
        use super::super::{INPUT_BUF_START, InputStringBuffer};
        use crate::kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;

        /// Given the default limit, when an OSC fills its allocation, then the final byte stays reserved for NUL.
        #[test]
        fn default_limit_accepts_one_mib_minus_the_terminator() {
            // Given
            let mut string = InputStringBuffer::default();
            // When
            for _ in 0..1_048_575 {
                assert!(string.push(b'x', INPUT_BUF_DEFAULT_SIZE), "default buffer refused a payload byte");
            }
            // Then
            assert!(!string.push(b'y', INPUT_BUF_DEFAULT_SIZE), "default buffer exceeded one MiB");
            assert_eq!(string.len(), 1_048_575, "refused byte changed the payload");
            assert_eq!(
                string
                    .as_c_str()
                    .to_bytes(),
                string.as_bytes(),
                "the final NUL was lost"
            );
        }

        /// Given initial space, when doubling would exceed the limit, then the payload stops before its NUL.
        #[test]
        fn growth_limit_preserves_the_terminated_prefix() {
            // Given
            let mut string = InputStringBuffer::default();
            for _ in 0..INPUT_BUF_START - 1 {
                assert!(string.push(b'x', INPUT_BUF_START));
            }
            // When
            let accepted = string.push(b'y', INPUT_BUF_START);
            // Then
            assert!(!accepted, "growth exceeded the configured allocation bound");
            assert_eq!(string.len(), INPUT_BUF_START - 1, "a refused byte changed the payload");
            assert_eq!(
                string
                    .as_c_str()
                    .to_bytes(),
                string.as_bytes(),
                "the final NUL was lost"
            );
        }

        /// Given a DCS containing a NUL, when read as bytes or a C string, then only the latter truncates.
        #[test]
        fn embedded_nul_is_kept_for_passthrough() {
            // Given
            let mut string = InputStringBuffer::default();
            for &byte in b"a\0\xff" {
                assert!(string.push(byte, INPUT_BUF_DEFAULT_SIZE));
            }
            // When
            let bytes = string.as_bytes();
            let text = string
                .as_c_str()
                .to_bytes();
            // Then
            assert_eq!(bytes, b"a\0\xff", "DCS bytes were truncated");
            assert_eq!(text, b"a", "C-string dispatch did not stop at its first NUL");
        }

        /// Given grown space, when cleared then released, then clear keeps space and ground restores it.
        #[test]
        fn clear_keeps_grown_space_until_ground() {
            // Given
            let mut string = InputStringBuffer::default();
            for _ in 0..INPUT_BUF_START {
                assert!(string.push(b'x', INPUT_BUF_START * 2));
            }
            // When
            string.clear();
            for _ in 0..INPUT_BUF_START {
                assert!(string.push(b'y', INPUT_BUF_START), "clear shrank the grown space");
            }
            string.release();
            // Then
            assert!(
                string
                    .as_bytes()
                    .is_empty(),
                "ground kept a grown payload"
            );
            for _ in 0..INPUT_BUF_START - 1 {
                assert!(string.push(b'z', INPUT_BUF_START));
            }
            assert!(!string.push(b'z', INPUT_BUF_START), "ground did not restore the initial bound");
        }
    }
}
