use super::spec::Spec;

/// Borrows an output buffer or measures bytes when no buffer is present.
/// `length` excludes NUL; every committed write leaves room for that terminator.
/// Reusing this writer for measurement preserves composite bound checks without allocation.
pub(super) struct TimeWriter<'a> {
    output: Option<&'a mut [u8]>,
    length: usize,
}

/// A bounded write cannot fit its bytes and terminating NUL; prior writes remain committed.
pub(super) struct BufferFull;

impl<'a> TimeWriter<'a> {
    /// Borrows an optional output buffer with its already committed byte count.
    pub(crate) fn new(output: Option<&'a mut [u8]>, length: usize) -> Self {
        Self {
            output,
            length,
        }
    }

    /// Borrows the output slot for terminator writes and in-place case conversion.
    pub(crate) fn output_mut(&mut self) -> &mut Option<&'a mut [u8]> {
        &mut self.output
    }

    /// Returns the committed byte count, excluding the terminating NUL.
    pub(crate) fn length(&self) -> usize {
        self.length
    }

    /// Checks room for additional bytes and NUL without writing; measurement mode is unbounded.
    /// Returns `BufferFull` without changing the existing prefix or measured length.
    pub(super) fn reserve(&self, length: usize) -> std::result::Result<(), BufferFull> {
        if let Some(output) = &self.output
            && length >= output.len() - self.length
        {
            return Err(BufferFull);
        }
        Ok(())
    }

    /// Commits one padding run, or returns `BufferFull` before changing any of that run.
    pub(super) fn padding(&mut self, count: usize, byte: u8) -> std::result::Result<(), BufferFull> {
        self.reserve(count)?;
        if let Some(output) = &mut self.output {
            output[self.length..self.length + count].fill(byte);
        }
        self.length += count;
        Ok(())
    }

    /// Commits padded text as one bound-checked unit, using ASCII-only case conversion.
    /// Lowercase takes precedence over uppercase; `BufferFull` retains only previously committed bytes.
    pub(super) fn bytes(
        &mut self,
        bytes: &[u8],
        spec: Spec,
        lowercase: bool,
    ) -> std::result::Result<(), BufferFull> {
        let padding = spec
            .width
            .saturating_sub(bytes.len());
        self.reserve(padding + bytes.len())?;
        self.padding(padding, if spec.pad == b'0' { b'0' } else { b' ' })?;
        if let Some(output) = &mut self.output {
            let destination = &mut output[self.length..self.length + bytes.len()];
            destination.copy_from_slice(bytes);
            if lowercase {
                destination.make_ascii_lowercase();
            } else if spec.uppercase {
                destination.make_ascii_uppercase();
            }
        }
        self.length += bytes.len();
        Ok(())
    }

    /// Writes signed decimal bytes with glibc's numeric padding and commit boundaries.
    /// A zero-padded sign precedes zeroes; `BufferFull` can leave sign or space padding committed.
    pub(super) fn number(
        &mut self,
        value: i64,
        digits: usize,
        mut spec: Spec,
    ) -> std::result::Result<(), BufferFull> {
        let mut buffer = [0; 32];
        let mut start = buffer.len();
        let mut magnitude = value.unsigned_abs();
        loop {
            start -= 1;
            buffer[start] = b'0' + (magnitude % 10) as u8;
            magnitude /= 10;
            if magnitude == 0 {
                break;
            }
        }
        if value < 0 {
            start -= 1;
            buffer[start] = b'-';
        }
        let padding = digits.saturating_sub(buffer.len() - start);
        if spec.pad != b'-' && padding != 0 {
            if spec.pad == b'_' {
                self.padding(padding, b' ')?;
                spec.width = spec
                    .width
                    .saturating_sub(padding);
            } else {
                self.reserve(digits)?;
                if value < 0 {
                    self.bytes(b"-", Spec::default(), false)?;
                    start += 1;
                }
                self.padding(padding, b'0')?;
                spec.width = 0;
            }
        }
        self.bytes(&buffer[start..], spec, false)
    }
}
