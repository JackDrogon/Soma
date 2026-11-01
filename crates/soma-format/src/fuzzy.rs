use bstr::BString;
use soma_kernel::cell::{Cell, GRID_DEFAULT_CELL};
use soma_kernel::style::{Align, Style, StyleLinks};
use soma_platform::text_diagnostics::Utf8CharExt;
use soma_text::c_string::c_string_bytes;
use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
use soma_text::width::width_table::WidthTable;

use crate::syntax::format_skip_bytes;

/// Decoded display character with its cell width and offset within an alignment region.
/// Owned records survive style scanning and are later mapped to visible highlight columns.
/// Mirrors tmux's `struct fuzzy_char`.
#[derive(Copy, Clone)]
struct FuzzyCharacter {
    align: Align,
    character: Utf8Char,
    width: u32,
    offset: u32,
}

/// One borrowed query term after stripping inverse, exact, prefix and suffix markers.
/// Its text is nonempty; inverse terms use exact matching and do not add highlights.
/// Mirrors tmux's `struct fuzzy_term` without retaining an allocation for its borrowed text.
struct FuzzyTerm<'a> {
    inverse: bool,
    exact: bool,
    prefix: bool,
    suffix: bool,
    text: &'a [u8],
}

/// Base score for a contiguous match, matching tmux's `FUZZY_BONUS_EXACT`.
pub const FUZZY_BONUS_EXACT: i32 = 1000;
/// Extra score for an anchored prefix match, matching tmux's `FUZZY_BONUS_PREFIX`.
pub const FUZZY_BONUS_PREFIX: i32 = 200;
/// Extra score for an anchored suffix match, matching tmux's `FUZZY_BONUS_SUFFIX`.
pub const FUZZY_BONUS_SUFFIX: i32 = 100;
/// Bonus when the first matched character starts the candidate, matching tmux's `FUZZY_BONUS_START`.
pub const FUZZY_BONUS_START: i32 = 12;
/// Bonus for matching just after a word separator, matching tmux's `FUZZY_BONUS_BOUNDARY`.
pub const FUZZY_BONUS_BOUNDARY: i32 = 8;
/// Score per adjacent matched character, matching tmux's `FUZZY_BONUS_CONSECUTIVE`.
pub const FUZZY_BONUS_CONSECUTIVE: i32 = 6;
/// Score deducted per character before a match, matching tmux's `FUZZY_PENALTY_LEADING`.
pub const FUZZY_PENALTY_LEADING: i32 = 1;
/// Maximum leading characters charged a penalty, matching tmux's `FUZZY_PENALTY_LEADING_MAX`.
pub const FUZZY_PENALTY_LEADING_MAX: i32 = 10;
/// Score deducted per unmatched character inside a match span, matching tmux's `FUZZY_PENALTY_GAP`.
pub const FUZZY_PENALTY_GAP: i32 = 1;

/// Recognizes the single-byte separators that award a word-boundary score bonus.
/// Port of `fuzzy_is_boundary()`.
fn fuzzy_is_boundary(character: &Utf8Char) -> bool {
    const BOUNDARY: &[u8] = b" -_/.:";
    if character.len() != 1 {
        return false;
    }
    BOUNDARY.contains(&character.first_byte())
}
/// Compares raw character bytes, optionally folding only single-byte ASCII characters.
/// Port of `fuzzy_char_equal()`.
fn fuzzy_char_equal(first: &Utf8Char, second: &Utf8Char, fold: bool) -> bool {
    if fold
        && first.len() == 1
        && second.len() == 1
        && first
            .first_byte()
            .is_ascii()
        && second
            .first_byte()
            .is_ascii()
    {
        return first
            .first_byte()
            .eq_ignore_ascii_case(&second.first_byte());
    }
    first.as_bytes() == second.as_bytes()
}
/// Maps an unspecified style alignment to the left region used for highlight placement.
/// Port of `fuzzy_align()`.
fn fuzzy_align(align: Align) -> Align {
    if align == Align::Default {
        return Align::Left;
    }
    align
}
/// Appends a display record and advances that alignment region's width in terminal cells.
/// Port of `fuzzy_add()`.
fn fuzzy_add(characters: &mut Vec<FuzzyCharacter>, align: Align, character: Utf8Char, widths: &mut [u32; 5]) {
    let align_index = align as usize;
    characters.push(FuzzyCharacter {
        align,
        character,
        width: u32::from(character.width()),
        offset: widths[align_index],
    });
    widths[align_index] += u32::from(character.width());
}
/// Decodes at an in-bounds byte offset and returns the next offset.
/// Malformed or incomplete UTF-8 falls back to consuming one byte from the original offset.
/// Port of `fuzzy_decode_one()`.
fn fuzzy_decode_one(utf8: &WidthTable, bytes: &[u8], start: usize) -> (Utf8Char, usize) {
    let mut character = Utf8Char::EMPTY;
    let mut index = start;
    let mut more = character.open(bytes[index]);
    if more == Utf8DecodeStatus::UTF8_MORE {
        loop {
            index += 1;
            if index == bytes.len() || more != Utf8DecodeStatus::UTF8_MORE {
                break;
            }
            more = character.append(utf8, bytes[index]);
        }
        if more == Utf8DecodeStatus::UTF8_DONE {
            return (character, index);
        }
        index = start;
    }
    (Utf8Char::from_byte(bytes[index]), index + 1)
}
/// Scans NUL-bounded styled text into display records and per-alignment cell widths.
/// Calls the style parser in source order, skips control bytes and stops at an unclosed style.
/// Port of `fuzzy_scan()`.
fn fuzzy_scan(
    utf8: &WidthTable,
    text: &[u8],
    mut apply_style: impl FnMut(&mut Style, Cell, &[u8]) -> bool,
) -> (Vec<FuzzyCharacter>, [u32; 5]) {
    let bytes = c_string_bytes(text);
    let mut characters = Vec::new();
    let mut widths = [0; 5];
    let mut current = Align::Left;
    let default_cell = GRID_DEFAULT_CELL;
    let mut style = Style::from(default_cell);
    let hash = Utf8Char::from_byte(b'#');
    let bracket = Utf8Char::from_byte(b'[');
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] == b'#' {
            let mut count = 0;
            while bytes.get(index + count) == Some(&b'#') {
                count += 1;
            }
            if bytes.get(index + count) != Some(&b'[') {
                for _ in 0..count.div_ceil(2) {
                    fuzzy_add(&mut characters, current, hash, &mut widths);
                }
                index += count;
            } else {
                for _ in 0..count / 2 {
                    fuzzy_add(&mut characters, current, hash, &mut widths);
                }
                if count % 2 == 0 {
                    fuzzy_add(&mut characters, current, bracket, &mut widths);
                    index += count + 1;
                } else {
                    let style_start = index + count + 1;
                    let Some(style_end) = format_skip_bytes(None, bytes, style_start, b"]") else {
                        break;
                    };
                    if apply_style(&mut style, default_cell, &bytes[style_start..style_end]) {
                        current = fuzzy_align(style.align);
                    }
                    index = style_end + 1;
                }
            }
        } else {
            let (character, next) = fuzzy_decode_one(utf8, bytes, index);
            index = next;
            if character.len() == 1 && (character.first_byte() <= 0x1f || character.first_byte() >= 0x7f) {
                continue;
            }
            fuzzy_add(&mut characters, current, character, &mut widths);
        }
    }
    (characters, widths)
}
/// Maps a character's region offset to a screen column, or `None` if that region was clipped.
/// Port of `fuzzy_column()`.
fn fuzzy_column(
    character: &FuzzyCharacter,
    start: &[u32; 5],
    source: &[u32; 5],
    visible: &[u32; 5],
) -> Option<u32> {
    let align = character.align as usize;
    if character.offset < source[align] || character.offset >= source[align] + visible[align] {
        return None;
    }
    Some(start[align] + character.offset - source[align])
}
/// Scores ordered, in-bounds match positions using start, boundary, adjacency and gap weights.
/// An empty match scores zero and does not inspect the character array.
/// Port of `fuzzy_score_positions()`.
fn fuzzy_score_positions(positions: &[usize], characters: &[FuzzyCharacter]) -> i32 {
    let mut score = 0;
    if positions.is_empty() {
        return 0;
    }
    if positions[0] == 0 {
        score += FUZZY_BONUS_START;
    } else {
        if fuzzy_is_boundary(&characters[positions[0] - 1].character) {
            score += FUZZY_BONUS_BOUNDARY;
        }
        if positions[0] < FUZZY_PENALTY_LEADING_MAX as usize {
            score -= positions[0] as i32 * FUZZY_PENALTY_LEADING;
        } else {
            score -= FUZZY_PENALTY_LEADING_MAX * FUZZY_PENALTY_LEADING;
        }
    }
    for index in 1..positions.len() {
        if positions[index] == positions[index - 1] + 1 {
            score += FUZZY_BONUS_CONSECUTIVE;
        } else if fuzzy_is_boundary(&characters[positions[index] - 1].character) {
            score += FUZZY_BONUS_BOUNDARY;
        }
    }
    let span = positions[positions.len() - 1] - positions[0] + 1;
    let gap = span - positions.len();
    score -= gap as i32 * FUZZY_PENALTY_GAP;
    score
}
/// Finds a subsequence forwards, then tightens it backwards before adding score and highlights.
/// Returns false for empty input or a missing subsequence; `matched` must cover all characters.
/// Port of `fuzzy_match_fuzzy()`.
fn fuzzy_match_fuzzy(
    token: &[Utf8Char],
    characters: &[FuzzyCharacter],
    fold: bool,
    score: &mut i32,
    matched: &mut [u8],
) -> bool {
    if token.is_empty() || characters.is_empty() {
        return false;
    }

    let mut positions = vec![0usize; token.len()];
    let mut character_index = 0;
    for (token_index, token_character) in token
        .iter()
        .enumerate()
    {
        while character_index != characters.len()
            && !fuzzy_char_equal(token_character, &characters[character_index].character, fold)
        {
            character_index += 1;
        }
        if character_index == characters.len() {
            return false;
        }
        positions[token_index] = character_index;
        character_index += 1;
    }

    character_index = positions[token.len() - 1];
    let mut token_index = token.len();
    while token_index > 0 {
        let mut found = false;
        loop {
            if fuzzy_char_equal(&token[token_index - 1], &characters[character_index].character, fold) {
                positions[token_index - 1] = character_index;
                found = true;
                break;
            }
            if character_index == 0 {
                break;
            }
            character_index -= 1;
        }
        if !found {
            return false;
        }
        if token_index != 1 {
            character_index -= 1;
        }
        token_index -= 1;
    }

    *score += fuzzy_score_positions(&positions, characters);
    for position in positions {
        matched[position] = 1;
    }
    true
}
/// Scores an in-bounds contiguous match with optional edge bonuses and trailing-text penalty.
/// Port of `fuzzy_score_exact()`.
fn fuzzy_score_exact(
    start: usize,
    token_len: usize,
    character_count: usize,
    characters: &[FuzzyCharacter],
    prefix: bool,
    suffix: bool,
) -> i32 {
    let mut score = FUZZY_BONUS_EXACT + token_len as i32 * FUZZY_BONUS_CONSECUTIVE;
    if prefix {
        score += FUZZY_BONUS_PREFIX;
    }
    if suffix {
        score += FUZZY_BONUS_SUFFIX;
    }
    if start == 0 {
        score += FUZZY_BONUS_START;
    } else if fuzzy_is_boundary(&characters[start - 1].character) {
        score += FUZZY_BONUS_BOUNDARY;
    }
    if start < FUZZY_PENALTY_LEADING_MAX as usize {
        score -= start as i32 * FUZZY_PENALTY_LEADING;
    } else {
        score -= FUZZY_PENALTY_LEADING_MAX * FUZZY_PENALTY_LEADING;
    }
    if !prefix && !suffix {
        score -= (character_count - (start + token_len)) as i32;
    }
    score
}
/// Selects the highest-scoring contiguous match allowed by prefix and suffix constraints.
/// Adds its score and optional highlights only on success; ties retain the first candidate.
/// Port of `fuzzy_match_exact()`; highlight storage must cover all characters when supplied.
fn fuzzy_match_exact(
    token: &[Utf8Char],
    characters: &[FuzzyCharacter],
    fold: bool,
    prefix: bool,
    suffix: bool,
    score: &mut i32,
    matched: Option<&mut [u8]>,
) -> bool {
    if token.is_empty() || token.len() > characters.len() {
        return false;
    }

    let (start, end) = if prefix && suffix {
        if token.len() != characters.len() {
            return false;
        }
        (0, 1)
    } else if prefix {
        (0, 1)
    } else if suffix {
        let start = characters.len() - token.len();
        (start, start + 1)
    } else {
        (0, characters.len() - token.len() + 1)
    };

    let mut best = 0;
    let mut best_score = None;
    for candidate in start..end {
        let candidate_characters = &characters[candidate..candidate + token.len()];
        if !token
            .iter()
            .zip(candidate_characters)
            .all(|(token_character, character)| fuzzy_char_equal(token_character, &character.character, fold))
        {
            continue;
        }
        let value = fuzzy_score_exact(candidate, token.len(), characters.len(), characters, prefix, suffix);
        if best_score.is_none_or(|current| value > current) {
            best = candidate;
            best_score = Some(value);
        }
    }
    let Some(best_score) = best_score else {
        return false;
    };
    *score += best_score;
    if let Some(matched) = matched {
        matched[best..best + token.len()].fill(1);
    }
    true
}
/// Borrows a query term after interpreting `!`, apostrophe, `^` and `$` markers.
/// Returns `None` if removing the markers leaves no text to match.
/// Port of `fuzzy_parse_term()`.
fn fuzzy_parse_term(mut text: &[u8]) -> Option<FuzzyTerm<'_>> {
    let inverse = text.first() == Some(&b'!');
    if inverse {
        text = &text[1..];
    }
    if text.is_empty() {
        return None;
    }

    let mut exact = inverse;
    let mut prefix = false;
    if text[0] == b'\'' {
        exact = true;
        text = &text[1..];
    } else if text[0] == b'^' {
        exact = true;
        prefix = true;
        text = &text[1..];
    }
    if text.is_empty() {
        return None;
    }

    let suffix = text.last() == Some(&b'$');
    if suffix {
        exact = true;
        text = &text[..text.len() - 1];
    }
    if text.is_empty() {
        return None;
    }
    Some(FuzzyTerm {
        inverse,
        exact,
        prefix,
        suffix,
        text,
    })
}

/// Decodes and evaluates one parsed term, adding score only for a positive successful match.
/// Inverse terms negate exact-match success without contributing score or highlights.
/// Port of `fuzzy_match_term()` with scratch shared across terms and bounded by the candidate text.
fn fuzzy_match_term(
    utf8: &WidthTable,
    term: &FuzzyTerm<'_>,
    characters: &[FuzzyCharacter],
    fold: bool,
    score: &mut i32,
    matched: &mut [u8],
    token: &mut Vec<Utf8Char>,
) -> bool {
    let text = term.text;
    token.clear();
    let mut index = 0;
    while index != text.len() {
        if token.len() == characters.len() {
            return term.inverse;
        }
        let (character, next) = fuzzy_decode_one(utf8, text, index);
        index = next;
        token.push(character);
    }

    let mut value = 0;
    let matched_term = if term.exact {
        let highlights = if term.inverse { None } else { Some(&mut *matched) };
        fuzzy_match_exact(token, characters, fold, term.prefix, term.suffix, &mut value, highlights)
    } else {
        fuzzy_match_fuzzy(token, characters, fold, &mut value, matched)
    };
    if term.inverse {
        return !matched_term;
    }
    if !matched_term {
        return false;
    }
    *score += value;
    true
}

/// Requires every space-delimited term to match, resetting the group's score first.
/// Returns false for an empty group, an invalid term or any failed term; highlights are scratch state.
/// Port of `fuzzy_match_group()`.
fn fuzzy_match_group(
    utf8: &WidthTable,
    group: &[u8],
    characters: &[FuzzyCharacter],
    fold: bool,
    score: &mut i32,
    matched: &mut [u8],
    token: &mut Vec<Utf8Char>,
) -> bool {
    let mut index = 0;
    let mut any = false;
    *score = 0;
    while index != group.len() {
        while group.get(index) == Some(&b' ') {
            index += 1;
        }
        if index == group.len() {
            break;
        }
        let start = index;
        while index != group.len() && group[index] != b' ' {
            index += 1;
        }
        let Some(term) = fuzzy_parse_term(&group[start..index]) else {
            return false;
        };
        any = true;
        if !fuzzy_match_term(utf8, &term, characters, fold, score, matched, token) {
            return false;
        }
    }
    any
}
/// Return the highlighted columns for the best matching query group, if any.
/// Style directives in `text` register their hyperlinks in `links`, as tmux does while scanning.
/// Returns a packed cell-column bitmask; zero width or no matching group returns `None`.
/// An empty query succeeds with no highlights. Failed matches leave the optional score unchanged.
/// Port of `fuzzy_match()`; smart-case folding is limited to ASCII, and score ties keep the first group.
pub fn fuzzy_match(
    utf8: &WidthTable,
    links: &impl StyleLinks,
    pattern: &[u8],
    text: &[u8],
    width: u32,
    mut score: Option<&mut u32>,
) -> Option<BString> {
    // Step 1: handle zero/empty queries before style scanning can register hyperlinks.
    if width == 0 {
        return None;
    }

    let pattern_bytes = c_string_bytes(pattern);
    if pattern_bytes
        .iter()
        .all(|byte| *byte == b' ' || *byte == b'|')
    {
        if let Some(score) = score.as_deref_mut() {
            *score = 0;
        }
        return Some(BString::from(vec![0; ((width + 7) >> 3) as usize]));
    }

    // Step 2: score alternative groups on the decoded text; strict improvement preserves first-group ties.
    let fold = !pattern_bytes
        .iter()
        .any(u8::is_ascii_uppercase);
    let (characters, widths) = fuzzy_scan(utf8, text, |style, base, text| {
        style
            .parse(links, base, text)
            .is_ok()
    });
    let mut matched = vec![
        0;
        characters
            .len()
            .max(1)
    ];
    let mut best = matched.clone();
    let mut token = Vec::with_capacity(
        pattern_bytes
            .len()
            .min(characters.len()),
    );
    let mut best_score = None;
    let mut index = 0;
    while index != pattern_bytes.len() {
        while matches!(pattern_bytes.get(index), Some(b' ' | b'|')) {
            index += 1;
        }
        if index == pattern_bytes.len() {
            break;
        }
        let start = index;
        while index != pattern_bytes.len() && pattern_bytes[index] != b'|' {
            index += 1;
        }
        matched.fill(0);
        let mut group_score = 0;
        let group = &pattern_bytes[start..index];
        if fuzzy_match_group(utf8, group, &characters, fold, &mut group_score, &mut matched, &mut token)
            && best_score.is_none_or(|current| group_score > current)
        {
            best_score = Some(group_score);
            best.copy_from_slice(&matched);
        }
    }
    let best_score = best_score?;
    // Step 3: project highlights through the same alignment clipping used by format drawing.
    let mask = fuzzy_highlight_columns(&characters, &widths, &best, width);
    if let Some(score) = score {
        *score = best_score.max(0) as u32;
    }
    Some(BString::from(mask))
}

/// Projects matched character flags into visible cell-column bits after alignment clipping.
/// Port of `fuzzy_match()`'s final layout stage; `best` covers the decoded character snapshot.
/// # Panics
/// Panics if the supplied match flags do not cover every character.
fn fuzzy_highlight_columns(
    characters: &[FuzzyCharacter],
    widths: &[u32; 5],
    best: &[u8],
    width: u32,
) -> Vec<u8> {
    let mut width_left = widths[Align::Left as usize];
    let mut width_centre = widths[Align::Centre as usize];
    let mut width_right = widths[Align::Right as usize];
    let mut width_absolute_centre = widths[Align::AbsoluteCentre as usize];
    while width_left + width_centre + width_right > width {
        if width_centre > 0 {
            width_centre -= 1;
        } else if width_right > 0 {
            width_right -= 1;
        } else {
            width_left -= 1;
        }
    }
    if width_absolute_centre > width {
        width_absolute_centre = width;
    }

    let mut start = [0; 5];
    let mut source = [0; 5];
    let mut visible = [0; 5];
    start[Align::Right as usize] = width - width_right;
    source[Align::Right as usize] = widths[Align::Right as usize] - width_right;
    visible[Align::Left as usize] = width_left;
    visible[Align::Right as usize] = width_right;
    start[Align::Centre as usize] = width_left + (width - width_right - width_left) / 2 - width_centre / 2;
    source[Align::Centre as usize] = widths[Align::Centre as usize] / 2 - width_centre / 2;
    visible[Align::Centre as usize] = width_centre;
    start[Align::AbsoluteCentre as usize] = (width - width_absolute_centre) / 2;
    visible[Align::AbsoluteCentre as usize] = width_absolute_centre;

    let mut mask = vec![0; ((width + 7) >> 3) as usize];
    for (index, character) in characters
        .iter()
        .enumerate()
    {
        if best[index] == 0 {
            continue;
        }
        if let Some(column) = fuzzy_column(character, &start, &source, &visible) {
            for offset in 0..character.width {
                let bit = column + offset;
                if bit >= width {
                    break;
                }
                mask[(bit >> 3) as usize] |= 1 << (bit & 0x7);
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use soma_emulator::hyperlinks::HyperlinkStore;
    use soma_emulator::style_links::StyleHyperlinkStore;

    use super::{Utf8Char, WidthTable, fuzzy_char_equal, fuzzy_match};

    fn style_links() -> StyleHyperlinkStore {
        StyleHyperlinkStore::with_store(Rc::new(RefCell::new(HyperlinkStore::new(Rc::default()))))
    }

    #[test]
    fn oversized_terms_stop_decoding_at_the_candidate_character_count() {
        use super::{fuzzy_match_term, fuzzy_parse_term, fuzzy_scan};

        let utf8 = WidthTable::default();
        let (characters, _) = fuzzy_scan(&utf8, "界a".as_bytes(), |_, _, _| true);
        let mut matched = vec![0; characters.len()];
        let mut token = Vec::with_capacity(characters.len());
        let mut score = 77;
        for pattern in ["界ab", "!界ab", "'界ab", "!界ab$"] {
            let term = fuzzy_parse_term(pattern.as_bytes()).unwrap();
            assert_eq!(
                fuzzy_match_term(&utf8, &term, &characters, true, &mut score, &mut matched, &mut token),
                term.inverse,
                "{pattern}"
            );
            assert_eq!(token.len(), characters.len());
            assert_eq!(token.capacity(), characters.len());
            assert_eq!(score, 77);
            assert_eq!(matched, [0, 0]);
        }
    }

    #[test]
    fn character_limits_keep_utf8_inverse_empty_text_and_alternatives() {
        let utf8 = WidthTable::default();
        let links = style_links();
        for (pattern, text, expected) in [
            ("界a", "界a", Some(0b111)),
            ("界ab", "界a", None),
            ("!界ab", "界a", Some(0)),
            ("x", "", None),
            ("!x", "", Some(0)),
            ("toolong | a", "a", Some(1)),
        ] {
            assert_eq!(
                fuzzy_match(&utf8, &links, pattern.as_bytes(), text.as_bytes(), 3, None),
                expected.map(|mask| vec![mask].into()),
                "{pattern:?} against {text:?}"
            );
        }
    }

    mod alternatives {
        use super::{WidthTable, fuzzy_match, style_links};

        /// Given equally scored exact alternatives, when matched, then the first alternative owns the highlights.
        #[test]
        fn equal_scores_keep_the_first_group() {
            // Given
            let utf8 = WidthTable::default();
            let links = style_links();
            let mut score = 0;

            // When
            let mask = fuzzy_match(&utf8, &links, b"'b | 'c", b"abc", 3, Some(&mut score)).unwrap();

            // Then
            assert_eq!(mask, [0b0000_0010]);
            assert_eq!(score, 1004);
        }

        /// Given only nonmatching alternatives, when matched, then no mask is returned and the score is untouched.
        #[test]
        fn absent_groups_leave_the_score_untouched() {
            // Given
            let utf8 = WidthTable::default();
            let links = style_links();
            let mut score = 77;

            // When
            let mask = fuzzy_match(&utf8, &links, b"x | z", b"abc", 3, Some(&mut score));

            // Then
            assert_eq!(mask, None);
            assert_eq!(score, 77);
        }
    }

    #[test]
    fn character_comparison_preserves_raw_byte_edges() {
        assert!(fuzzy_char_equal(&Utf8Char::EMPTY, &Utf8Char::EMPTY, false));
        assert!(fuzzy_char_equal(&Utf8Char::from_byte(0), &Utf8Char::from_byte(0), false));
        assert!(fuzzy_char_equal(&Utf8Char::from_byte(0xff), &Utf8Char::from_byte(0xff), true));
        assert!(fuzzy_char_equal(&Utf8Char::from_byte(b'A'), &Utf8Char::from_byte(b'a'), true));
        assert!(!fuzzy_char_equal(&Utf8Char::from_byte(b'A'), &Utf8Char::from_byte(b'a'), false));

        let bytes = [b'x'; Utf8Char::CAPACITY];
        let character = Utf8Char::from_parts(&bytes, 1);
        assert!(fuzzy_char_equal(&character, &character, false));
    }

    #[test]
    fn returns_owned_highlight_columns_and_score() {
        let utf8 = WidthTable::default();
        let links = style_links();
        let mut score = 0;
        let mask = fuzzy_match(&utf8, &links, b"ac", b"abc", 3, Some(&mut score)).unwrap();
        assert_eq!(mask, [0b0000_0101]);
        assert!(score > 0);
        assert!(fuzzy_match(&utf8, &links, b"z", b"abc", 3, None).is_none());
    }
}
