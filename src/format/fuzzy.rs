use crate::format::format_skip;
pub use crate::platform::libc_bindings::bitstr_t;
pub use crate::platform::libc_bindings::u_int;
use crate::platform::libc_bindings::{calloc, tolower};
use crate::terminal::grid::grid_default_cell;
use crate::terminal::style::{Align, Style, style_parse};
use crate::terminal::utf8::{Utf8Char, utf8_append, utf8_open, utf8_state};
use std::ffi::CStr;
use std::ptr;

#[derive(Copy, Clone)]
struct FuzzyCharacter {
    align: Align,
    character: Utf8Char,
    width: u32,
    offset: u32,
}

struct FuzzyTerm<'a> {
    inverse: bool,
    exact: bool,
    prefix: bool,
    suffix: bool,
    text: &'a [u8],
}
pub const FUZZY_BONUS_EXACT: i32 = 1000 as i32;
pub const FUZZY_BONUS_PREFIX: i32 = 200 as i32;
pub const FUZZY_BONUS_SUFFIX: i32 = 100 as i32;
pub const FUZZY_BONUS_START: i32 = 12 as i32;
pub const FUZZY_BONUS_BOUNDARY: i32 = 8 as i32;
pub const FUZZY_BONUS_CONSECUTIVE: i32 = 6 as i32;
pub const FUZZY_PENALTY_LEADING: i32 = 1 as i32;
pub const FUZZY_PENALTY_LEADING_MAX: i32 = 10 as i32;
pub const FUZZY_PENALTY_GAP: i32 = 1 as i32;
fn fuzzy_is_boundary(character: &Utf8Char) -> bool {
    const BOUNDARY: &[u8] = b" -_/.:";
    if character.len() != 1 {
        return false;
    }
    BOUNDARY.contains(&character.first_byte())
}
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
        // SAFETY: `tolower` accepts every value representable as `u8`.
        let (first, second) =
            unsafe { (tolower(i32::from(first.first_byte())), tolower(i32::from(second.first_byte()))) };
        return first == second;
    }
    first.as_bytes() == second.as_bytes()
}
fn fuzzy_align(align: Align) -> Align {
    if align == Align::Default {
        return Align::Left;
    }
    return align;
}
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
fn fuzzy_decode_one(bytes: &[u8], start: usize, end: usize, character: &mut Utf8Char) -> usize {
    let mut index = start;
    // SAFETY: `character` is a live mutable reference.
    let mut more = unsafe { utf8_open(character, bytes[index]) };
    if more.0 == utf8_state::UTF8_MORE.0 {
        loop {
            index += 1;
            if index == end || more.0 != utf8_state::UTF8_MORE.0 {
                break;
            }
            // SAFETY: `character` holds the sequence started above.
            more = unsafe { utf8_append(character, bytes[index]) };
        }
        if more.0 == utf8_state::UTF8_DONE.0 {
            return index;
        }
        index = start;
    }
    *character = Utf8Char::from_byte(bytes[index]);
    index + 1
}
fn fuzzy_scan(text: &CStr) -> (Vec<FuzzyCharacter>, [u32; 5]) {
    let bytes = text.to_bytes();
    let mut characters = Vec::new();
    let mut widths = [0; 5];
    let mut current = Align::Left;
    let default_cell = grid_default_cell;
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
                    // SAFETY: both pointers refer to NUL-terminated strings, and `style_start` is within `text`.
                    let style_end = unsafe {
                        format_skip(
                            text.as_ptr()
                                .add(style_start),
                            c"]".as_ptr(),
                        )
                    };
                    if style_end.is_null() {
                        break;
                    }
                    // SAFETY: `format_skip` returns a pointer into the same `text` string.
                    let style_end = unsafe { style_end.offset_from(text.as_ptr()) as usize };
                    // SAFETY: the style bytes are a bounded slice from the live input string.
                    if unsafe { style_parse(&mut style, default_cell, &bytes[style_start..style_end]) }.is_ok() {
                        current = fuzzy_align(style.align);
                    }
                    index = style_end + 1;
                }
            }
        } else {
            let mut character = Utf8Char::EMPTY;
            index = fuzzy_decode_one(bytes, index, bytes.len(), &mut character);
            if character.len() == 1 && (character.first_byte() <= 0x1f || character.first_byte() >= 0x7f) {
                continue;
            }
            fuzzy_add(&mut characters, current, character, &mut widths);
        }
    }
    (characters, widths)
}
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
fn fuzzy_decode(token: &[u8]) -> Vec<Utf8Char> {
    let mut characters = Vec::new();
    let mut index = 0;
    while index != token.len() {
        let mut character = Utf8Char::EMPTY;
        index = fuzzy_decode_one(token, index, token.len(), &mut character);
        characters.push(character);
    }
    characters
}
fn fuzzy_score_positions(positions: &[usize], characters: &[FuzzyCharacter]) -> i32 {
    let mut score: i32 = 0 as i32;
    if positions.is_empty() {
        return 0 as i32;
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
    return score;
}
fn fuzzy_match_fuzzy(
    token: &[Utf8Char],
    characters: &[FuzzyCharacter],
    fold: bool,
    score: &mut i32,
    matched: &mut [::core::ffi::c_char],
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
fn fuzzy_match_exact(
    token: &[Utf8Char],
    characters: &[FuzzyCharacter],
    fold: bool,
    prefix: bool,
    suffix: bool,
    score: &mut i32,
    matched: Option<&mut [::core::ffi::c_char]>,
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

fn fuzzy_match_term(
    term: &FuzzyTerm<'_>,
    characters: &[FuzzyCharacter],
    fold: bool,
    score: &mut i32,
    matched: &mut [::core::ffi::c_char],
) -> bool {
    let token = fuzzy_decode(term.text);
    let mut value = 0;
    let matched_term = if term.exact {
        let highlights = if term.inverse { None } else { Some(&mut *matched) };
        fuzzy_match_exact(&token, characters, fold, term.prefix, term.suffix, &mut value, highlights)
    } else {
        fuzzy_match_fuzzy(&token, characters, fold, &mut value, matched)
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

fn fuzzy_match_group(
    group: &[u8],
    characters: &[FuzzyCharacter],
    fold: bool,
    score: &mut i32,
    matched: &mut [::core::ffi::c_char],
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
        if !fuzzy_match_term(&term, characters, fold, score, matched) {
            return false;
        }
    }
    any
}
/// Return the highlighted columns for the best matching query group, if any.
pub unsafe fn fuzzy_match(
    pattern: *const ::core::ffi::c_char,
    text: *const ::core::ffi::c_char,
    width: u_int,
    score: *mut u_int,
) -> *mut bitstr_t {
    if width == 0 {
        return ptr::null_mut();
    }

    let pattern = CStr::from_ptr(pattern);
    let pattern_bytes = pattern.to_bytes();
    if pattern_bytes
        .iter()
        .all(|byte| *byte == b' ' || *byte == b'|')
    {
        if !score.is_null() {
            *score = 0;
        }
        return calloc(((width + 7) >> 3) as usize, size_of::<bitstr_t>()) as *mut bitstr_t;
    }

    let fold = !pattern_bytes
        .iter()
        .any(u8::is_ascii_uppercase);
    let (characters, widths) = fuzzy_scan(CStr::from_ptr(text));
    let mut matched = vec![
        0;
        characters
            .len()
            .max(1)
    ];
    let mut best = matched.clone();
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
        if fuzzy_match_group(&pattern_bytes[start..index], &characters, fold, &mut group_score, &mut matched) {
            if best_score.is_none_or(|current| group_score > current) {
                best_score = Some(group_score);
                best.copy_from_slice(&matched);
            }
        }
    }
    let Some(best_score) = best_score else {
        return ptr::null_mut();
    };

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

    let mask = calloc(((width + 7) >> 3) as usize, size_of::<bitstr_t>()) as *mut bitstr_t;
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
                let byte = mask.add((bit >> 3) as usize);
                *byte |= 1 << (bit & 0x7);
            }
        }
    }
    if !score.is_null() {
        *score = best_score.max(0) as u32;
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
