const STAR: u32 = b'*' as u32;
const QUESTION: u32 = b'?' as u32;
const OPEN_BRACKET: u32 = b'[' as u32;
const CLOSE_BRACKET: u32 = b']' as u32;

/// Borrowed wildcard input interpreted as bytes or UTF-8 characters, with byte-offset cursors.
/// Matching uses the same interpretation for pattern and text; class tests do not apply case folding.
trait Symbols: Copy {
    /// Byte length delimiting the input, including multibyte characters in the UTF-8 implementation.
    fn len(self) -> usize;
    /// Reads one symbol at a valid cursor and its next byte offset; exhausted input yields `None`.
    fn next(self, at: usize) -> Option<(u32, usize)>;
    /// Applies this input interpretation's lowercase mapping only when case folding was requested.
    fn fold(self, symbol: u32, case_fold: bool) -> u32;
    /// Tests a named bracket class against the original, unfolded symbol.
    fn is_class(self, class: CharacterClass, symbol: u32) -> bool;
}

/// Supported POSIX bracket-class names, classified by the selected byte or character interpretation.
#[derive(Clone, Copy)]
enum CharacterClass {
    Alnum,
    Alpha,
    Blank,
    Cntrl,
    Digit,
    Graph,
    Lower,
    Print,
    Punct,
    Space,
    Upper,
    Xdigit,
}

impl CharacterClass {
    /// Recognizes the fixed lowercase class spellings; unsupported byte names yield `None`.
    fn from_name(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"alnum" => Self::Alnum,
            b"alpha" => Self::Alpha,
            b"blank" => Self::Blank,
            b"cntrl" => Self::Cntrl,
            b"digit" => Self::Digit,
            b"graph" => Self::Graph,
            b"lower" => Self::Lower,
            b"print" => Self::Print,
            b"punct" => Self::Punct,
            b"space" => Self::Space,
            b"upper" => Self::Upper,
            b"xdigit" => Self::Xdigit,
            _ => return None,
        })
    }
}

/// Bytewise fallback view; each symbol consumes one byte and classes use ASCII classification.
#[derive(Clone, Copy)]
struct ByteSymbols<'a>(&'a [u8]);

impl Symbols for ByteSymbols<'_> {
    fn len(self) -> usize {
        self.0
            .len()
    }

    fn next(self, at: usize) -> Option<(u32, usize)> {
        self.0
            .get(at)
            .map(|&byte| (u32::from(byte), at + 1))
    }

    /// Applies ASCII lowercase only to byte-sized symbols when case folding is requested.
    fn fold(self, symbol: u32, case_fold: bool) -> u32 {
        if case_fold && symbol <= u32::from(u8::MAX) {
            u32::from((symbol as u8).to_ascii_lowercase())
        } else {
            symbol
        }
    }

    /// Tests ASCII classes, including C whitespace bytes; out-of-byte-range symbols cannot match.
    fn is_class(self, class: CharacterClass, symbol: u32) -> bool {
        let Ok(byte) = u8::try_from(symbol) else {
            return false;
        };
        match class {
            CharacterClass::Alnum => byte.is_ascii_alphanumeric(),
            CharacterClass::Alpha => byte.is_ascii_alphabetic(),
            CharacterClass::Blank => matches!(byte, b' ' | b'\t'),
            CharacterClass::Cntrl => byte.is_ascii_control(),
            CharacterClass::Digit => byte.is_ascii_digit(),
            CharacterClass::Graph => byte.is_ascii_graphic(),
            CharacterClass::Lower => byte.is_ascii_lowercase(),
            CharacterClass::Print => byte.is_ascii_graphic() || byte == b' ',
            CharacterClass::Punct => byte.is_ascii_punctuation(),
            CharacterClass::Space => matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r'),
            CharacterClass::Upper => byte.is_ascii_uppercase(),
            CharacterClass::Xdigit => byte.is_ascii_hexdigit(),
        }
    }
}

/// Valid UTF-8 view with character symbols and byte-offset cursors; folding uses the first lowercase point.
#[derive(Clone, Copy)]
struct Utf8Symbols<'a>(&'a str);

impl Symbols for Utf8Symbols<'_> {
    fn len(self) -> usize {
        self.0
            .len()
    }

    /// Decodes at a byte boundary and advances by that character's UTF-8 length; bad offsets yield `None`.
    fn next(self, at: usize) -> Option<(u32, usize)> {
        let character = self
            .0
            .get(at..)?
            .chars()
            .next()?;
        Some((character as u32, at + character.len_utf8()))
    }

    /// Uses the first Unicode lowercase point when folding; `symbol` must be a decoded scalar value.
    fn fold(self, symbol: u32, case_fold: bool) -> u32 {
        if !case_fold {
            return symbol;
        }
        char::from_u32(symbol)
            .expect("UTF-8 input contains Unicode scalar values")
            .to_lowercase()
            .next()
            .expect("lowercasing produces at least one character") as u32
    }

    /// Tests Unicode character classes except digit and hex-digit, which remain ASCII-only.
    /// `symbol` must be a decoded scalar value; case folding does not alter class membership.
    fn is_class(self, class: CharacterClass, symbol: u32) -> bool {
        let character = char::from_u32(symbol).expect("UTF-8 input contains Unicode scalar values");
        match class {
            CharacterClass::Alnum => character.is_alphanumeric(),
            CharacterClass::Alpha => character.is_alphabetic(),
            CharacterClass::Blank => matches!(character, ' ' | '\t'),
            CharacterClass::Cntrl => character.is_control(),
            CharacterClass::Digit => character.is_ascii_digit(),
            CharacterClass::Graph => !character.is_control() && !character.is_whitespace(),
            CharacterClass::Lower => character.is_lowercase(),
            CharacterClass::Print => !character.is_control(),
            CharacterClass::Punct => {
                !character.is_alphanumeric() && !character.is_control() && !character.is_whitespace()
            }
            CharacterClass::Space => character.is_whitespace(),
            CharacterClass::Upper => character.is_uppercase(),
            CharacterClass::Xdigit => character.is_ascii_hexdigit(),
        }
    }
}

/// Matches raw bytes with the `fnmatch(3)` syntax tmux uses.
///
/// Matches as glibc 2.43 does in the UTF-8 locale tmux runs in: valid UTF-8 matches if it matches
/// as characters or, failing that, as bytes (so both `?` and `??` match `é`); if either input is
/// invalid UTF-8, only the bytewise match counts.
#[must_use]
pub fn matches(pattern: &[u8], text: &[u8], case_fold: bool) -> bool {
    let byte_match = || matches_symbols(ByteSymbols(pattern), ByteSymbols(text), case_fold);
    let (Ok(pattern_text), Ok(text_text)) = (str::from_utf8(pattern), str::from_utf8(text)) else {
        return byte_match();
    };
    if matches_symbols(Utf8Symbols(pattern_text), Utf8Symbols(text_text), case_fold) {
        return true;
    }
    // For ASCII the bytewise match is the character match just refused.
    !(pattern.is_ascii() && text.is_ascii()) && byte_match()
}

/// Matches a whole input using literals, escapes, brackets, `?` and the latest `*` retry point.
/// Adjacent stars collapse; malformed escapes or invalid bracket classes fail rather than retrying.
fn matches_symbols<S: Symbols>(pattern: S, text: S, case_fold: bool) -> bool {
    let mut pattern_at = 0;
    let mut text_at = 0;
    let mut star = None;

    loop {
        let Some((pattern_symbol, next_pattern)) = pattern.next(pattern_at) else {
            if text_at == text.len() {
                return true;
            }
            let Some((retry_pattern, retry_text)) = advance_star(&mut star, text) else {
                return false;
            };
            pattern_at = retry_pattern;
            text_at = retry_text;
            continue;
        };

        if pattern_symbol == STAR {
            pattern_at = next_pattern;
            while let Some((STAR, after_star)) = pattern.next(pattern_at) {
                pattern_at = after_star;
            }
            if pattern_at == pattern.len() {
                return true;
            }
            star = Some((pattern_at, text_at));
            continue;
        }

        let Some((text_symbol, next_text)) = text.next(text_at) else {
            return false;
        };
        let token = match pattern_symbol {
            QUESTION => TokenMatch::Matched(next_pattern),
            escaped if escaped == u32::from(b'\\') => match pattern.next(next_pattern) {
                Some((escaped, after_escape)) => TokenMatch::from_bool(
                    pattern.fold(escaped, case_fold) == text.fold(text_symbol, case_fold),
                    after_escape,
                ),
                None => TokenMatch::Invalid,
            },
            OPEN_BRACKET => match bracket_matches(pattern, next_pattern, text_symbol, case_fold) {
                BracketMatch::Closed {
                    next_pattern,
                    matched,
                } => TokenMatch::from_bool(matched, next_pattern),
                BracketMatch::Unclosed => TokenMatch::from_bool(text_symbol == OPEN_BRACKET, next_pattern),
                BracketMatch::Invalid => TokenMatch::Invalid,
            },
            literal => TokenMatch::from_bool(
                pattern.fold(literal, case_fold) == text.fold(text_symbol, case_fold),
                next_pattern,
            ),
        };

        match token {
            TokenMatch::Matched(next_pattern) => {
                pattern_at = next_pattern;
                text_at = next_text;
            }
            TokenMatch::Mismatch => {
                let Some((retry_pattern, retry_text)) = advance_star(&mut star, text) else {
                    return false;
                };
                pattern_at = retry_pattern;
                text_at = retry_text;
            }
            TokenMatch::Invalid => return false,
        }
    }
}

/// Result of matching a non-star token, carrying the next pattern byte offset only on success.
/// Invalid syntax is distinct from a mismatch that may retry a previous star.
enum TokenMatch {
    Matched(usize),
    Mismatch,
    Invalid,
}

impl TokenMatch {
    /// Converts a comparison into a token result, retaining the pattern cursor only for a match.
    fn from_bool(matched: bool, next_pattern: usize) -> Self {
        if matched {
            Self::Matched(next_pattern)
        } else {
            Self::Mismatch
        }
    }
}

/// Makes the last star consume one more text symbol and updates its saved retry cursor.
/// No saved star or no remaining symbol yields `None` without advancing it.
fn advance_star<S: Symbols>(star: &mut Option<(usize, usize)>, text: S) -> Option<(usize, usize)> {
    let (pattern_at, text_at) = star.as_mut()?;
    let (_, next_text) = text.next(*text_at)?;
    *text_at = next_text;
    Some((*pattern_at, next_text))
}

/// Bracket scan outcome: a closed set's comparison and cursor, a literal unclosed `[`, or bad syntax.
enum BracketMatch {
    Closed {
        next_pattern: usize,
        matched: bool,
    },
    Unclosed,
    Invalid,
}

/// Scans after an opening bracket, accumulating literal, range and named-class matches before negation.
/// Escapes and ranges honor folding; named classes inspect the original target. Unknown classes are
/// invalid unless an earlier member already matched; a missing closing bracket remains literal syntax.
fn bracket_matches<S: Symbols>(pattern: S, mut at: usize, target: u32, case_fold: bool) -> BracketMatch {
    // Step 1: peel off set negation before scanning members, but apply it only after a closing bracket.
    let mut negated = false;
    if let Some((symbol, next)) = pattern.next(at)
        && (symbol == b'!' as u32 || symbol == b'^' as u32)
    {
        negated = true;
        at = next;
    }

    let folded_target = pattern.fold(target, case_fold);
    let mut first = true;
    let mut matched = false;
    loop {
        let Some((mut start, mut next)) = pattern.next(at) else {
            return BracketMatch::Unclosed;
        };
        if start == CLOSE_BRACKET && !first {
            return BracketMatch::Closed {
                next_pattern: next,
                matched: matched != negated,
            };
        }
        first = false;

        // Step 2: resolve escapes and named classes before ranges, since classes use the unfolded target.
        if start == u32::from(b'\\') {
            let Some((escaped, after_escape)) = pattern.next(next) else {
                return BracketMatch::Invalid;
            };
            start = escaped;
            next = after_escape;
        } else if start == OPEN_BRACKET {
            match parse_character_class(pattern, next) {
                ClassParse::Known {
                    class,
                    next,
                } => {
                    matched |= pattern.is_class(class, target);
                    at = next;
                    continue;
                }
                ClassParse::Unknown {
                    ..
                } if !matched => return BracketMatch::Invalid,
                ClassParse::Unknown {
                    next,
                } => {
                    at = next;
                    continue;
                }
                ClassParse::NotClass => {}
            }
        }

        // Step 3: compare a folded range or literal, keeping a closing bracket available for the next turn.
        let folded_start = pattern.fold(start, case_fold);
        let Some((separator, after_separator)) = pattern.next(next) else {
            return BracketMatch::Unclosed;
        };
        if separator == b'-' as u32
            && let Some((mut end, mut after_end)) = pattern.next(after_separator)
            && end != CLOSE_BRACKET
        {
            if end == u32::from(b'\\') {
                let Some((escaped, after_escape)) = pattern.next(after_end) else {
                    return BracketMatch::Invalid;
                };
                end = escaped;
                after_end = after_escape;
            }
            let folded_end = pattern.fold(end, case_fold);
            matched |= folded_start <= folded_target && folded_target <= folded_end;
            at = after_end;
            continue;
        }

        matched |= folded_start == folded_target;
        at = next;
    }
}

/// Named-class parse result separating recognized names, unknown complete names and ordinary brackets.
enum ClassParse {
    Known {
        class: CharacterClass,
        next: usize,
    },
    Unknown {
        next: usize,
    },
    NotClass,
}

/// Recognizes `:name:]` after a nested `[`, preserving the next cursor even for unknown names.
/// Only lowercase ASCII names are class syntax; incomplete or other text is treated as ordinary members.
fn parse_character_class<S: Symbols>(pattern: S, at: usize) -> ClassParse {
    let Some((colon, mut cursor)) = pattern.next(at) else {
        return ClassParse::NotClass;
    };
    if colon != b':' as u32 {
        return ClassParse::NotClass;
    }

    let mut name = [0; 6];
    let mut name_len = 0;
    let mut name_too_long = false;
    loop {
        let Some((symbol, next)) = pattern.next(cursor) else {
            return ClassParse::NotClass;
        };
        if symbol == b':' as u32 {
            let Some((CLOSE_BRACKET, after_class)) = pattern.next(next) else {
                return ClassParse::NotClass;
            };
            let class = if name_too_long {
                None
            } else {
                CharacterClass::from_name(&name[..name_len])
            };
            return match class {
                Some(class) => ClassParse::Known {
                    class,
                    next: after_class,
                },
                None => ClassParse::Unknown {
                    next: after_class,
                },
            };
        }
        if !(b'a' as u32..=b'z' as u32).contains(&symbol) {
            return ClassParse::NotClass;
        }
        if name_len < name.len() {
            name[name_len] = symbol as u8;
            name_len += 1;
        } else {
            name_too_long = true;
        }
        cursor = next;
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    mod escaping {
        use super::*;

        /// Given escaped metacharacters, when matched, then backslash quotes literals inside and outside brackets.
        #[test]
        fn escaped_bytes_match_literally() {
            // Given
            let cases: &[(&[u8], &[u8], bool)] = &[
                (br"\\", br"\", true),
                (br"\?", b"?", true),
                (br"\?", b"x", false),
                (br"[\]]", b"]", true),
                (br"[\\]", br"\", true),
                (br"[\*-\?]", b"/", true),
                (br"\", br"\", false),
            ];
            for &(pattern, text, expected) in cases {
                // When / Then
                assert_eq!(matches(pattern, text, false), expected, "{pattern:?} against {text:?}");
            }
        }
    }

    #[test]
    fn fixed_cases_cover_tmux_syntax() {
        let cases: &[(&[u8], &[u8], bool, bool)] = &[
            (b"", b"", false, true),
            (b"*", b"anything", false, true),
            (b"a?c", b"abc", false, true),
            (b"a\\*b", b"a*b", false, true),
            (b"[a-c]", b"b", false, true),
            (b"[!a-c]", b"z", false, true),
            (b"[^a-c]", b"z", false, true),
            (b"[[:alpha:]][[:digit:]]", b"x7", false, true),
            ("?界".as_bytes(), "世界".as_bytes(), false, true),
            ("Ä*".as_bytes(), "äbc".as_bytes(), true, true),
            (b"*\xff", b"name\xff", false, true),
            (b"?", b"\xff", false, true),
            (b"?", "é".as_bytes(), false, true),
            (b"?", "é".as_bytes(), true, true),
            (b"", b"a", false, false),
            (b"a*", b"a", false, true),
            (b"*a", b"ba", false, true),
            (b"a?c", b"ac", false, false),
            (b"\\", b"\\", false, false),
            (b"[abc]", b"a", false, true),
            (b"[abc]", b"z", false, false),
            (b"[a-z]", b"A", true, true),
            (b"[A-Z]", b"a", true, true),
            (b"[]]", b"]", false, true),
            (b"[!]]", b"]", false, false),
            (b"[\\-]", b"-", false, true),
            (b"[[:alnum:]]", b"7", false, true),
            (b"[[:alpha:]]", "é".as_bytes(), false, true),
            (b"[[:blank:]]", b"\t", false, true),
            (b"[[:cntrl:]]", b"\n", false, true),
            (b"[[:digit:]]", b"7", false, true),
            (b"[[:graph:]]", b"/", false, true),
            (b"[[:lower:]]", b"a", false, true),
            (b"[[:lower:]]", b"A", true, false),
            (b"[[:print:]]", b" ", false, true),
            (b"[[:punct:]]", b"-", false, true),
            (b"[[:space:]]", b"\n", false, true),
            (b"[[:upper:]]", b"A", false, true),
            (b"[[:upper:]]", b"a", true, false),
            (b"[[:xdigit:]]", b"A", false, true),
            ("é*".as_bytes(), "école".as_bytes(), false, true),
            ("[é]".as_bytes(), "é".as_bytes(), false, true),
            (b"[\x80-\xff]", b"\xff", false, true),
        ];
        for &(pattern, text, case_fold, expected) in cases {
            assert_eq!(matches(pattern, text, case_fold), expected, "{pattern:?} against {text:?}");
        }
    }

    /// Given the original wildcard corpus, when matched in both case modes, then all 75,200 glibc results agree.
    #[test]
    fn generated_corpus_matches_frozen_glibc() {
        let atoms: &[&[u8]] = &[
            b"",
            b"a",
            b"A",
            b"7",
            b"-",
            b"]",
            b"*",
            b"?",
            b"\\",
            "é".as_bytes(),
            "É".as_bytes(),
            "界".as_bytes(),
            b"\xff",
        ];
        let fixed_patterns: &[&[u8]] = &[
            b"*",
            b"?",
            b"a*",
            b"*a",
            b"a?c",
            b"a\\*b",
            b"[abc]",
            b"[!abc]",
            b"[^abc]",
            b"[a-z]",
            b"[A-Z]",
            b"[]]",
            b"[!]]",
            b"[\\-]",
            b"[[:alnum:]]",
            b"[[:alpha:]]",
            b"[[:blank:]]",
            b"[[:cntrl:]]",
            b"[[:digit:]]",
            b"[[:graph:]]",
            b"[[:lower:]]",
            b"[[:print:]]",
            b"[[:punct:]]",
            b"[[:space:]]",
            b"[[:upper:]]",
            b"[[:xdigit:]]",
            "é*".as_bytes(),
            "?界".as_bytes(),
            "[é]".as_bytes(),
            b"*\xff",
            b"[\x80-\xff]",
        ];
        let fixed_texts: &[&[u8]] = &[
            b"",
            b"a",
            b"A",
            b"abc",
            b"a*c",
            b"7",
            b"-",
            b"]",
            b" ",
            b"\t",
            b"\n",
            b"/",
            "é".as_bytes(),
            "É".as_bytes(),
            "世界".as_bytes(),
            "α".as_bytes(),
            b"\x80",
            b"\xff",
            b"name\xff",
        ];

        let mut patterns: Vec<Vec<u8>> = fixed_patterns
            .iter()
            .map(|value| value.to_vec())
            .collect();
        for &left in atoms {
            for &right in atoms {
                let mut pattern = Vec::with_capacity(left.len() + right.len() + 1);
                pattern.extend_from_slice(left);
                pattern.push(b'*');
                pattern.extend_from_slice(right);
                patterns.push(pattern);
            }
        }
        let mut texts: Vec<Vec<u8>> = fixed_texts
            .iter()
            .map(|value| value.to_vec())
            .collect();
        for &left in atoms {
            for &right in atoms {
                let mut text = Vec::with_capacity(left.len() + right.len());
                text.extend_from_slice(left);
                text.extend_from_slice(right);
                texts.push(text);
            }
        }

        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        for case_fold in [false, true] {
            for pattern in &patterns {
                for text in &texts {
                    let actual = matches(pattern, text, case_fold);
                    digest = (digest ^ u64::from(actual)).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        assert_eq!(patterns.len() * texts.len() * 2, 75_200);
        // One byte per boolean in case-fold, pattern, text order; captured from glibc in C.UTF-8.
        assert_eq!(digest, 0xc79f_6aea_6ec8_191b);
    }
}
