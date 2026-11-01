use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::rc::Rc;

use bstr::BString;

const INLINE_CAPACITY: usize = 23;

/// Length of an inline argument word, bounded by its 23-byte payload.
/// Unused byte values are niches for `Repr` and the argument enums that wrap it.
#[derive(Clone, Copy)]
#[repr(u8)]
enum InlineLen {
    L0 = 0,
    L1,
    L2,
    L3,
    L4,
    L5,
    L6,
    L7,
    L8,
    L9,
    L10,
    L11,
    L12,
    L13,
    L14,
    L15,
    L16,
    L17,
    L18,
    L19,
    L20,
    L21,
    L22,
    L23,
}

const INLINE_LENGTHS: [InlineLen; INLINE_CAPACITY + 1] = [
    InlineLen::L0,
    InlineLen::L1,
    InlineLen::L2,
    InlineLen::L3,
    InlineLen::L4,
    InlineLen::L5,
    InlineLen::L6,
    InlineLen::L7,
    InlineLen::L8,
    InlineLen::L9,
    InlineLen::L10,
    InlineLen::L11,
    InlineLen::L12,
    InlineLen::L13,
    InlineLen::L14,
    InlineLen::L15,
    InlineLen::L16,
    InlineLen::L17,
    InlineLen::L18,
    InlineLen::L19,
    InlineLen::L20,
    InlineLen::L21,
    InlineLen::L22,
    InlineLen::L23,
];

/// Owned short-word storage; only the prefix selected by `len` belongs to the argument.
#[derive(Clone)]
// Keep the niche after the payload: otherwise Rust puts it first, splitting the first word's moves.
#[repr(C)]
struct Inline {
    bytes: [u8; INLINE_CAPACITY],
    len: InlineLen,
}

/// Argument storage chosen by length: copied inline bytes or reference-counted immutable bytes.
#[derive(Clone)]
enum Repr {
    Inline(Inline),
    Shared(Rc<[u8]>),
}

/// Stores up to 23 raw bytes inline and shares longer words for O(1) cloning.
#[derive(Clone)]
pub struct ArgString(Repr);

impl ArgString {
    /// Replaces `word` with a copy of a word prefix, using a fixed-width load when the source has a full
    /// inline window. Bytes beyond `length` may be copied but are never part of the word. `length` must
    /// fit `source`.
    // Writing the final slot behind an opaque call means no caller copies the piecewise-stored word.
    #[inline(never)]
    pub fn from_window_into(source: &[u8], length: usize, word: &mut Self) {
        if length <= INLINE_CAPACITY
            && let Some(window) = source.first_chunk::<INLINE_CAPACITY>()
        {
            *word = Self(Repr::Inline(Inline {
                bytes: *window,
                len: INLINE_LENGTHS[length],
            }));
            return;
        }
        *word = Self::from(&source[..length]);
    }

    /// Borrows the word's raw bytes, excluding any initialized inline slack.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            Repr::Inline(Inline {
                bytes,
                len,
            }) => &bytes[..*len as usize],
            Repr::Shared(bytes) => bytes,
        }
    }
}

impl Default for ArgString {
    /// Creates an empty inline word without allocating shared storage.
    fn default() -> Self {
        Self(Repr::Inline(Inline {
            bytes: [0; INLINE_CAPACITY],
            len: InlineLen::L0,
        }))
    }
}

impl From<&[u8]> for ArgString {
    /// Copies raw argument bytes, retaining short words inline and sharing owned long-word storage.
    /// Initialized inline slack is excluded from equality, hashing, and byte access.
    #[inline]
    fn from(source: &[u8]) -> Self {
        let length = source.len();
        if length > INLINE_CAPACITY {
            return Self(Repr::Shared(Rc::from(source)));
        }

        // Fixed-width overlapping copies cover the payload without a variable-length libc call.
        let mut bytes = [0; INLINE_CAPACITY];
        if length >= 16 {
            bytes[..16].copy_from_slice(&source[..16]);
            bytes[length - 16..length].copy_from_slice(&source[length - 16..]);
        } else if length >= 8 {
            bytes[..8].copy_from_slice(&source[..8]);
            bytes[length - 8..length].copy_from_slice(&source[length - 8..]);
        } else if length >= 4 {
            bytes[..4].copy_from_slice(&source[..4]);
            bytes[length - 4..length].copy_from_slice(&source[length - 4..]);
        } else if length != 0 {
            bytes[0] = source[0];
            bytes[length / 2] = source[length / 2];
            bytes[length - 1] = source[length - 1];
        }
        Self(Repr::Inline(Inline {
            bytes,
            len: INLINE_LENGTHS[length],
        }))
    }
}

impl<const N: usize> From<&[u8; N]> for ArgString {
    fn from(source: &[u8; N]) -> Self {
        Self::from(source.as_slice())
    }
}

impl From<Vec<u8>> for ArgString {
    fn from(source: Vec<u8>) -> Self {
        Self::from(source.as_slice())
    }
}

impl From<BString> for ArgString {
    fn from(source: BString) -> Self {
        Self::from(Vec::from(source))
    }
}

impl Deref for ArgString {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl PartialEq for ArgString {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for ArgString {}

impl Hash for ArgString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice()
            .hash(state);
    }
}

impl fmt::Debug for ArgString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice()
            .fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;

    use super::*;
    use crate::arg_value::ArgValue;

    /// Given raw bytes at every length through 64, when stored, then all bytes and the inline limit survive.
    #[test]
    fn round_trip() {
        let bytes: Vec<u8> = [0, 0xff, 0x80, b'a', b'=', b'\n', b'z', b' ']
            .into_iter()
            .cycle()
            .take(64)
            .collect();
        for length in 0..=64 {
            let input = &bytes[..length];
            for word in
                [ArgString::from(input), ArgString::from(input.to_vec()), ArgString::from(BString::from(input))]
            {
                assert_eq!(word.as_slice(), input, "length {length}");
                assert_eq!(&word[..], input);
                assert_eq!(matches!(word.0, Repr::Inline(_)), length <= 23);
            }
        }
        assert_eq!(ArgString::from(b"before\0after\xff").as_slice(), b"before\0after\xff");
    }

    /// Given inline and shared words, when cloned, then short storage is copied and long storage is shared.
    #[test]
    fn clones() {
        for length in 0..=64 {
            let word = ArgString::from(vec![0xff; length]);
            let cloned = word.clone();
            assert_eq!(word, cloned);
            match (&word.0, &cloned.0) {
                (
                    Repr::Inline(Inline {
                        bytes: left,
                        ..
                    }),
                    Repr::Inline(Inline {
                        bytes: right,
                        ..
                    }),
                ) => {
                    assert_eq!(left, right);
                    assert_ne!(left.as_ptr(), right.as_ptr());
                }
                (Repr::Shared(left), Repr::Shared(right)) => {
                    assert!(Rc::ptr_eq(left, right));
                    assert_eq!(Rc::strong_count(left), 2);
                }
                _ => panic!("clone changed storage kind"),
            }
            drop(word);
            assert_eq!(cloned.as_slice(), vec![0xff; length]);
        }
    }

    /// Given identical payloads with different inline slack, when compared, hashed or debugged, then slack is ignored.
    #[test]
    fn byte_identity() {
        let hash = RandomState::new();
        for length in 0..=23 {
            let bytes = [0xff; 23];
            let word = ArgString::from(&bytes[..length]);
            let mut dirty = word.clone();
            let Repr::Inline(Inline {
                bytes,
                ..
            }) = &mut dirty.0
            else {
                panic!("short word is inline");
            };
            bytes[length..].fill(0x80);
            let shared = ArgString(Repr::Shared(Rc::from(word.as_slice())));
            assert_eq!(word, dirty);
            assert_eq!(word, shared);
            assert_eq!(hash.hash_one(&word), hash.hash_one(&dirty));
            assert_eq!(hash.hash_one(&word), hash.hash_one(&shared));
            assert_eq!(format!("{dirty:?}"), format!("{:?}", word.as_slice()));
            assert_eq!(format!("{shared:?}"), format!("{dirty:?}"));
        }
        assert_ne!(ArgString::from(b"a"), ArgString::from(b"b"));
        assert_ne!(ArgString::from(b"a"), ArgString::from(b"a\0"));
    }

    /// Given every word length and readable slack, when built from a window, then it equals the generic copy.
    #[test]
    fn windows() {
        for length in 0..=64 {
            for slack in 0..=31 {
                for offset in [0, 1, 7, 15] {
                    let bytes: Vec<u8> = (0..offset + length + slack)
                        .map(|index| [0, 0xff, 0x80, b'x', b' '][index % 5])
                        .collect();
                    let source = &bytes[offset..];
                    let mut word = ArgString::default();
                    ArgString::from_window_into(source, length, &mut word);
                    assert_eq!(word, ArgString::from(&source[..length]), "length {length}, slack {slack}");
                    assert_eq!(matches!(word.0, Repr::Inline(_)), length <= 23);
                }
            }
        }
    }

    /// Given no bytes, when default constructed, then the word is empty and inline.
    #[test]
    fn empty() {
        let word = ArgString::default();
        assert!(word.is_empty());
        assert!(matches!(word.0, Repr::Inline(_)));
        assert_eq!(word, ArgString::from(b""));
    }

    /// Given niche-packed words, when wrapped as values or options, then no separate tag enlarges them.
    #[test]
    fn layout() {
        assert_eq!(size_of::<ArgString>(), 24);
        assert_eq!(size_of::<ArgValue>(), 24);
        assert_eq!(size_of::<Option<ArgValue>>(), 24);
    }

    /// Given every inline length and shared words, when scanning for percent, then only live bytes count.
    #[test]
    fn percent_scan() {
        for length in 0..=64 {
            for position in 0..=64 {
                let mut bytes = [0xff; 65];
                bytes[position] = b'%';
                let mut word = ArgString::default();
                ArgString::from_window_into(&bytes, length, &mut word);
                assert_eq!(word.contains(&b'%'), position < length, "length {length}, position {position}");
            }
        }
    }

    /// Given a shared destination, when overwritten by any window length, then the old ownership is released.
    #[test]
    fn replace() {
        let source = [0xff; 64];
        for length in 0..=64 {
            let old = Rc::<[u8]>::from(b"previous shared word longer than inline".as_slice());
            let mut slot = ArgString(Repr::Shared(Rc::clone(&old)));
            ArgString::from_window_into(&source, length, &mut slot);
            assert_eq!(slot.as_slice(), &source[..length]);
            assert_eq!(Rc::strong_count(&old), 1);
            ArgString::from_window_into(b"", 0, &mut slot);
            assert!(slot.is_empty());
        }
    }
}
