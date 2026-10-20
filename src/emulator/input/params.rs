//! Bounded ESC/CSI/DCS byte collectors and parameter splitting from tmux `input.c`.

use crate::log_debug;
use crate::platform::log::LogBytes;
use crate::text::strtonum;

/// Three intermediates, 63 parameter bytes and fewer than 24 split values, as in tmux.
const INTERMEDIATES_LIMIT: usize = 3;
const PARAMETER_BYTES_LIMIT: usize = 63;
const PARAMS_LIMIT: usize = 24;

/// One owned split parameter, mirroring tmux `struct input_param`.
/// Numeric values are bounded by INT_MAX; colon-delimited SGR fields retain their bytes.
pub(in crate::emulator::input) enum InputParam {
    Missing,
    Number(u32),
    String(Vec<u8>),
}

/// Port of `input_get()`: missing fields use `default`, numeric fields respect `minimum`,
/// and colon-delimited sub-parameters return `None` rather than a numeric value.
pub(in crate::emulator::input) fn param_value(
    params: &[InputParam],
    index: usize,
    minimum: u32,
    default: Option<u32>,
) -> Option<u32> {
    match params.get(index) {
        None | Some(InputParam::Missing) => default,
        Some(InputParam::String(_)) => None,
        Some(InputParam::Number(number)) => Some((*number).max(minimum)),
    }
}

/// Owns bytes for one sequence, refusing bytes past `LIMIT` like tmux's fixed arrays.
/// The vector length never exceeds the payload bound; no C-string terminator is stored.
#[derive(Default)]
struct SequenceBytes<const LIMIT: usize> {
    bytes: Vec<u8>,
}

impl<const LIMIT: usize> SequenceBytes<LIMIT> {
    /// Appends `byte`, or returns false without changing the bytes when the bound is reached.
    fn push(&mut self, byte: u8) -> bool {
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

    fn clear(&mut self) {
        self.bytes
            .clear();
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Owns CSI/DCS intermediates, raw parameters and the last split parameter list.
/// Mirrors the parameter fields of tmux `struct input_ctx`, retaining their bounds across reads.
#[derive(Default)]
pub(in crate::emulator::input) struct InputParams {
    intermediates: SequenceBytes<INTERMEDIATES_LIMIT>,
    bytes: SequenceBytes<PARAMETER_BYTES_LIMIT>,
    values: Vec<InputParam>,
}

impl InputParams {
    /// Starts a new sequence without releasing byte capacity or the previous split values.
    /// The split list is replaced only by `split()`, as in tmux `input_clear()`.
    pub(in crate::emulator::input) fn clear(&mut self) {
        self.intermediates
            .clear();
        self.bytes
            .clear();
    }

    /// Collects a byte as in tmux `input_intermediate()`; false leaves a full collector unchanged.
    pub(in crate::emulator::input) fn collect_intermediate(&mut self, byte: u8) -> bool {
        self.intermediates
            .push(byte)
    }

    /// Collects a byte as in tmux `input_parameter()`; false leaves a full collector unchanged.
    pub(in crate::emulator::input) fn collect_parameter(&mut self, byte: u8) -> bool {
        self.bytes
            .push(byte)
    }

    /// Collected intermediate bytes for the current sequence, without a C terminator.
    pub(in crate::emulator::input) fn intermediates(&self) -> &[u8] {
        self.intermediates
            .as_bytes()
    }

    /// Raw parameter bytes before splitting, retained until the next sequence is cleared.
    pub(in crate::emulator::input) fn bytes(&self) -> &[u8] {
        self.bytes
            .as_bytes()
    }

    /// Last split values; dispatch may use them only after `split()` succeeds.
    pub(in crate::emulator::input) fn as_slice(&self) -> &[InputParam] {
        &self.values
    }

    /// Port of `input_split()`: replaces the split list and logs accepted fields in order.
    /// Returns false for invalid numbers, numbers past INT_MAX or a list reaching 24 entries;
    /// the partial list remains stored, but the caller must discard the sequence.
    pub(in crate::emulator::input) fn split(&mut self) -> bool {
        self.values
            .clear();
        if self
            .bytes
            .as_bytes()
            .is_empty()
        {
            return true;
        }
        for field in self
            .bytes
            .as_bytes()
            .split(|&byte| byte == b';')
        {
            let param = if field.is_empty() {
                InputParam::Missing
            } else if field.contains(&b':') {
                InputParam::String(field.to_vec())
            } else {
                match strtonum(field, 0, i64::from(i32::MAX)) {
                    Ok(number) => InputParam::Number(number as u32),
                    Err(_) => return false,
                }
            };
            self.values
                .push(param);
            if self
                .values
                .len()
                == PARAMS_LIMIT
            {
                return false;
            }
        }
        for (index, param) in self
            .values
            .iter()
            .enumerate()
        {
            match param {
                InputParam::Missing => log_debug!("parameter {index}: missing"),
                InputParam::String(text) => {
                    log_debug!("parameter {index}: string {}", LogBytes::new(text));
                }
                InputParam::Number(number) => {
                    log_debug!("parameter {index}: number {number}");
                }
            }
        }
        true
    }

    /// Missing values use `default`, sub-parameters have no numeric value, and numbers respect `minimum`.
    #[inline]
    pub(in crate::emulator::input) fn get(
        &self,
        index: usize,
        minimum: u32,
        default: Option<u32>,
    ) -> Option<u32> {
        param_value(&self.values, index, minimum, default)
    }

    /// The count taken by cursor and editing sequences; sub-parameters have no count.
    pub(in crate::emulator::input) fn count(&self) -> Option<u32> {
        self.get(0, 1, Some(1))
    }
}

#[cfg(test)]
mod tests {
    mod sequence_bytes {
        use super::super::SequenceBytes;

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

    mod splitting {
        use super::super::*;

        /// A collected parameter string without a final dispatch byte.
        fn collected(bytes: &[u8]) -> InputParams {
            let mut params = InputParams::default();
            for &byte in bytes {
                assert!(params.collect_parameter(byte), "parameter byte {byte} exceeded the fixture bound");
            }
            params
        }

        /// Given missing, numeric and colon fields, when split, then defaults and sub-parameters stay distinct.
        #[test]
        fn missing_values_and_sub_parameters_stay_distinct() {
            // Given
            let mut params = collected(b";0;38:5:9");
            // When
            let accepted = params.split();
            // Then
            assert!(accepted, "valid fields were refused");
            assert_eq!(params.get(0, 1, Some(7)), Some(7), "a missing field lost its default");
            assert_eq!(params.get(1, 1, Some(7)), Some(1), "a numeric field ignored its minimum");
            assert_eq!(params.get(2, 1, Some(7)), None, "sub-parameters became a number");
            assert_eq!(params.get(3, 1, Some(7)), Some(7), "an absent field lost its default");
        }

        /// Given INT_MAX or its successor, when split, then only the in-range number is accepted.
        #[test]
        fn integer_overflow_refuses_the_sequence() {
            // Given
            let mut maximum = collected(b"2147483647");
            let mut overflow = collected(b"2147483648");
            // When / Then
            assert!(maximum.split(), "INT_MAX was refused");
            assert_eq!(maximum.get(0, 1, Some(1)), Some(i32::MAX as u32), "INT_MAX changed");
            assert!(!overflow.split(), "a number past INT_MAX was accepted");
        }

        /// Given lists on either side of the bound, when split, then reaching the last slot discards the list.
        #[test]
        fn reaching_twenty_four_parameters_refuses_the_sequence() {
            // Given
            let mut accepted = collected(&[b';'; PARAMS_LIMIT - 2]);
            let mut refused = collected(&[b';'; PARAMS_LIMIT - 1]);
            // When / Then
            assert!(accepted.split(), "23 fields were refused");
            assert!(!refused.split(), "24 fields were accepted");
        }
    }
}
