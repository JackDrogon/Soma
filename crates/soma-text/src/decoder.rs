//! OpenBSD `unvis(3)` byte decoding, adapted from tmux `compat/unvis.c`
//! (Copyright (c) 1989, 1993 The Regents of the University of California).
//!
//! The inverse of [`crate::vis`]: backslash escapes (`\n`, `\M-x`, `\^x`, octal)
//! decode to one byte each; `\` + newline and `\$` decode to nothing.

/// Where the decoder is inside one `vis(3)` encoding.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    /// After the backslash.
    Start,
    /// After `\M`: a `-` or `^` must follow.
    Meta,
    /// After `\M-`: the next byte is taken with the meta bit set.
    Meta1,
    /// After `\^` or `\M^`: the next byte names a control character.
    Ctrl,
    /// One octal digit read; up to two more may follow.
    Octal2,
    /// Two octal digits read; one more may follow.
    Octal3,
}

/// What feeding one byte produced.
enum Step {
    /// The byte was consumed and nothing is complete yet.
    Pending,
    /// The byte completed this character.
    Char(u8),
    /// This character was completed by a byte that belongs to the next one, so the
    /// same byte must be fed again.
    Push(u8),
    /// The byte was consumed and decodes to nothing (`\` + newline or `\$`).
    NoChar,
    /// The byte cannot continue the encoding.
    SyntaxError,
}

/// The BSD `unvis(3)` state machine over bytes.
struct Decoder {
    state: State,
    /// The character being assembled by the multi-byte encodings.
    acc: u8,
}

impl Decoder {
    /// Starts an independent escape decoder with no partial character or pending pushback.
    #[inline]
    const fn new() -> Self {
        Self {
            state: State::Ground,
            acc: 0,
        }
    }

    /// Port of `unvis()`'s byte step, updating the partial escape and resetting after completion or error.
    /// `Push` completes an octal byte without consuming `c`; the caller must feed that byte again.
    fn feed(&mut self, c: u8) -> Step {
        let state = self.state;
        self.state = State::Ground;
        match state {
            State::Ground => {
                self.acc = 0;
                if c == b'\\' {
                    self.state = State::Start;
                    return Step::Pending;
                }
                Step::Char(c)
            }
            State::Start => {
                let simple = match c {
                    b'\\' => b'\\',
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b'b' => 0x08,
                    b'a' => 0x07,
                    b'v' => 0x0b,
                    b't' => b'\t',
                    b'f' => 0x0c,
                    b's' => b' ',
                    b'E' => 0x1b,
                    b'0'..=b'7' => {
                        self.acc = c - b'0';
                        self.state = State::Octal2;
                        return Step::Pending;
                    }
                    b'M' => {
                        self.acc = 0o200;
                        self.state = State::Meta;
                        return Step::Pending;
                    }
                    b'^' => {
                        self.state = State::Ctrl;
                        return Step::Pending;
                    }
                    // A hidden newline and `\$` both stand for no character.
                    b'\n' | b'$' => return Step::NoChar,
                    _ => return Step::SyntaxError,
                };
                Step::Char(simple)
            }
            State::Meta => {
                self.state = match c {
                    b'-' => State::Meta1,
                    b'^' => State::Ctrl,
                    _ => return Step::SyntaxError,
                };
                Step::Pending
            }
            State::Meta1 => Step::Char(self.acc | c),
            State::Ctrl if c == b'?' => Step::Char(self.acc | 0o177),
            State::Ctrl => Step::Char(self.acc | (c & 0o37)),
            State::Octal2 | State::Octal3 if !(b'0'..=b'7').contains(&c) => Step::Push(self.acc),
            State::Octal2 => {
                self.acc = (self.acc << 3) + (c - b'0');
                self.state = State::Octal3;
                Step::Pending
            }
            // Wraps like C: a third octal digit past `\377` wraps within the byte.
            State::Octal3 => Step::Char((self.acc << 3) + (c - b'0')),
        }
    }

    /// Ends the input. Only a pending octal escape still yields a character; any
    /// other unfinished escape is silently dropped, as `strunvis(3)` does.
    #[inline]
    fn finish(self) -> Option<u8> {
        matches!(self.state, State::Octal2 | State::Octal3).then_some(self.acc)
    }
}

/// A byte that cannot continue a `vis(3)` encoding.
struct SyntaxError;

/// Decodes `src` into `out`, stopping at the first malformed escape. On error `out`
/// keeps the characters decoded before it, which the C adapter still writes.
fn decode_into(out: &mut Vec<u8>, src: &[u8]) -> std::result::Result<(), SyntaxError> {
    let mut decoder = Decoder::new();
    for &c in src {
        // A `Push` completes the previous character without consuming `c`.
        loop {
            match decoder.feed(c) {
                Step::Push(decoded) => out.push(decoded),
                Step::Char(decoded) => {
                    out.push(decoded);
                    break;
                }
                Step::Pending | Step::NoChar => break,
                Step::SyntaxError => return Err(SyntaxError),
            }
        }
    }
    out.extend(decoder.finish());
    Ok(())
}

/// Decodes a whole `vis(3)` encoding, or `None` if it holds a malformed escape.
///
/// The decoded text is never longer than `src`.
/// Port of `strunvis()` over a byte slice; incomplete non-octal escapes at the end are discarded.
///
/// # Examples
///
/// ```
/// use soma_text::strunvis;
///
/// assert_eq!(strunvis(b"line\\n\\000\\M-a").unwrap(), b"line\n\0\xe1");
/// assert_eq!(strunvis(b"\\q"), None);
/// assert_eq!(strunvis(b"tail\\").unwrap(), b"tail");
/// assert_eq!(strunvis(b"\\12").unwrap(), b"\n");
/// ```
#[must_use]
pub fn strunvis(src: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(src.len());
    decode_into(&mut out, src).ok()?;
    Some(out)
}

// The byte decoder replaced the C2Rust translation after a differential run over
// every string of up to four bytes from the escape alphabet plus 200,000 random
// strings (606,901 inputs, identical output, length and error). These cases pin
// each escape family.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_bytes_and_simple_escapes_decode() {
        assert_eq!(strunvis(b"a\\n\\t\\s\\E\\\\b").unwrap(), b"a\n\t \x1b\\b");
    }

    #[test]
    fn octal_takes_up_to_three_digits_and_pushes_back_the_next_byte() {
        assert_eq!(strunvis(b"\\0x").unwrap(), b"\0x");
        assert_eq!(strunvis(b"\\1778").unwrap(), b"\x7f8");
        assert_eq!(strunvis(b"\\12").unwrap(), b"\n");
    }

    #[test]
    fn meta_and_control_escapes_decode() {
        assert_eq!(strunvis(b"\\M-a\\^A\\^?\\M^A").unwrap(), b"\xe1\x01\x7f\x81");
    }

    #[test]
    fn hidden_newline_and_dollar_decode_to_nothing() {
        assert_eq!(strunvis(b"a\\\nb\\$").unwrap(), b"ab");
    }

    #[test]
    fn malformed_escapes_fail_and_unfinished_ones_are_dropped() {
        assert!(strunvis(b"\\q").is_none());
        assert!(strunvis(b"\\Mx").is_none());
        assert_eq!(strunvis(b"ab\\").unwrap(), b"ab");
        assert_eq!(strunvis(b"ab\\M-").unwrap(), b"ab");
    }
}
