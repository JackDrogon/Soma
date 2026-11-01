//! Base64 with the exact contract of glibc's libresolv `b64_ntop`/`b64_pton`.
//!
//! tmux uses these for OSC 52 clipboard payloads and terminfo `b64:` data, so
//! the edge cases are user visible: the decoder skips C-locale whitespace
//! anywhere, stops at the first NUL, accepts only canonical padding followed by
//! whitespace, and rejects a final quantum whose unused bits are non-zero. Both
//! functions report "does not fit" as `None`, like the C `-1`. The algorithm is
//! the one in tmux `compat/base64.c` (OpenBSD 1.15, shared with glibc via BIND
//! 4.9.4). A differential test pins it to the system library.
//
// Copyright (c) 1996 by Internet Software Consortium.
// Portions Copyright (c) 1995 by International Business Machines, Inc.

use crate::utf8::bytes::is_c_space;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PAD: u8 = b'=';

/// Reverse alphabet, 0xff for bytes outside it; replaces the per-byte `strchr`.
const DECODE: [u8; 256] = {
    let mut table = [0xff; 256];
    let mut index = 0;
    while index < ALPHABET.len() {
        table[ALPHABET[index] as usize] = index as u8;
        index += 1;
    }
    table
};

#[inline]
fn sextet(byte: u8) -> Option<u8> {
    let value = DECODE[usize::from(byte)];
    (value != 0xff).then_some(value)
}

/// Encodes `src` into `target` followed by a NUL terminator.
///
/// Returns the encoded length without the NUL, or `None` when `target` is too
/// small for the text plus terminator (the C `-1`).
///
/// # Examples
///
/// ```
/// use soma_text::base64::b64_ntop;
///
/// let mut encoded = [0; 5];
/// assert_eq!(b64_ntop(b"f", &mut encoded), Some(4));
/// assert_eq!(&encoded, b"Zg==\0");
/// assert_eq!(b64_ntop(b"f", &mut [0; 4]), None);
/// assert_eq!(b64_ntop(b"", &mut [0; 1]), Some(0));
/// ```
#[must_use]
pub fn b64_ntop(src: &[u8], target: &mut [u8]) -> Option<usize> {
    let mut length = 0;
    let (chunks, rest) = src.as_chunks::<3>();
    for chunk in chunks {
        let quantum = [
            chunk[0] >> 2,
            ((chunk[0] & 0x03) << 4) | (chunk[1] >> 4),
            ((chunk[1] & 0x0f) << 2) | (chunk[2] >> 6),
            chunk[2] & 0x3f,
        ];
        let slot = target.get_mut(length..length + 4)?;
        for (out, index) in slot
            .iter_mut()
            .zip(quantum)
        {
            *out = ALPHABET[usize::from(index)];
        }
        length += 4;
    }

    // Final partial quantum: zero-fill the missing input and pad the output.
    if !rest.is_empty() {
        let input = [
            rest[0],
            rest.get(1)
                .copied()
                .unwrap_or(0),
        ];
        let slot = target.get_mut(length..length + 4)?;
        slot[0] = ALPHABET[usize::from(input[0] >> 2)];
        slot[1] = ALPHABET[usize::from(((input[0] & 0x03) << 4) | (input[1] >> 4))];
        slot[2] = if rest.len() == 1 {
            PAD
        } else {
            ALPHABET[usize::from((input[1] & 0x0f) << 2)]
        };
        slot[3] = PAD;
        length += 4;
    }

    *target.get_mut(length)? = 0;
    Some(length)
}

/// Decodes the Base64 text in `src` (up to its first NUL) into `target`.
///
/// Returns the decoded length, or `None` for malformed input or when the
/// output does not fit in `target` (the C `-1`).
///
/// # Examples
///
/// ```
/// use soma_text::base64::b64_pton;
///
/// let mut decoded = [0; 3];
/// assert_eq!(b64_pton(b" \tZ\ng\x0b==\r\0ignored", &mut decoded), Some(1));
/// assert_eq!(&decoded[..1], b"f");
/// assert_eq!(b64_pton(b"Zh==", &mut decoded), None); // Nonzero unused bits.
/// // Padded input needs a spare slot for the trailing sextet, even for one decoded byte.
/// assert_eq!(b64_pton(b"Zg==", &mut [0; 1]), None);
/// ```
#[must_use]
pub fn b64_pton(src: &[u8], target: &mut [u8]) -> Option<usize> {
    let text = src
        .split(|&b| b == 0)
        .next()
        .unwrap_or_default();
    let mut index = 0;
    let mut state = 0;
    let mut position = 0;

    // Step 1: data characters until the end or the first pad character.
    let mut padded = false;
    while let Some(&byte) = text.get(position) {
        position += 1;
        if is_c_space(byte) {
            continue;
        }
        if byte == PAD {
            padded = true;
            break;
        }
        let value = sextet(byte)?;
        match state {
            0 => {
                *target.get_mut(index)? = value << 2;
                state = 1;
            }
            1 => {
                if index + 1 >= target.len() {
                    return None;
                }
                target[index] |= value >> 4;
                target[index + 1] = (value & 0x0f) << 4;
                index += 1;
                state = 2;
            }
            2 => {
                if index + 1 >= target.len() {
                    return None;
                }
                target[index] |= value >> 2;
                target[index + 1] = (value & 0x03) << 6;
                index += 1;
                state = 3;
            }
            _ => {
                *target.get_mut(index)? |= value;
                index += 1;
                state = 0;
            }
        }
    }

    if !padded {
        // Unpadded input must end on a quantum boundary.
        return (state == 0).then_some(index);
    }

    // Step 2: padding rules. One pad ends a 3-character quantum, two pads a
    // 2-character one; only whitespace may follow.
    let mut rest = text[position..]
        .iter()
        .copied();
    match state {
        0 | 1 => return None,
        2 if rest.find(|&b| !is_c_space(b)) != Some(PAD) => return None,
        _ => {}
    }
    if rest.any(|b| !is_c_space(b)) {
        return None;
    }
    // Non-zero leftover bits mean the text was not produced by an encoder.
    if target
        .get(index)
        .is_some_and(|&b| b != 0)
    {
        return None;
    }
    Some(index)
}

#[cfg(test)]
mod tests {
    use super::{b64_ntop, b64_pton};

    /// Input bytes, target capacity, and the frozen successful output (None denotes failure).
    type BoundaryCase<'a> = (&'a [u8], usize, Option<&'a [u8]>);

    /// FNV-1a frames each result with its signed length before the successful output bytes.
    fn record(digest: &mut u64, length: i32, output: &[u8]) {
        for byte in length
            .to_le_bytes()
            .iter()
            .chain(output)
        {
            *digest = (*digest ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    /// Deterministic xorshift so the corpus is reproducible without a dependency.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    /// Given the original 20,000 encodings, when encoded, then lengths and terminated bytes match libresolv.
    #[test]
    fn ntop_matches_frozen_libresolv_corpus() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut digest = 0xcbf2_9ce4_8422_2325;
        for _ in 0..20_000 {
            let src: Vec<u8> = (0..rng.below(40))
                .map(|_| rng.next() as u8)
                .collect();
            let full = src
                .len()
                .div_ceil(3)
                * 4
                + 1;
            let size = if rng.below(4) == 0 { rng.below(full + 2) } else { full };
            let mut target = vec![0xa5; size];
            match b64_ntop(&src, &mut target) {
                Some(n) => record(&mut digest, n as i32, &target[..=n]),
                None => record(&mut digest, -1, &[]),
            }
        }
        // Frozen from __b64_ntop, including its success terminator but not unspecified error buffers.
        assert_eq!(digest, 0x5cbd_0788_44bf_d842);
    }

    /// Given the original 60,000 decoding inputs, when decoded, then failures, lengths and bytes match libresolv.
    #[test]
    fn pton_matches_frozen_libresolv_corpus() {
        // Alphabet, pads, C whitespace, a vertical tab, bytes outside the alphabet,
        // and high bytes, weighted toward valid text.
        const POOL: &[u8] = b"AQgw+/Zz09==  \t\n\x0b\x0c\r-_.*\x80\xff\xa0";
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let mut accepted = 0;
        let mut digest = 0xcbf2_9ce4_8422_2325;
        for round in 0..60_000 {
            let text: Vec<u8> = if round % 3 == 0 {
                // Valid encodings, sometimes with whitespace and trailing noise.
                let raw: Vec<u8> = (0..rng.below(24))
                    .map(|_| rng.next() as u8)
                    .collect();
                let mut enc = vec![
                    0;
                    raw.len()
                        .div_ceil(3)
                        * 4
                        + 1
                ];
                let n = b64_ntop(&raw, &mut enc).unwrap();
                enc.truncate(n);
                if rng.below(3) == 0 && !enc.is_empty() {
                    let at = rng.below(enc.len());
                    enc.insert(at, POOL[rng.below(POOL.len())]);
                }
                enc
            } else {
                (0..rng.below(20))
                    .map(|_| POOL[rng.below(POOL.len())])
                    .collect()
            };
            let exact = text
                .len()
                .div_ceil(4)
                * 3;
            let size = match rng.below(4) {
                0 => rng.below(exact + 3),
                1 => exact + 4,
                _ => exact,
            };
            let mut target = vec![0; size];
            match b64_pton(&text, &mut target) {
                Some(n) => {
                    accepted += 1;
                    record(&mut digest, n as i32, &target[..n]);
                }
                None => record(&mut digest, -1, &[]),
            }
        }
        assert!(accepted > 10_000, "corpus must exercise the success path: {accepted}");
        assert_eq!(accepted, 15_604);
        assert_eq!(digest, 0xd36d_e49f_8478_818e);
    }

    /// Given encoding and decoding edge classes, when processed, then frozen libresolv bytes and failures agree.
    #[test]
    fn boundary_results_match_frozen_libresolv() {
        // Successful encoding expectations include the C terminator.
        let encodings: &[BoundaryCase<'_>] = &[
            (b"", 0, None),
            (b"", 1, Some(b"\0")),
            (b"f", 4, None),
            (b"f", 5, Some(b"Zg==\0")),
            (b"fo", 5, Some(b"Zm8=\0")),
            (b"foo", 5, Some(b"Zm9v\0")),
            (b"foob", 9, Some(b"Zm9vYg==\0")),
            (b"\xfb\xff\xff", 5, Some(b"+///\0")),
        ];
        for &(input, size, expected) in encodings {
            let mut output = vec![0xa5; size];
            let actual = b64_ntop(input, &mut output);
            assert_eq!(actual.map(|n| &output[..=n]), expected, "input={input:?} size={size}");
        }
        let decodings: &[BoundaryCase<'_>] = &[
            (b"", 0, Some(b"")),
            (b"Zg==", 1, None),
            (b"Zm8=", 2, None),
            (b"Zm9v", 3, Some(b"foo")),
            (b"+/ //", 3, Some(b"\xfb\xff\xff")),
            (b" \tZ\ng\x0b=\x0c=\r ", 1, None),
            (b"Zg==", 0, None),
            (b"Zm8=", 1, None),
            (b"Zm9v", 2, None),
            (b"Z", 3, None),
            (b"Zg", 3, None),
            (b"Zm8", 3, None),
            (b"=Zg=", 3, None),
            (b"Zg=", 3, None),
            (b"Zg===", 3, None),
            (b"Zg==A", 3, None),
            (b"Zh==", 3, None),
            (b"Zm9=", 3, None),
            (b"Zg--", 3, None),
            (b"Zg\xff=", 3, None),
            (b"QUJD\0garbage", 3, Some(b"ABC")),
        ];
        for &(input, size, expected) in decodings {
            let mut output = vec![0; size];
            let actual = b64_pton(input, &mut output);
            assert_eq!(actual.map(|n| &output[..n]), expected, "input={input:?} size={size}");
        }
    }

    #[test]
    fn pton_stops_at_nul() {
        let mut target = [0; 8];
        assert_eq!(b64_pton(b"QUJD\0garbage", &mut target), Some(3));
        assert_eq!(&target[..3], b"ABC");
    }

    /// Given padded encodings and spare capacity, when decoded, then the trailing sextet needs an extra slot.
    #[test]
    fn padded_results_match_frozen_libresolv() {
        let cases: &[(&[u8], &[u8])] = &[(b"Zg==", b"f"), (b"Zm8=", b"fo"), (b" \tZ\ng\x0b=\x0c=\r ", b"f")];
        for &(text, expected) in cases {
            let mut target = [0; 3];
            assert_eq!(b64_pton(text, &mut target), Some(expected.len()), "text={text:?}");
            assert_eq!(&target[..expected.len()], expected, "text={text:?}");
        }
    }
}
