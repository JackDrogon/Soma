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

use std::alloc::AllocError;
use std::collections::TryReserveError;
use std::ptr::NonNull;

use core::ffi::{VaList, c_char, c_int, c_void};

use crate::platform::libc_bindings::{free, malloc, vsnprintf};

use super::evbuffer_eol_style;

const MINIMUM_FORMAT_SPACE: usize = 64;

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
        self.storage.len() - self.front
    }

    /// Storage backing the buffer, including the drained front the buffer has
    /// not compacted away yet.
    #[cfg(any(test, soma_internal_resource_probe))]
    pub(crate) fn capacity(&self) -> usize {
        self.storage.capacity()
    }

    #[inline(always)]
    pub(crate) fn append(&mut self, bytes: &[u8]) -> Result<(), TryReserveError> {
        let required = if bytes.is_empty() && self.storage.capacity() == 0 {
            1
        } else {
            bytes.len()
        };
        self.try_reserve_append(required)?;
        if let [byte] = bytes {
            self.storage.push(*byte);
        } else {
            self.storage.extend_from_slice(bytes);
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

    /// `format` and every value in `arguments` must satisfy the C `vsnprintf`
    /// contract. The list is consumed synchronously and never retained. A
    /// negative formatter result is returned as `Ok(-1)` with libc's errno
    /// untouched; `Err` is reserved for storage growth failure.
    pub(super) unsafe fn append_vprintf(
        &mut self,
        format: *const c_char,
        arguments: VaList,
    ) -> Result<c_int, TryReserveError> {
        self.try_reserve_append(MINIMUM_FORMAT_SPACE)?;

        loop {
            let old_length = self.storage.len();
            let space = self.storage.capacity() - old_length;
            let output = unsafe {
                vsnprintf(
                    self.storage.as_mut_ptr().add(old_length).cast(),
                    space,
                    format,
                    arguments.clone(),
                )
            };
            if output < 0 {
                return Ok(-1);
            }

            let output_length = output as usize;
            if output_length < space {
                unsafe { self.storage.set_len(old_length + output_length) };
                return Ok(output);
            }
            self.try_reserve_append(output_length + 1)?;
        }
    }

    #[inline(always)]
    pub(super) fn try_reserve_append(&mut self, required: usize) -> Result<(), TryReserveError> {
        if required == 0 {
            return Ok(());
        }

        if self.storage.capacity() - self.storage.len() < required && self.front >= self.len() {
            let live_len = self.len();
            #[cfg(test)]
            {
                self.compacted_bytes = self.compacted_bytes.saturating_add(live_len);
            }
            self.storage.copy_within(self.front.., 0);
            self.storage.truncate(live_len);
            self.front = 0;
        }

        if self.storage.capacity() - self.storage.len() < required {
            self.fail_growth_if_requested()?;
            self.storage.try_reserve(required)?;
        }
        Ok(())
    }

    /// Commits bytes after a successful reservation of at least this length.
    /// No intervening mutation may consume that reservation; this keeps the
    /// post-read commit infallible without allocating after destructive I/O.
    pub(super) fn append_reserved(&mut self, bytes: &[u8]) {
        self.storage.extend_from_slice(bytes);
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
        let length = self.pullup(size)?.len();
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

    pub(super) fn read_line(
        &mut self,
        style: evbuffer_eol_style,
    ) -> Result<Option<OwnedLine>, AllocError> {
        let Some(bounds) = find_line_bounds(self.as_bytes(), style) else {
            return Ok(None);
        };

        if self.line_allocation_failure_requested() {
            return Err(AllocError);
        }
        let allocation_length = bounds.line_length.checked_add(1).ok_or(AllocError)?;
        let pointer = NonNull::new(unsafe { malloc(allocation_length) }.cast::<c_char>())
            .ok_or(AllocError)?;
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.as_bytes().as_ptr(),
                pointer.cast::<u8>().as_ptr(),
                bounds.line_length,
            );
            pointer.add(bounds.line_length).write(0);
        }

        self.drain(bounds.consumed_length);
        Ok(Some(OwnedLine {
            pointer,
            length: bounds.line_length,
        }))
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

pub(super) struct OwnedLine {
    pointer: NonNull<c_char>,
    length: usize,
}

impl OwnedLine {
    pub(super) fn len(&self) -> usize {
        self.length
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.pointer.cast::<u8>().as_ptr(), self.length) }
    }

    pub(super) fn as_ptr(&self) -> *const c_char {
        self.pointer.as_ptr()
    }

    /// Transfers ownership to a C caller, which must release the pointer with
    /// the canonical `libc_bindings::free`.
    pub(super) fn into_raw(self) -> (*mut c_char, usize) {
        let line = std::mem::ManuallyDrop::new(self);
        (line.pointer.as_ptr(), line.length)
    }
}

impl Drop for OwnedLine {
    fn drop(&mut self) {
        unsafe { free(self.pointer.as_ptr().cast::<c_void>()) };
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
        let lf = bytes.iter().position(|byte| *byte == b'\n')?;
        return if lf != 0 && bytes[lf - 1] == b'\r' {
            Some((lf - 1, 2))
        } else {
            Some((lf, 1))
        };
    }
    if style == evbuffer_eol_style::EVBUFFER_EOL_CRLF_STRICT {
        let start = bytes.windows(2).position(|pair| pair == b"\r\n")?;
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
#[path = "buffer_tests.rs"]
mod tests;
