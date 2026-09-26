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
//! This isolated slice has no C buffer handle or production event wiring.
//! Token/handle allocation and translation into C facade results belong to a
//! later integration slice.

use std::collections::TryReserveError;

use super::evbuffer_eol_style;

#[derive(Default)]
pub(crate) struct Buffer {
    storage: Vec<u8>,
    front: usize,
    #[cfg(test)]
    compacted_bytes: usize,
    #[cfg(test)]
    fail_next_growth: bool,
    #[cfg(test)]
    fail_next_line_allocation: bool,
}

impl Buffer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn len(&self) -> usize {
        self.storage
            .len()
            - self.front
    }

    /// Storage backing the buffer, including the drained front the buffer has
    /// not compacted away yet.
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn capacity(&self) -> usize {
        self.storage
            .capacity()
    }

    #[inline(always)]
    pub(crate) fn append(&mut self, bytes: &[u8]) -> Result<(), TryReserveError> {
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
        self.try_reserve_append(required)?;
        if let [byte] = bytes {
            self.storage
                .push(*byte);
        } else {
            self.storage
                .extend_from_slice(bytes);
        }
        Ok(())
    }

    pub(super) fn append_buffer(&mut self, source: &mut Self) -> Result<(), TryReserveError> {
        if source.len() == 0 {
            return Ok(());
        }
        if self.len() == 0 {
            self.storage = std::mem::take(&mut source.storage);
            self.front = std::mem::take(&mut source.front);
            return Ok(());
        }

        self.append(source.as_bytes())?;
        source.drain(usize::MAX);
        Ok(())
    }

    #[inline(always)]
    pub(super) fn try_reserve_append(&mut self, required: usize) -> Result<(), TryReserveError> {
        if required == 0 {
            return Ok(());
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
            #[cfg(test)]
            {
                self.compacted_bytes = self
                    .compacted_bytes
                    .saturating_add(live_len);
            }
            self.storage
                .copy_within(self.front.., 0);
            self.storage
                .truncate(live_len);
            self.front = 0;
        }

        if self
            .storage
            .capacity()
            - self
                .storage
                .len()
            < required
        {
            self.fail_growth_if_requested()?;
            self.storage
                .try_reserve(required)?;
        }
        Ok(())
    }

    /// Commits bytes after a successful reservation of at least this length.
    /// No intervening mutation may consume that reservation; this keeps the
    /// post-read commit infallible without allocating after destructive I/O.
    pub(super) fn append_reserved(&mut self, bytes: &[u8]) {
        self.storage
            .extend_from_slice(bytes);
    }

    pub(super) fn pullup(&self, size: isize) -> Option<&[u8]> {
        let available = self.len();
        let requested = if size < 0 {
            available
        } else {
            usize::try_from(size).ok()?
        };
        if requested == 0 || requested > available {
            return None;
        }
        Some(&self.as_bytes()[..requested])
    }

    pub(super) fn pullup_mut(&mut self, size: isize) -> Option<&mut [u8]> {
        let length = self
            .pullup(size)?
            .len();
        Some(&mut self.storage[self.front..self.front + length])
    }

    pub(crate) fn drain(&mut self, length: usize) {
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

    /// Returns the next complete line as Rust-owned bytes. Allocation failure
    /// leaves both the line and its terminator in the buffer.
    pub(crate) fn take_line_bytes(
        &mut self,
        style: evbuffer_eol_style,
    ) -> Result<Option<Vec<u8>>, TryReserveError> {
        let Some(bounds) = find_line_bounds(self.as_bytes(), style) else {
            return Ok(None);
        };

        let mut line = Vec::new();
        #[cfg(test)]
        if self.line_allocation_failure_requested() {
            return Err(capacity_overflow());
        }
        line.try_reserve_exact(bounds.line_length)?;
        line.extend_from_slice(&self.as_bytes()[..bounds.line_length]);

        self.drain(bounds.consumed_length);
        Ok(Some(line))
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.storage[self.front..]
    }

    fn fail_growth_if_requested(&mut self) -> Result<(), TryReserveError> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_growth) {
            return Err(capacity_overflow());
        }
        Ok(())
    }

    fn line_allocation_failure_requested(&mut self) -> bool {
        #[cfg(test)]
        {
            return std::mem::take(&mut self.fail_next_line_allocation);
        }
        #[cfg(not(test))]
        false
    }

    #[cfg(test)]
    fn fail_next_growth_for_test(&mut self) {
        self.fail_next_growth = true;
    }

    #[cfg(test)]
    fn fail_next_line_allocation_for_test(&mut self) {
        self.fail_next_line_allocation = true;
    }
}

struct LineBounds {
    line_length: usize,
    consumed_length: usize,
}

fn find_line_bounds(bytes: &[u8], style: evbuffer_eol_style) -> Option<LineBounds> {
    let (line_length, terminator_length) = find_eol(bytes, style)?;
    Some(LineBounds {
        line_length,
        consumed_length: line_length + terminator_length,
    })
}

fn find_eol(bytes: &[u8], style: evbuffer_eol_style) -> Option<(usize, usize)> {
    if style == evbuffer_eol_style::EVBUFFER_EOL_ANY {
        let start = bytes
            .iter()
            .position(|byte| matches!(byte, b'\r' | b'\n'))?;
        let length = bytes[start..]
            .iter()
            .take_while(|byte| matches!(byte, b'\r' | b'\n'))
            .count();
        return Some((start, length));
    }
    if style == evbuffer_eol_style::EVBUFFER_EOL_CRLF {
        let lf = bytes
            .iter()
            .position(|byte| *byte == b'\n')?;
        return if lf != 0 && bytes[lf - 1] == b'\r' {
            Some((lf - 1, 2))
        } else {
            Some((lf, 1))
        };
    }
    if style == evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT {
        let start = bytes
            .windows(2)
            .position(|pair| pair == b"\r\n")?;
        return Some((start, 2));
    }
    if style == evbuffer_eol_style::EVBUFFER_EOL_LF {
        return bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|start| (start, 1));
    }
    if style == evbuffer_eol_style::EVBUFFER_EOL_NUL {
        return bytes
            .iter()
            .position(|byte| *byte == 0)
            .map(|start| (start, 1));
    }
    None
}

#[cfg(test)]
fn capacity_overflow() -> TryReserveError {
    Vec::<u8>::new()
        .try_reserve(usize::MAX)
        .expect_err("usize::MAX unexpectedly fit in a Vec")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logical_bytes(buffer: &Buffer) -> &[u8] {
        if buffer.len() == 0 {
            &[]
        } else {
            buffer
                .pullup(-1)
                .expect("nonempty buffer did not pull up")
        }
    }

    fn assert_line_bytes(buffer: &mut Buffer, style: evbuffer_eol_style, expected: Option<&[u8]>) {
        let actual = buffer
            .take_line_bytes(style)
            .expect("line allocation failed");
        assert_eq!(actual.as_deref(), expected);
    }

    #[test]
    fn empty_buffer_and_native_pullup_size_rules() {
        let mut buffer = Buffer::new();
        assert_eq!(buffer.len(), 0);
        assert_eq!(buffer.pullup(-1), None);
        assert_eq!(buffer.pullup(-9), None);
        assert_eq!(buffer.pullup(0), None);
        assert_eq!(buffer.pullup(1), None);

        buffer
            .append(b"abc")
            .expect("append failed");
        assert_eq!(buffer.pullup(-1), Some(&b"abc"[..]));
        assert_eq!(buffer.pullup(-9), Some(&b"abc"[..]));
        assert_eq!(buffer.pullup(1), Some(&b"a"[..]));
        assert_eq!(buffer.pullup(3), Some(&b"abc"[..]));
        assert_eq!(buffer.pullup(4), None);
        assert_eq!(buffer.pullup(0), None);
        drop(buffer);
    }

    #[test]
    fn append_and_clamped_drain_preserve_binary_bytes() {
        let mut buffer = Buffer::new();
        let binary = [0, 0xff, b'x', 0x80, b'\n'];
        buffer
            .append(&binary[..2])
            .expect("first append failed");
        buffer
            .append(&binary[2..])
            .expect("second append failed");
        assert_eq!(buffer.len(), binary.len());
        assert_eq!(logical_bytes(&buffer), binary);

        buffer.drain(2);
        assert_eq!(logical_bytes(&buffer), &binary[2..]);
        buffer.drain(usize::MAX);
        assert_eq!(buffer.len(), 0);
        assert_eq!(buffer.pullup(-1), None);
    }

    #[test]
    fn fixed_native_readln_stimuli_match_all_five_styles() {
        let mut any = Buffer::new();
        any.append(b"a\r")
            .expect("ANY fragment 1 failed");
        assert_line_bytes(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b"a"));
        any.append(b"\nb")
            .expect("ANY fragment 2 failed");
        assert_line_bytes(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b""));
        assert_line_bytes(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, None);
        assert_eq!(logical_bytes(&any), b"b");

        let mut crlf = Buffer::new();
        crlf.append(b"a\r")
            .expect("CRLF fragment 1 failed");
        assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
        crlf.append(b"\nb\nrest")
            .expect("CRLF fragment 2 failed");
        assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, Some(b"a"));
        assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, Some(b"b"));
        assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
        assert_eq!(logical_bytes(&crlf), b"rest");

        let mut strict = Buffer::new();
        strict
            .append(b"a\r")
            .expect("STRICT fragment 1 failed");
        assert_line_bytes(&mut strict, evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT, None);
        strict
            .append(b"\nb\nc\r\nrest")
            .expect("STRICT fragment 2 failed");
        assert_line_bytes(&mut strict, evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT, Some(b"a"));
        assert_line_bytes(&mut strict, evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT, Some(b"b\nc"));
        assert_line_bytes(&mut strict, evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT, None);
        assert_eq!(logical_bytes(&strict), b"rest");

        let mut lf = Buffer::new();
        lf.append(b"a\r")
            .expect("LF fragment 1 failed");
        assert_line_bytes(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, None);
        lf.append(b"\nb\nrest")
            .expect("LF fragment 2 failed");
        assert_line_bytes(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"a\r"));
        assert_line_bytes(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"b"));
        assert_line_bytes(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, None);
        assert_eq!(logical_bytes(&lf), b"rest");

        let mut nul = Buffer::new();
        nul.append(b"a")
            .expect("NUL fragment 1 failed");
        assert_line_bytes(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, None);
        nul.append(&[0, b'b', 0, b'z'])
            .expect("NUL fragment 2 failed");
        assert_line_bytes(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, Some(b"a"));
        assert_line_bytes(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, Some(b"b"));
        assert_line_bytes(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, None);
        assert_eq!(logical_bytes(&nul), b"z");
    }

    #[test]
    fn owned_byte_lines_preserve_bytes_and_all_five_eol_styles() {
        let mut any = Buffer::new();
        any.append(b"a\0b\r\nrest")
            .expect("ANY append failed");
        assert_line_bytes(&mut any, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b"a\0b"));
        assert_eq!(any.as_bytes(), b"rest");

        let mut crlf = Buffer::new();
        crlf.append(b"line\r")
            .expect("CRLF fragment 1 failed");
        assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, None);
        crlf.append(b"\nrest")
            .expect("CRLF fragment 2 failed");
        assert_line_bytes(&mut crlf, evbuffer_eol_style::EVBUFFER_EOL_CRLF, Some(b"line"));
        assert_eq!(crlf.as_bytes(), b"rest");

        let mut strict = Buffer::new();
        strict
            .append(b"line\r")
            .expect("STRICT fragment 1 failed");
        assert_line_bytes(&mut strict, evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT, None);
        strict
            .append(b"\nrest")
            .expect("STRICT fragment 2 failed");
        assert_line_bytes(&mut strict, evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT, Some(b"line"));
        assert_eq!(strict.as_bytes(), b"rest");

        let mut lf = Buffer::new();
        lf.append(b"a\0b\nrest")
            .expect("LF append failed");
        assert_line_bytes(&mut lf, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"a\0b"));
        assert_eq!(lf.as_bytes(), b"rest");

        let mut nul = Buffer::new();
        nul.append(b"line\0rest")
            .expect("NUL append failed");
        assert_line_bytes(&mut nul, evbuffer_eol_style::EVBUFFER_EOL_NUL, Some(b"line"));
        assert_eq!(nul.as_bytes(), b"rest");
    }

    #[test]
    fn owned_byte_line_returns_empty_vec_for_an_empty_line() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"\nrest")
            .expect("append failed");

        let line = buffer
            .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
            .expect("line allocation failed")
            .expect("empty line was not returned");

        assert!(line.is_empty());
        assert_eq!(buffer.as_bytes(), b"rest");
    }

    #[test]
    fn owned_byte_line_allocation_failure_leaves_buffer_unchanged() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"xxline\0bytes\nrest")
            .expect("append failed");
        buffer.drain(2);
        let before = buffer
            .as_bytes()
            .to_vec();

        buffer.fail_next_line_allocation_for_test();
        assert!(
            buffer
                .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
                .is_err()
        );
        assert_eq!(buffer.as_bytes(), before);

        assert_line_bytes(&mut buffer, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"line\0bytes"));
        assert_eq!(buffer.as_bytes(), b"rest");
    }

    #[test]
    fn any_style_consumes_the_current_complete_cr_lf_run() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"line\r\n\n\rrest\n")
            .expect("append failed");
        assert_line_bytes(&mut buffer, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b"line"));
        assert_eq!(logical_bytes(&buffer), b"rest\n");
        assert_line_bytes(&mut buffer, evbuffer_eol_style::EVBUFFER_EOL_ANY, Some(b"rest"));
        assert_eq!(buffer.len(), 0);
    }

    #[test]
    fn unknown_eol_style_does_not_consume_bytes() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"line\nrest")
            .expect("append failed");
        assert_line_bytes(&mut buffer, evbuffer_eol_style(99), None);
        assert_eq!(logical_bytes(&buffer), b"line\nrest");
    }

    #[test]
    fn empty_line_has_nonnull_malloc_owned_storage() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"\n")
            .expect("append failed");
        let line = buffer
            .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
            .expect("line allocation failed")
            .expect("empty line was not returned");
        assert!(line.is_empty());
        drop(line);
        assert_eq!(buffer.len(), 0);
    }

    #[test]
    fn raw_line_ownership_can_be_released_with_c_free() {
        let mut buffer = Buffer::new();
        buffer
            .append(&[0xff, 0, 0x80, b'\n'])
            .expect("append failed");
        let line = buffer
            .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
            .expect("line allocation failed")
            .expect("line was not returned");
        assert_eq!(line.as_slice(), &[0xff, 0, 0x80]);
        drop(line);
    }

    #[test]
    fn append_growth_failures_preserve_logical_contents() {
        let mut fresh = Buffer::new();
        fresh.fail_next_growth_for_test();
        assert!(
            fresh
                .append(&[])
                .is_err()
        );
        assert_eq!(fresh.len(), 0);
        assert_eq!(
            fresh
                .storage
                .capacity(),
            0
        );

        let mut buffer = Buffer::new();
        buffer
            .append(b"abc")
            .expect("initial append failed");
        buffer.drain(1);
        let before = logical_bytes(&buffer).to_vec();
        let growth = vec![
            b'x';
            buffer
                .storage
                .capacity()
                + 1
        ];
        buffer.fail_next_growth_for_test();
        assert!(
            buffer
                .append(&growth)
                .is_err()
        );
        assert_eq!(logical_bytes(&buffer), before);
    }

    #[test]
    fn line_allocation_failure_preserves_complete_line_and_terminator() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"line\nrest")
            .expect("append failed");
        buffer.fail_next_line_allocation_for_test();
        assert!(
            buffer
                .take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)
                .is_err()
        );
        assert_eq!(logical_bytes(&buffer), b"line\nrest");
        assert_line_bytes(&mut buffer, evbuffer_eol_style::EVBUFFER_EOL_LF, Some(b"line"));
        assert_eq!(logical_bytes(&buffer), b"rest");
    }

    #[test]
    fn append_compacts_when_reclaimed_prefix_covers_live_suffix() {
        let mut buffer = Buffer::new();
        buffer
            .append(&[b'a'; 64])
            .expect("initial append failed");
        let capacity = buffer
            .storage
            .capacity();
        buffer
            .append(&vec![
                b'b';
                capacity
                    - buffer
                        .storage
                        .len()
            ])
            .expect("capacity fill failed");
        let mut expected = logical_bytes(&buffer).to_vec();

        let consumed = buffer
            .len()
            .div_ceil(2);
        buffer.drain(consumed);
        expected.drain(..consumed);
        let front = buffer.front;

        buffer
            .append(&[])
            .expect("empty append failed");
        assert_eq!(buffer.front, front, "empty append compacted storage");

        buffer
            .append(&vec![b'c'; consumed])
            .expect("replacement append failed");
        expected.extend(std::iter::repeat_n(b'c', consumed));
        assert_eq!(buffer.front, 0, "worthwhile compaction did not run");
        assert_eq!(buffer.compacted_bytes, capacity - consumed);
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
        buffer
            .append(&vec![b'a'; LARGE_LIVE_BYTES])
            .expect("initial append failed");
        let initial_capacity = buffer
            .storage
            .capacity();
        buffer
            .append(&vec![b'a'; initial_capacity - buffer.len()])
            .expect("capacity fill failed");
        let initial_len = buffer.len();
        let mut appended = Vec::with_capacity(CHURN_OPERATIONS);

        for step in 0..CHURN_OPERATIONS {
            let marker = (step % 251) as u8;
            buffer.drain(1);
            buffer
                .append(&[marker])
                .expect("one-byte append failed");
            appended.push(marker);
        }

        assert_eq!(buffer.compacted_bytes, 0, "one-byte churn moved {} suffix bytes", buffer.compacted_bytes);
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
        buffer
            .append(&[])
            .expect("fresh empty append failed");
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

        buffer
            .append(b"data")
            .expect("data append failed");
        buffer.drain(usize::MAX);
        assert_eq!(buffer.len(), 0);
        assert_eq!(buffer.front, 0);
        assert_eq!(
            buffer
                .storage
                .capacity(),
            0
        );

        buffer
            .append(b"reuse")
            .expect("reuse append failed");
        assert_eq!(logical_bytes(&buffer), b"reuse");
    }

    #[test]
    fn append_buffer_handles_empty_and_consumed_sources() {
        let mut destination = Buffer::new();
        destination
            .append(b"DST")
            .expect("destination append failed");
        let mut empty = Buffer::new();
        destination
            .append_buffer(&mut empty)
            .expect("empty move failed");
        assert_eq!(logical_bytes(&destination), b"DST");
        assert_eq!(empty.len(), 0);

        let mut source = Buffer::new();
        source
            .append(b"xxSRC")
            .expect("source append failed");
        source.drain(2);
        destination.drain(1);
        destination
            .append_buffer(&mut source)
            .expect("nonempty move failed");
        assert_eq!(logical_bytes(&destination), b"STSRC");
        assert_eq!(source.len(), 0);
        assert_eq!(source.pullup(-1), None);
    }

    #[test]
    fn reserved_read_commit_keeps_storage_and_consumed_prefix() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"old-live")
            .expect("initial append failed");
        buffer.drain(4);
        buffer
            .try_reserve_append(16)
            .expect("read reservation failed");
        let pointer = buffer
            .storage
            .as_ptr();
        let capacity = buffer
            .storage
            .capacity();
        buffer.fail_next_growth_for_test();
        buffer.append_reserved(b"\0new\xff");
        assert_eq!(buffer.as_bytes(), b"live\0new\xff");
        assert_eq!(
            buffer
                .storage
                .as_ptr(),
            pointer
        );
        assert_eq!(
            buffer
                .storage
                .capacity(),
            capacity
        );
        assert!(buffer.fail_next_growth);
    }

    #[test]
    fn mutable_pullup_uses_the_same_range_rules_and_changes_live_bytes() {
        let mut buffer = Buffer::new();
        buffer
            .append(b"xxdata")
            .expect("initial append failed");
        buffer.drain(2);
        assert!(
            buffer
                .pullup_mut(0)
                .is_none()
        );
        assert!(
            buffer
                .pullup_mut(5)
                .is_none()
        );
        buffer
            .pullup_mut(-1)
            .expect("missing mutable view")[0] = b'D';
        assert_eq!(buffer.as_bytes(), b"Data");
    }

    #[test]
    fn append_buffer_transfers_storage_to_empty_destination() {
        let mut source = Buffer::new();
        source
            .append(b"xxSRC")
            .expect("source append failed");
        source.drain(2);
        let source_pointer = source
            .storage
            .as_ptr();
        let source_capacity = source
            .storage
            .capacity();
        let source_front = source.front;

        let mut destination = Buffer::new();
        destination
            .append(&[])
            .expect("empty reservation failed");
        destination
            .append_buffer(&mut source)
            .expect("storage transfer failed");

        assert_eq!(logical_bytes(&destination), b"SRC");
        assert_eq!(
            destination
                .storage
                .as_ptr(),
            source_pointer
        );
        assert_eq!(
            destination
                .storage
                .capacity(),
            source_capacity
        );
        assert_eq!(destination.front, source_front);
        assert_eq!(source.len(), 0);
        assert_eq!(source.front, 0);
    }

    #[test]
    fn append_buffer_growth_failure_preserves_both_logical_buffers() {
        let mut destination = Buffer::new();
        destination
            .append(b"DST")
            .expect("destination append failed");
        destination
            .storage
            .shrink_to_fit();
        assert_eq!(
            destination
                .storage
                .capacity(),
            destination
                .storage
                .len()
        );

        let mut source = Buffer::new();
        source
            .append(b"xxSRC")
            .expect("source append failed");
        source.drain(2);
        let destination_before = logical_bytes(&destination).to_vec();
        let source_before = logical_bytes(&source).to_vec();

        destination.fail_next_growth_for_test();
        assert!(
            destination
                .append_buffer(&mut source)
                .is_err()
        );
        assert_eq!(logical_bytes(&destination), destination_before);
        assert_eq!(logical_bytes(&source), source_before);
    }
}
