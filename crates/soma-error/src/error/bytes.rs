//! Assembling one complete byte message before handing it to a sink.
//!
//! tmux builds a user-visible message with `xvasprintf` before handing it to a
//! sink: the whole message exists first rather than a half-written line. This
//! module keeps one owned buffer per message, produced by [`build_bytes`].
//! Allocation failure takes Rust's default out-of-memory path.
//!
//! It is deliberately not a `printf` engine. Raw bytes (the old `%s`, `%c`)
//! go through the byte methods, which accept non-UTF-8 and embedded NUL
//! unchanged; only literals and numbers go through `write!`, where Rust's
//! integer formatting matches C for the widths the callers actually pass.

use std::{fmt, io};

/// Accumulates one message; see the module documentation for the contract.
pub struct ByteWriter {
    message: Vec<u8>,
}

impl ByteWriter {
    /// Appends raw bytes. Non-UTF-8 and embedded NUL are kept as-is; deciding
    /// where the message ends belongs to the sink, not here.
    pub fn bytes(&mut self, bytes: &[u8]) {
        self.message
            .extend_from_slice(bytes);
    }

    /// Appends at most `precision` leading raw bytes. A negative precision
    /// keeps the complete slice, matching C `%.*s`.
    pub fn bytes_precision(&mut self, bytes: &[u8], precision: i32) {
        let taken = if precision < 0 {
            bytes.len()
        } else {
            bytes
                .len()
                .min(precision as usize)
        };
        self.bytes(&bytes[..taken]);
    }

    /// Appends the C library's description of `error` ("No such file or
    /// directory"), the reason tmux prints after a failed operation.
    pub fn os_error(&mut self, error: &io::Error) {
        // std renders an OS error as "<C library description> (os error N)".
        let text = error.to_string();
        let suffix = format!(
            " (os error {})",
            error
                .raw_os_error()
                .unwrap_or_default()
        );
        let description = text
            .strip_suffix(suffix.as_str())
            .unwrap_or(&text);
        self.bytes(description.as_bytes());
    }

    /// Appends one byte narrowed from an integer, the old `%c`. This is C's
    /// conversion to `unsigned char`, not a Rust `char`.
    pub fn narrow_char(&mut self, value: i32) {
        // C `%c` keeps the low 8 bits, the same conversion as `unsigned char`.
        self.bytes(&[value as u8]);
    }

    /// Formats literals and numbers. Raw bytes must use [`Self::bytes`],
    /// because `fmt::Arguments` can only carry UTF-8.
    ///
    /// This shadows [`fmt::Write::write_fmt`] so `write!` call sites read as
    /// appends rather than as results that must be handled one by one.
    pub fn write_fmt(&mut self, arguments: fmt::Arguments<'_>) {
        let _ = fmt::Write::write_fmt(self, arguments);
    }
}

impl fmt::Write for ByteWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}

/// Builds one complete message. Allocation failure takes Rust's default
/// out-of-memory path (abort), like every other allocation in the process.
pub fn build_bytes(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    let mut writer = ByteWriter {
        message: Vec::new(),
    };
    build(&mut writer);
    writer.message
}

#[cfg(test)]
mod tests {
    use super::build_bytes;

    /// Given repeated raw appends and numbers, when the buffer grows, then their order and bytes are retained.
    #[test]
    fn growth_preserves_raw_bytes_and_formatted_suffixes() {
        // Given
        let chunk = [0xff; 257];
        let mut expected = chunk.repeat(8);
        expected.extend_from_slice(b"\0tail -2147483648 4294967295");
        // When
        let message = build_bytes(|writer| {
            for _ in 0..8 {
                writer.bytes(&chunk);
            }
            writer.narrow_char(0);
            writer.bytes(b"tail");
            write!(writer, " {} {}", i32::MIN, u32::MAX);
        });
        // Then
        assert_eq!(message, expected);
    }
}
