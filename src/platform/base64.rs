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

use crate::platform::is_c_space;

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
#[must_use]
pub(crate) fn b64_ntop(src: &[u8], target: &mut [u8]) -> Option<usize> {
    let mut length = 0;
    let mut chunks = src.chunks_exact(3);
    for chunk in &mut chunks {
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
    let rest = chunks.remainder();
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
#[must_use]
pub(crate) fn b64_pton(src: &[u8], target: &mut [u8]) -> Option<usize> {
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
        2 => {
            if rest.find(|&b| !is_c_space(b)) != Some(PAD) {
                return None;
            }
        }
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

    #[link(name = "resolv")]
    unsafe extern "C" {
        fn __b64_ntop(src: *const u8, srclength: usize, target: *mut u8, targsize: usize) -> i32;
        fn __b64_pton(src: *const u8, target: *mut u8, targsize: usize) -> i32;
    }

    fn c_ntop(src: &[u8], size: usize) -> (i32, Vec<u8>) {
        let mut target = vec![0xa5; size];
        // SAFETY: both buffers are live for the call and their lengths are passed.
        let r = unsafe { __b64_ntop(src.as_ptr(), src.len(), target.as_mut_ptr(), size) };
        (r, target)
    }

    fn c_pton(text: &[u8], size: usize) -> (i32, Vec<u8>) {
        let mut src = text.to_vec();
        src.push(0);
        let mut target = vec![0; size];
        // SAFETY: `src` is NUL-terminated and `target` has `size` bytes.
        let r = unsafe { __b64_pton(src.as_ptr(), target.as_mut_ptr(), size) };
        (r, target)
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

    #[test]
    fn ntop_matches_libresolv() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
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
            let (c_len, c_target) = c_ntop(&src, size);
            let mut target = vec![0xa5; size];
            let ours = b64_ntop(&src, &mut target);
            match ours {
                Some(n) => {
                    assert_eq!(c_len, n as i32, "src={src:?} size={size}");
                    assert_eq!(target[..=n], c_target[..=n], "src={src:?} size={size}");
                }
                None => assert_eq!(c_len, -1, "src={src:?} size={size}"),
            }
        }
    }

    #[test]
    fn pton_matches_libresolv() {
        // Alphabet, pads, C whitespace, a vertical tab, bytes outside the alphabet,
        // and high bytes, weighted toward valid text.
        const POOL: &[u8] = b"AQgw+/Zz09==  \t\n\x0b\x0c\r-_.*\x80\xff\xa0";
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let mut accepted = 0;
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
            let (c_len, c_target) = c_pton(&text, size);
            let mut target = vec![0; size];
            match b64_pton(&text, &mut target) {
                Some(n) => {
                    accepted += 1;
                    assert_eq!(c_len, n as i32, "text={text:?} size={size}");
                    assert_eq!(target[..n], c_target[..n], "text={text:?} size={size}");
                }
                None => assert_eq!(c_len, -1, "text={text:?} size={size}"),
            }
        }
        assert!(accepted > 10_000, "corpus must exercise the success path: {accepted}");
    }

    #[test]
    fn pton_stops_at_nul() {
        let mut target = [0; 8];
        assert_eq!(b64_pton(b"QUJD\0garbage", &mut target), Some(3));
        assert_eq!(&target[..3], b"ABC");
    }
}
