/*
 * Copyright (c) 2002-2007 Niels Provos <provos@citi.umich.edu>
 * Copyright (c) 2007-2012 Niels Provos and Nick Mathewson
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright notice, this list of
 *    conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright notice, this list of
 *    conditions and the following disclaimer in the documentation and/or other materials
 *    provided with the distribution.
 * 3. The name of the author may not be used to endorse or promote products derived from this
 *    software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR
 * IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
 * OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
 * IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT,
 * INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
 * NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
 * THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Rust-owned byte storage derived from libevent 2.1.13 `buffer.c` semantics.
//!
//! Endpoint ingress and control input retain raw bytes here without a C buffer
//! handle; line extraction preserves the upstream EOL consumption rules.

/// Line terminator selection for [`Buffer::take_line_bytes`].
///
/// These are wire-protocol styles, not backend handles: control mode and the
/// peer protocols still need the exact upstream end-of-line semantics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferLineEnding(u32);

impl BufferLineEnding {
    pub const EVBUFFER_EOL_ANY: Self = Self(0);
    pub const EVBUFFER_EOL_CRLF: Self = Self(1);
    pub const EVBUFFER_EOL_CRLF_STRICT: Self = Self(2);
    pub const EVBUFFER_EOL_LF: Self = Self(3);
    pub const EVBUFFER_EOL_NUL: Self = Self(4);
}

/// Owns a contiguous byte queue with an already-consumed prefix.
///
/// Mirrors libevent's `evbuffer` byte-storage role: `front` never exceeds the
/// initialized storage length, and only `storage[front..]` remains readable.
#[derive(Default)]
pub struct Buffer {
    storage: Vec<u8>,
    front: usize,
}

impl Buffer {
    /// Creates an empty byte queue without allocating backing storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of unread bytes, excluding the already-consumed storage prefix.
    pub(crate) fn len(&self) -> usize {
        self.storage
            .len()
            - self.front
    }

    /// Appends raw bytes using the `evbuffer_add()` byte-preservation semantics.
    ///
    /// May compact or grow storage. An empty append to unallocated storage still
    /// reserves space, but never changes the readable bytes.
    #[inline(always)]
    pub fn append(&mut self, bytes: &[u8]) {
        let required = if bytes.is_empty()
            && self
                .storage
                .capacity()
                == 0
        {
            1
        } else {
            bytes.len()
        };
        self.reserve_append(required);
        if let [byte] = bytes {
            self.storage
                .push(*byte);
        } else {
            self.storage
                .extend_from_slice(bytes);
        }
    }

    /// Reserves tail space without appending or changing the readable bytes.
    ///
    /// Compacts only when tail space is insufficient and the consumed prefix is
    /// at least as large as the live suffix; zero required space is a no-op.
    #[inline(always)]
    fn reserve_append(&mut self, required: usize) {
        if required == 0 {
            return;
        }

        if self
            .storage
            .capacity()
            - self
                .storage
                .len()
            < required
            && self.front >= self.len()
        {
            let live_len = self.len();
            self.storage
                .copy_within(self.front.., 0);
            self.storage
                .truncate(live_len);
            self.front = 0;
        }

        self.storage
            .reserve(required);
    }

    /// Discards up to `length` readable bytes, following `evbuffer_drain()` semantics.
    ///
    /// A full drain of nonempty input releases storage; an already-empty buffer
    /// is left untouched, including any capacity reserved by an empty append.
    pub fn drain(&mut self, length: usize) {
        let available = self.len();
        if available == 0 {
            return;
        }
        if length >= available {
            self.storage = Vec::new();
            self.front = 0;
            return;
        }
        self.front += length;
    }

    /// Returns the next complete line as Rust-owned bytes, consuming its terminator.
    ///
    /// Port of `evbuffer_readln()` line extraction, without a trailing C NUL.
    /// Binary bytes in the line and following suffix are preserved. No matching
    /// terminator or an unsupported style returns `None` without consuming input.
    pub fn take_line_bytes(&mut self, style: BufferLineEnding) -> Option<Vec<u8>> {
        let bounds = find_line_bounds(self.as_bytes(), style)?;
        let line = self.as_bytes()[..bounds.line_length].to_vec();
        self.drain(bounds.consumed_length);
        Some(line)
    }

    /// Borrows unread binary bytes until the next mutation; consumed storage is excluded.
    pub fn as_bytes(&self) -> &[u8] {
        &self.storage[self.front..]
    }
}

/// Describes a complete line and the prefix to consume from the same byte slice.
///
/// `consumed_length` includes the terminator and is bounded by the slice length;
/// `line_length` excludes the terminator and may be zero for an empty line.
struct LineBounds {
    line_length: usize,
    consumed_length: usize,
}

/// Computes the copy and drain lengths used by `evbuffer_readln()` without mutation.
///
/// Returns `None` when no terminator matches or the style is unsupported.
fn find_line_bounds(bytes: &[u8], style: BufferLineEnding) -> Option<LineBounds> {
    let (line_length, terminator_length) = find_eol(bytes, style)?;
    Some(LineBounds {
        line_length,
        consumed_length: line_length + terminator_length,
    })
}

/// Port of `evbuffer_search_eol()`, returning the first terminator's offset and length.
///
/// ANY includes the entire currently buffered CR/LF run; CRLF accepts a bare LF,
/// while STRICT requires an adjacent CR/LF pair. LF and NUL consume one byte.
/// Returns `None` for an absent terminator or unsupported style; never mutates input.
fn find_eol(bytes: &[u8], style: BufferLineEnding) -> Option<(usize, usize)> {
    match style {
        BufferLineEnding::EVBUFFER_EOL_ANY => {
            let start = bytes
                .iter()
                .position(|byte| matches!(byte, b'\r' | b'\n'))?;
            let length = bytes[start..]
                .iter()
                .take_while(|byte| matches!(byte, b'\r' | b'\n'))
                .count();
            Some((start, length))
        }
        BufferLineEnding::EVBUFFER_EOL_CRLF => {
            let lf = bytes
                .iter()
                .position(|byte| *byte == b'\n')?;
            if lf != 0 && bytes[lf - 1] == b'\r' {
                Some((lf - 1, 2))
            } else {
                Some((lf, 1))
            }
        }
        BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT => {
            let start = bytes
                .windows(2)
                .position(|pair| pair == b"\r\n")?;
            Some((start, 2))
        }
        BufferLineEnding::EVBUFFER_EOL_LF => bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|start| (start, 1)),
        BufferLineEnding::EVBUFFER_EOL_NUL => bytes
            .iter()
            .position(|byte| *byte == 0)
            .map(|start| (start, 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod byte_storage {
        use super::*;

        /// Given a drained prefix and a split binary line, when completed, then only the live line is consumed.
        #[test]
        fn split_binary_line_preserves_the_following_suffix() {
            // Given
            let mut buffer = Buffer::new();
            buffer.append(b"old\xff\0\r");
            buffer.drain(3);
            assert_line_bytes(&mut buffer, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, None);

            // When
            buffer.append(b"\nnext\0");
            assert_line_bytes(&mut buffer, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, Some(b"\xff\0"));

            // Then
            assert_eq!(buffer.as_bytes(), b"next\0");
            assert_line_bytes(&mut buffer, BufferLineEnding::EVBUFFER_EOL_NUL, Some(b"next"));
            assert_eq!(buffer.len(), 0);
        }
    }

    fn logical_bytes(buffer: &Buffer) -> &[u8] {
        buffer.as_bytes()
    }

    fn assert_line_bytes(buffer: &mut Buffer, style: BufferLineEnding, expected: Option<&[u8]>) {
        let actual = buffer.take_line_bytes(style);
        assert_eq!(actual.as_deref(), expected);
    }

    #[test]
    fn append_and_clamped_drain_preserve_binary_bytes() {
        let mut buffer = Buffer::new();
        let binary = [0, 0xff, b'x', 0x80, b'\n'];
        buffer.append(&binary[..2]);
        buffer.append(&binary[2..]);
        assert_eq!(buffer.len(), binary.len());
        assert_eq!(logical_bytes(&buffer), binary);

        buffer.drain(2);
        assert_eq!(logical_bytes(&buffer), &binary[2..]);
        buffer.drain(usize::MAX);
        assert_eq!(buffer.len(), 0);
        assert_eq!(buffer.as_bytes(), b"");
    }

    #[test]
    fn fixed_native_readln_stimuli_match_all_five_styles() {
        let mut any = Buffer::new();
        any.append(b"a\r");
        assert_line_bytes(&mut any, BufferLineEnding::EVBUFFER_EOL_ANY, Some(b"a"));
        any.append(b"\nb");
        assert_line_bytes(&mut any, BufferLineEnding::EVBUFFER_EOL_ANY, Some(b""));
        assert_line_bytes(&mut any, BufferLineEnding::EVBUFFER_EOL_ANY, None);
        assert_eq!(logical_bytes(&any), b"b");

        let mut crlf = Buffer::new();
        crlf.append(b"a\r");
        assert_line_bytes(&mut crlf, BufferLineEnding::EVBUFFER_EOL_CRLF, None);
        crlf.append(b"\nb\nrest");
        assert_line_bytes(&mut crlf, BufferLineEnding::EVBUFFER_EOL_CRLF, Some(b"a"));
        assert_line_bytes(&mut crlf, BufferLineEnding::EVBUFFER_EOL_CRLF, Some(b"b"));
        assert_line_bytes(&mut crlf, BufferLineEnding::EVBUFFER_EOL_CRLF, None);
        assert_eq!(logical_bytes(&crlf), b"rest");

        let mut strict = Buffer::new();
        strict.append(b"a\r");
        assert_line_bytes(&mut strict, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, None);
        strict.append(b"\nb\nc\r\nrest");
        assert_line_bytes(&mut strict, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, Some(b"a"));
        assert_line_bytes(&mut strict, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, Some(b"b\nc"));
        assert_line_bytes(&mut strict, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, None);
        assert_eq!(logical_bytes(&strict), b"rest");

        let mut lf = Buffer::new();
        lf.append(b"a\r");
        assert_line_bytes(&mut lf, BufferLineEnding::EVBUFFER_EOL_LF, None);
        lf.append(b"\nb\nrest");
        assert_line_bytes(&mut lf, BufferLineEnding::EVBUFFER_EOL_LF, Some(b"a\r"));
        assert_line_bytes(&mut lf, BufferLineEnding::EVBUFFER_EOL_LF, Some(b"b"));
        assert_line_bytes(&mut lf, BufferLineEnding::EVBUFFER_EOL_LF, None);
        assert_eq!(logical_bytes(&lf), b"rest");

        let mut nul = Buffer::new();
        nul.append(b"a");
        assert_line_bytes(&mut nul, BufferLineEnding::EVBUFFER_EOL_NUL, None);
        nul.append(&[0, b'b', 0, b'z']);
        assert_line_bytes(&mut nul, BufferLineEnding::EVBUFFER_EOL_NUL, Some(b"a"));
        assert_line_bytes(&mut nul, BufferLineEnding::EVBUFFER_EOL_NUL, Some(b"b"));
        assert_line_bytes(&mut nul, BufferLineEnding::EVBUFFER_EOL_NUL, None);
        assert_eq!(logical_bytes(&nul), b"z");
    }

    #[test]
    fn owned_byte_lines_preserve_bytes_and_all_five_eol_styles() {
        let mut any = Buffer::new();
        any.append(b"a\0b\r\nrest");
        assert_line_bytes(&mut any, BufferLineEnding::EVBUFFER_EOL_ANY, Some(b"a\0b"));
        assert_eq!(any.as_bytes(), b"rest");

        let mut crlf = Buffer::new();
        crlf.append(b"line\r");
        assert_line_bytes(&mut crlf, BufferLineEnding::EVBUFFER_EOL_CRLF, None);
        crlf.append(b"\nrest");
        assert_line_bytes(&mut crlf, BufferLineEnding::EVBUFFER_EOL_CRLF, Some(b"line"));
        assert_eq!(crlf.as_bytes(), b"rest");

        let mut strict = Buffer::new();
        strict.append(b"line\r");
        assert_line_bytes(&mut strict, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, None);
        strict.append(b"\nrest");
        assert_line_bytes(&mut strict, BufferLineEnding::EVBUFFER_EOL_CRLF_STRICT, Some(b"line"));
        assert_eq!(strict.as_bytes(), b"rest");

        let mut lf = Buffer::new();
        lf.append(b"a\0b\nrest");
        assert_line_bytes(&mut lf, BufferLineEnding::EVBUFFER_EOL_LF, Some(b"a\0b"));
        assert_eq!(lf.as_bytes(), b"rest");

        let mut nul = Buffer::new();
        nul.append(b"line\0rest");
        assert_line_bytes(&mut nul, BufferLineEnding::EVBUFFER_EOL_NUL, Some(b"line"));
        assert_eq!(nul.as_bytes(), b"rest");
    }

    #[test]
    fn owned_byte_line_returns_empty_vec_for_an_empty_line() {
        let mut buffer = Buffer::new();
        buffer.append(b"\nrest");

        let line = buffer
            .take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF)
            .expect("empty line was not returned");

        assert!(line.is_empty());
        assert_eq!(buffer.as_bytes(), b"rest");
    }

    #[test]
    fn any_style_consumes_the_current_complete_cr_lf_run() {
        let mut buffer = Buffer::new();
        buffer.append(b"line\r\n\n\rrest\n");
        assert_line_bytes(&mut buffer, BufferLineEnding::EVBUFFER_EOL_ANY, Some(b"line"));
        assert_eq!(logical_bytes(&buffer), b"rest\n");
        assert_line_bytes(&mut buffer, BufferLineEnding::EVBUFFER_EOL_ANY, Some(b"rest"));
        assert_eq!(buffer.len(), 0);
    }

    #[test]
    fn empty_line_has_nonnull_malloc_owned_storage() {
        let mut buffer = Buffer::new();
        buffer.append(b"\n");
        let line = buffer
            .take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF)
            .expect("empty line was not returned");
        assert!(line.is_empty());
        drop(line);
        assert_eq!(buffer.len(), 0);
    }

    #[test]
    fn raw_line_ownership_is_released_on_drop() {
        let mut buffer = Buffer::new();
        buffer.append(&[0xff, 0, 0x80, b'\n']);
        let line = buffer
            .take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF)
            .expect("line was not returned");
        assert_eq!(line.as_slice(), &[0xff, 0, 0x80]);
        drop(line);
    }

    #[test]
    fn append_compacts_when_reclaimed_prefix_covers_live_suffix() {
        let mut buffer = Buffer::new();
        buffer.append(&[b'a'; 64]);
        let capacity = buffer
            .storage
            .capacity();
        buffer.append(&vec![
            b'b';
            capacity
                - buffer
                    .storage
                    .len()
        ]);
        let mut expected = logical_bytes(&buffer).to_vec();

        let consumed = buffer
            .len()
            .div_ceil(2);
        buffer.drain(consumed);
        expected.drain(..consumed);
        let front = buffer.front;

        buffer.append(&[]);
        assert_eq!(buffer.front, front, "empty append compacted storage");

        buffer.append(&vec![b'c'; consumed]);
        expected.extend(std::iter::repeat_n(b'c', consumed));
        assert_eq!(buffer.front, 0, "worthwhile compaction did not run");
        assert_eq!(
            buffer
                .storage
                .len(),
            capacity
        );
        assert_eq!(
            buffer
                .storage
                .capacity(),
            capacity
        );
        assert_eq!(logical_bytes(&buffer), expected);
    }

    #[test]
    fn one_byte_churn_does_not_repeatedly_move_the_large_live_suffix() {
        const LARGE_LIVE_BYTES: usize = 64 * 1024;
        const CHURN_OPERATIONS: usize = 1024;

        let mut buffer = Buffer::new();
        buffer.append(&vec![b'a'; LARGE_LIVE_BYTES]);
        let initial_capacity = buffer
            .storage
            .capacity();
        buffer.append(&vec![b'a'; initial_capacity - buffer.len()]);
        let initial_len = buffer.len();
        let mut appended = Vec::with_capacity(CHURN_OPERATIONS);

        for step in 0..CHURN_OPERATIONS {
            let marker = (step % 251) as u8;
            buffer.drain(1);
            buffer.append(&[marker]);
            assert_eq!(buffer.front, step + 1, "one-byte churn compacted the live suffix");
            appended.push(marker);
        }

        assert_eq!(buffer.front, CHURN_OPERATIONS);
        assert!(
            buffer
                .storage
                .capacity()
                > initial_capacity
        );
        assert_eq!(buffer.len(), initial_len);
        assert!(
            logical_bytes(&buffer)[..initial_len - CHURN_OPERATIONS]
                .iter()
                .all(|byte| *byte == b'a')
        );
        assert_eq!(&logical_bytes(&buffer)[initial_len - CHURN_OPERATIONS..], appended);
    }

    #[test]
    fn full_drain_releases_storage_while_already_empty_drain_is_noop() {
        let mut buffer = Buffer::new();
        buffer.append(&[]);
        let empty_capacity = buffer
            .storage
            .capacity();
        assert!(empty_capacity > 0);
        buffer.drain(usize::MAX);
        assert_eq!(
            buffer
                .storage
                .capacity(),
            empty_capacity
        );

        buffer.append(b"data");
        buffer.drain(usize::MAX);
        assert_eq!(buffer.len(), 0);
        assert_eq!(buffer.front, 0);
        assert_eq!(
            buffer
                .storage
                .capacity(),
            0
        );

        buffer.append(b"reuse");
        assert_eq!(logical_bytes(&buffer), b"reuse");
    }
}
