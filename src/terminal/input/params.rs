use super::sequence_bytes::SequenceBytes;
use super::{INT_MAX, LogBytes, strtonum};

/// Three intermediates, 63 parameter bytes and fewer than 24 split values, as in tmux.
const INTERMEDIATES_LIMIT: usize = 3;
const PARAMETER_BYTES_LIMIT: usize = 63;
const PARAMS_LIMIT: usize = 24;

/// A missing or numeric CSI parameter, or the bytes of its SGR sub-parameters.
pub(super) enum InputParam {
    Missing,
    Number(i32),
    String(Vec<u8>),
}

/// CSI/DCS intermediates, raw parameters and the last split parameter list.
#[derive(Default)]
pub(super) struct InputParams {
    intermediates: SequenceBytes<INTERMEDIATES_LIMIT>,
    bytes: SequenceBytes<PARAMETER_BYTES_LIMIT>,
    values: Vec<InputParam>,
}

impl InputParams {
    pub(super) fn clear(&mut self) {
        self.intermediates
            .clear();
        self.bytes
            .clear();
    }

    pub(super) fn collect_intermediate(&mut self, byte: u8) -> bool {
        self.intermediates
            .push(byte)
    }

    pub(super) fn collect_parameter(&mut self, byte: u8) -> bool {
        self.bytes
            .push(byte)
    }

    pub(super) fn intermediates(&self) -> &[u8] {
        self.intermediates
            .as_bytes()
    }

    pub(super) fn bytes(&self) -> &[u8] {
        self.bytes
            .as_bytes()
    }

    pub(super) fn as_slice(&self) -> &[InputParam] {
        &self.values
    }

    /// Splits at `;`; a number past INT_MAX or a list reaching 24 entries drops the sequence.
    pub(super) fn split(&mut self) -> bool {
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
                match strtonum(field, 0, i64::from(INT_MAX)) {
                    Ok(number) => InputParam::Number(number as i32),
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
                InputParam::Missing => crate::log_debug!("parameter {index}: missing"),
                InputParam::String(text) => {
                    crate::log_debug!("parameter {index}: string {}", LogBytes(text));
                }
                InputParam::Number(number) => {
                    crate::log_debug!("parameter {index}: number {number}");
                }
            }
        }
        true
    }

    /// Missing values use `default`, sub-parameters use -1, and numbers respect `minimum`.
    #[inline]
    pub(super) fn get(&self, index: usize, minimum: i32, default: i32) -> i32 {
        param_value(&self.values, index, minimum, default)
    }

    /// The count taken by cursor and editing sequences; sub-parameters have no count.
    pub(super) fn count(&self) -> Option<u32> {
        match self.get(0, 1, 1) {
            -1 => None,
            count => Some(count as u32),
        }
    }
}

/// The value of a parameter, or the default when it is missing.
pub(super) fn param_value(params: &[InputParam], index: usize, minimum: i32, default: i32) -> i32 {
    match params.get(index) {
        None | Some(InputParam::Missing) => default,
        Some(InputParam::String(_)) => -1,
        Some(InputParam::Number(number)) => (*number).max(minimum),
    }
}

#[cfg(test)]
mod tests {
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
        fn missing_values_and_sub_parameters_keep_their_sentinels() {
            // Given
            let mut params = collected(b";0;38:5:9");
            // When
            let accepted = params.split();
            // Then
            assert!(accepted, "valid fields were refused");
            assert_eq!(params.get(0, 1, 7), 7, "a missing field lost its default");
            assert_eq!(params.get(1, 1, 7), 1, "a numeric field ignored its minimum");
            assert_eq!(params.get(2, 1, 7), -1, "sub-parameters became a number");
            assert_eq!(params.get(3, 1, 7), 7, "an absent field lost its default");
        }

        /// Given INT_MAX or its successor, when split, then only the in-range number is accepted.
        #[test]
        fn integer_overflow_refuses_the_sequence() {
            // Given
            let mut maximum = collected(b"2147483647");
            let mut overflow = collected(b"2147483648");
            // When / Then
            assert!(maximum.split(), "INT_MAX was refused");
            assert_eq!(maximum.get(0, 1, 1), INT_MAX, "INT_MAX changed");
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
