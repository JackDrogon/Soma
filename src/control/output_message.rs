use std::io::Write;

use crate::kernel::pane_id::PaneId;

/// Owned `%output %pane value` or `%extended-output %pane age : value` bytes,
/// without the final newline. The age is buffered time in milliseconds;
/// consumers ignore any future header fields before the standalone colon.
/// Mirrors the message buffer built by `control_append_data()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OutputMessage {
    bytes: Vec<u8>,
}

impl OutputMessage {
    /// Starts the ordinary header, or the extended header used with
    /// `pause-after`, using the oldest included block's age in milliseconds.
    pub(super) fn new(pane: PaneId, age: u64, extended: bool) -> Self {
        let mut bytes = Vec::new();
        if extended {
            write!(&mut bytes, "%extended-output {pane} {age} : ")
                .expect("writing to a byte vector cannot fail");
        } else {
            write!(&mut bytes, "%output {pane} ").expect("writing to a byte vector cannot fail");
        }
        Self {
            bytes,
        }
    }

    /// Appends pane bytes using `control_append_data()` octal escaping:
    /// bytes below 0x20 and backslash become `\xxx`; DEL and non-UTF-8 bytes
    /// remain unchanged. No newline or C-string truncation is applied here.
    pub(super) fn extend(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte < b' ' || byte == b'\\' {
                self.bytes
                    .extend_from_slice(&[
                        b'\\',
                        b'0' + ((byte >> 6) & 0o7),
                        b'0' + ((byte >> 3) & 0o7),
                        b'0' + (byte & 0o7),
                    ]);
            } else {
                self.bytes
                    .push(byte);
            }
        }
    }

    /// Borrowed header and escaped payload bytes, without the protocol newline.
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Transfers encoded bytes to the writer, which supplies the final protocol newline.
    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::{OutputMessage, PaneId};

    #[test]
    fn output_encoding_preserves_binary_bytes_and_octal_escaping() {
        let mut message = OutputMessage::new(PaneId::new(7), 0, false);
        message.extend(b"A\0\n\\\x1f \x7f\xff");
        assert_eq!(message.into_bytes(), b"%output %7 A\\000\\012\\134\\037 \x7f\xff");
    }

    #[test]
    fn extended_output_accumulates_chunks_under_one_header() {
        let mut message = OutputMessage::new(PaneId::new(42), 1234, true);
        message.extend(b"first");
        message.extend(b"\nsecond");
        assert_eq!(message.into_bytes(), b"%extended-output %42 1234 : first\\012second");
    }

    mod binary_output {
        use super::{OutputMessage, PaneId};

        /// Given every byte value, when chunks are encoded, then only control bytes and backslash are escaped.
        #[test]
        fn chunk_boundaries_preserve_every_byte() {
            // Given
            let bytes: Vec<u8> = (0..=u8::MAX).collect();
            let mut expected = b"%output %7 ".to_vec();
            for &byte in &bytes {
                if byte < b' ' || byte == b'\\' {
                    expected.extend_from_slice(format!("\\{byte:03o}").as_bytes());
                } else {
                    expected.push(byte);
                }
            }

            // When / Then
            for split in [0, 1, 31, 32, 92, 128, 255, 256] {
                let mut message = OutputMessage::new(PaneId::new(7), 0, false);
                message.extend(&bytes[..split]);
                message.extend(&bytes[split..]);
                assert_eq!(message.into_bytes(), expected, "split {split}");
            }
        }
    }
}
