/*
 * Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
 * IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
 * OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 */

//! Shared payload layout rules, independent of message dispatch and transport.

use std::{array, error, fmt};

/// The payload does not match the message layout.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::identify::{IdentifyLongFlags, IdentifyTerm};
/// use soma_tmux_ipc::payload::PayloadError;
///
/// assert_eq!(IdentifyLongFlags::decode(&[0; 7]), Err(PayloadError::Size));
/// assert_eq!(IdentifyTerm::decode(b"xterm"), Err(PayloadError::String));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadError {
    /// The payload length is not one the layout allows.
    Size,
    /// A C string field is empty or not NUL-terminated.
    String,
}

impl fmt::Display for PayloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Size => "message payload has the wrong size",
            Self::String => "message payload is not a NUL-terminated string",
        })
    }
}

impl error::Error for PayloadError {}

/// Requires a non-empty, NUL-terminated payload, returning bytes before its first NUL as upstream does.
pub(crate) fn c_string(payload: &[u8]) -> Result<&[u8], PayloadError> {
    if payload.last() != Some(&0) {
        return Err(PayloadError::String);
    }
    let end = payload
        .iter()
        .position(|&byte| byte == 0)
        .expect("payload ends in NUL");
    Ok(&payload[..end])
}

/// Requires exactly `N` bytes.
pub(crate) fn exact<const N: usize>(payload: &[u8]) -> Result<[u8; N], PayloadError> {
    payload
        .try_into()
        .map_err(|_| PayloadError::Size)
}

/// Requires an empty payload.
pub(crate) fn empty(payload: &[u8]) -> Result<(), PayloadError> {
    if !payload.is_empty() {
        return Err(PayloadError::Size);
    }
    Ok(())
}

/// Reads `N` leading native-endian integers and preserves the tail, rejecting a truncated header.
pub(crate) fn int_fields<const N: usize>(payload: &[u8]) -> Option<([i32; N], &[u8])> {
    let (header, tail) = payload.split_at_checked(N * size_of::<i32>())?;
    let (fields, _) = header.as_chunks::<4>();
    let values = array::from_fn(|index| i32::from_ne_bytes(fields[index]));
    Some((values, tail))
}

/// Appends the supplied bytes followed by one NUL, leaving string semantics to the caller.
pub(crate) fn push_c_string(payload: &mut Vec<u8>, bytes: &[u8]) {
    payload.extend_from_slice(bytes);
    payload.push(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `server-client.c:2828-2831` permits embedded NULs and copies only the first C string.
    #[test]
    fn c_string_preserves_raw_bytes_before_the_first_nul() {
        assert_eq!(c_string(b"a\0"), Ok(&b"a"[..]));
        assert_eq!(c_string(b"term-\xff\0tail\0"), Ok(&b"term-\xff"[..]));
        assert_eq!(c_string(b"\0"), Ok(&b""[..]));
    }

    /// `server-client.c:2829-2830` rejects empty payloads and payloads not ending in NUL.
    #[test]
    fn c_string_requires_a_final_nul() {
        for payload in [&b""[..], &b"abc"[..], &b"a\0tail"[..]] {
            assert_eq!(c_string(payload), Err(PayloadError::String));
        }
    }

    /// `server-client.c:2814-2816` requires exactly the scalar's width, not merely a leading integer.
    #[test]
    fn exact_requires_the_entire_payload_to_match() {
        assert_eq!(exact::<4>(&[1, 2, 3, 4]), Ok([1, 2, 3, 4]));
        for payload in [&b""[..], &[0; 3][..], &[0; 5][..]] {
            assert_eq!(exact::<4>(payload), Err(PayloadError::Size));
        }
    }

    /// `server-client.c:2860-2861,2866-2867` rejects any descriptor-message payload bytes.
    #[test]
    fn empty_rejects_any_payload_byte() {
        assert_eq!(empty(b""), Ok(()));
        assert_eq!(empty(b"\0"), Err(PayloadError::Size));
    }

    /// Leading native integers do not consume or reinterpret the variable-length file payload tail.
    #[test]
    fn int_fields_requires_a_complete_header_and_preserves_the_tail() {
        assert_eq!(int_fields::<2>(&[0; 7]), None);
        let mut payload = [(-7_i32).to_ne_bytes(), 0x0102_0304_i32.to_ne_bytes()].concat();
        assert_eq!(int_fields::<2>(&payload), Some(([-7, 0x0102_0304], &b""[..])));
        payload.extend_from_slice(b"tail\0\xff");
        assert_eq!(int_fields::<2>(&payload), Some(([-7, 0x0102_0304], &b"tail\0\xff"[..])));
    }

    /// Encoding appends one terminator without applying the endpoint's first-NUL string policy.
    #[test]
    fn push_c_string_appends_bytes_and_one_nul() {
        let mut payload = b"prefix".to_vec();
        push_c_string(&mut payload, b"a\0b\xff");
        assert_eq!(payload, b"prefixa\0b\xff\0");
        push_c_string(&mut payload, b"");
        assert_eq!(payload, b"prefixa\0b\xff\0\0");
    }

    /// Payload errors carry stable layout diagnostics rather than endpoint-specific policy.
    #[test]
    fn errors_describe_the_failed_layout_rule() {
        assert_eq!(PayloadError::Size.to_string(), "message payload has the wrong size");
        assert_eq!(PayloadError::String.to_string(), "message payload is not a NUL-terminated string");
    }
}
