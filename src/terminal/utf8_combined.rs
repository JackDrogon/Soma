#![deny(unsafe_code)]

//! Which characters join the one before them into a single cell: zero width joiners,
//! variation selectors, emoji modifiers, regional indicator pairs and Hangul Jamo.

use crate::platform::libc_bindings::wchar_t;
use crate::terminal::utf8::{Utf8Char, character_to_wide};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct HangulJamoState(pub u32);
impl HangulJamoState {
    pub const HANGULJAMO_STATE_NOT_HANGULJAMO: Self = Self(0);
    pub const HANGULJAMO_STATE_CHOSEONG: Self = Self(1);
    pub const HANGULJAMO_STATE_COMPOSABLE: Self = Self(2);
    pub const HANGULJAMO_STATE_NOT_COMPOSABLE: Self = Self(3);
}

/// U+200D ZERO WIDTH JOINER.
const ZERO_WIDTH_JOINER: &[u8] = "\u{200d}".as_bytes();
/// U+FE0F VARIATION SELECTOR-16, emoji presentation.
const EMOJI_VARIATION_SELECTOR: &[u8] = "\u{fe0f}".as_bytes();
/// U+3164 HANGUL FILLER.
const HANGUL_FILLER: &[u8] = "\u{3164}".as_bytes();

/// Whether `character` ends with a zero width joiner.
pub fn utf8_has_zwj(character: &Utf8Char) -> bool {
    character
        .as_bytes()
        .ends_with(ZERO_WIDTH_JOINER)
}

/// Whether `character` is exactly a zero width joiner.
pub fn utf8_is_zwj(character: &Utf8Char) -> bool {
    character.as_bytes() == ZERO_WIDTH_JOINER
}

/// Whether `character` is the emoji variation selector.
pub fn utf8_is_vs(character: &Utf8Char) -> bool {
    character.as_bytes() == EMOJI_VARIATION_SELECTOR
}

/// Whether `character` is the Hangul filler.
pub fn utf8_is_hangul_filler(character: &Utf8Char) -> bool {
    character.as_bytes() == HANGUL_FILLER
}

/// U+1F1E6 to U+1F1FF, the letters flags are spelled with.
#[inline]
fn is_regional_indicator(codepoint: wchar_t) -> bool {
    (0x1f1e6..=0x1f1ff).contains(&codepoint)
}

/// Regional indicators encoded anywhere in `bytes` (F0 9F 87 A6 to F0 9F 87 BF).
fn regional_indicator_count(bytes: &[u8]) -> usize {
    bytes
        .windows(4)
        .filter(|sequence| matches!(sequence, [0xf0, 0x9f, 0x87, 0xa6..=0xbf]))
        .count()
}

/// Whether `add` joins `with`: a second regional indicator completing a flag, or an
/// emoji that takes a skin tone next to a skin tone modifier.
fn should_combine(with: &Utf8Char, add: &Utf8Char) -> bool {
    let Some(with_codepoint) = character_to_wide(with) else {
        return false;
    };
    let Some(add_codepoint) = character_to_wide(add) else {
        return false;
    };
    if is_regional_indicator(add_codepoint) && is_regional_indicator(with_codepoint) {
        return regional_indicator_count(with.as_bytes()) == 1 && regional_indicator_count(add.as_bytes()) == 1;
    }
    let takes_skin_tone = matches!(
        add_codepoint,
        0x1f44b..=0x1f450
            | 0x1f466..=0x1f469
            | 0x1f46e
            | 0x1f470..=0x1f478
            | 0x1f47c
            | 0x1f481..=0x1f483
            | 0x1f485..=0x1f487
            | 0x1f4aa
            | 0x1f575
            | 0x1f57a
            | 0x1f590
            | 0x1f595
            | 0x1f596
            | 0x1f645..=0x1f647
            | 0x1f64b..=0x1f64f
            | 0x1f6b4..=0x1f6b6
            | 0x1f926
            | 0x1f937..=0x1f939
            | 0x1f93d
            | 0x1f93e
            | 0x1f9b5
            | 0x1f9b6
            | 0x1f9b8
            | 0x1f9b9
            | 0x1f9cd..=0x1f9cf
            | 0x1f9d1..=0x1f9df
    );
    takes_skin_tone && (0x1f3fb..=0x1f3ff).contains(&with_codepoint)
}

/// Whether `with` and `add` form a regional-indicator pair or an emoji skin-tone sequence.
pub fn utf8_should_combine(with: &Utf8Char, add: &Utf8Char) -> bool {
    should_combine(with, add)
}

/// The Hangul Jamo blocks (U+1100-U+11FF, U+A960-U+A97F, U+D7B0-U+D7FF) split by the
/// part of a syllable a letter can be and by age.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JamoSubclass {
    NotJamo,
    Choseong,
    OldChoseong,
    ChoseongFiller,
    JungseongFiller,
    Jungseong,
    OldJungseong,
    Jongseong,
    OldJongseong,
    ExtendedOldChoseong,
    ExtendedOldJungseong,
    ExtendedOldJongseong,
}

/// The part of a syllable a Jamo letter is: initial consonant, vowel or final consonant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum JamoClass {
    NotJamo,
    Choseong,
    Jungseong,
    Jongseong,
}

impl From<JamoSubclass> for JamoClass {
    fn from(subclass: JamoSubclass) -> Self {
        match subclass {
            JamoSubclass::Choseong
            | JamoSubclass::ChoseongFiller
            | JamoSubclass::OldChoseong
            | JamoSubclass::ExtendedOldChoseong => Self::Choseong,
            JamoSubclass::Jungseong
            | JamoSubclass::JungseongFiller
            | JamoSubclass::OldJungseong
            | JamoSubclass::ExtendedOldJungseong => Self::Jungseong,
            JamoSubclass::Jongseong | JamoSubclass::OldJongseong | JamoSubclass::ExtendedOldJongseong => {
                Self::Jongseong
            }
            JamoSubclass::NotJamo => Self::NotJamo,
        }
    }
}

/// The subclass of the three-byte UTF-8 sequence `bytes`.
fn jamo_subclass(bytes: [u8; 3]) -> JamoSubclass {
    match bytes {
        [0xe1, 0x84, 0x80..=0x92] => JamoSubclass::Choseong,
        [0xe1, 0x84, 0x93..=0xbf] => JamoSubclass::OldChoseong,
        [0xe1, 0x85, 0x9f] => JamoSubclass::ChoseongFiller,
        [0xe1, 0x85, 0xa0] => JamoSubclass::JungseongFiller,
        [0xe1, 0x85, 0x80..=0x9e] => JamoSubclass::OldChoseong,
        [0xe1, 0x85, 0xa1..=0xb5] => JamoSubclass::Jungseong,
        [0xe1, 0x85, 0xb6..=0xbf] => JamoSubclass::OldJungseong,
        [0xe1, 0x86, 0x80..=0xa7] => JamoSubclass::OldJungseong,
        [0xe1, 0x86, 0xa8..=0xbf] => JamoSubclass::Jongseong,
        [0xe1, 0x87, 0x80..=0x82] => JamoSubclass::Jongseong,
        [0xe1, 0x87, 0x83..=0xbf] => JamoSubclass::OldJongseong,
        [0xea, 0xa5, 0xa0..=0xbc] => JamoSubclass::ExtendedOldChoseong,
        [0xed, 0x9e, 0xb0..=0xbf] => JamoSubclass::ExtendedOldJungseong,
        [0xed, 0x9f, 0x80..=0x86] => JamoSubclass::ExtendedOldJungseong,
        [0xed, 0x9f, 0x8b..=0xbb] => JamoSubclass::ExtendedOldJongseong,
        _ => JamoSubclass::NotJamo,
    }
}

#[inline]
fn jamo_class(bytes: [u8; 3]) -> JamoClass {
    jamo_subclass(bytes).into()
}

/// How `character` relates to `previous`: an initial consonant starts a syllable, and a
/// vowel after an initial consonant or a final consonant after a vowel continues one.
fn jamo_state(previous: &Utf8Char, character: &Utf8Char) -> HangulJamoState {
    let Ok(bytes) = <[u8; 3]>::try_from(character.as_bytes()) else {
        return HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO;
    };
    let class_before = match jamo_class(bytes) {
        JamoClass::NotJamo => return HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO,
        JamoClass::Choseong => return HangulJamoState::HANGULJAMO_STATE_CHOSEONG,
        JamoClass::Jungseong => JamoClass::Choseong,
        JamoClass::Jongseong => JamoClass::Jungseong,
    };
    // `previous` may already hold a combined sequence; its last letter is what counts.
    match previous
        .as_bytes()
        .last_chunk::<3>()
    {
        Some(&last) if jamo_class(last) == class_before => HangulJamoState::HANGULJAMO_STATE_COMPOSABLE,
        _ => HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE,
    }
}

/// How `character` extends the Hangul Jamo sequence ending in `previous`.
pub fn hanguljamo_check_state(previous: &Utf8Char, character: &Utf8Char) -> HangulJamoState {
    jamo_state(previous, character)
}

// Checked against the C2Rust translation with the differential run described in
// `terminal::utf8`'s tests (every Jamo lead-byte sequence against seven predecessors and
// the emoji planes against flags and skin tones); these cases pin each rule.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::utf8::tests::utf8_ctype;

    fn character(text: &str) -> Utf8Char {
        Utf8Char::from_parts(text.as_bytes(), 1)
    }

    #[test]
    fn joiner_selector_and_filler_match_whole_characters() {
        let joined = character("\u{1f468}\u{200d}");
        assert!(utf8_has_zwj(&joined));
        assert!(!utf8_is_zwj(&joined));
        assert!(utf8_is_zwj(&character("\u{200d}")));
        assert!(!utf8_has_zwj(&character("a")));
        assert!(utf8_is_vs(&character("\u{fe0f}")));
        assert!(!utf8_is_vs(&character("\u{fe0e}")));
        assert!(utf8_is_hangul_filler(&character("\u{3164}")));
    }

    #[test]
    fn flags_pair_once_and_skin_tones_follow_the_emoji_that_take_them() {
        let _ctype = utf8_ctype();
        let letter_a = character("\u{1f1e6}");
        let letter_b = character("\u{1f1e7}");
        assert!(should_combine(&letter_a, &letter_b));
        assert!(!should_combine(&character("\u{1f1e6}\u{1f1e7}"), &letter_b));

        let skin_tone = character("\u{1f3fd}");
        assert!(should_combine(&skin_tone, &character("\u{1f44b}")));
        assert!(should_combine(&skin_tone, &character("\u{1f9df}")));
        assert!(!should_combine(&skin_tone, &character("\u{1f600}")));
        assert!(!should_combine(&character("\u{1f44b}"), &skin_tone));
        // Bytes that do not decode never combine.
        assert!(!should_combine(&Utf8Char::from_parts(b"\xff", 1), &letter_b));
    }

    #[test]
    fn jamo_compose_initial_vowel_final() {
        let initial = character("\u{1100}");
        let vowel = character("\u{1161}");
        let last = character("\u{11a8}");
        let state = |previous: &Utf8Char, next: &Utf8Char| jamo_state(previous, next);
        assert!(state(&Utf8Char::EMPTY, &initial) == HangulJamoState::HANGULJAMO_STATE_CHOSEONG);
        assert!(state(&initial, &vowel) == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE);
        assert!(state(&character("\u{1100}\u{1161}"), &last) == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE);
        assert!(state(&initial, &last) == HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE);
        assert!(state(&character("a"), &vowel) == HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE);
        assert!(state(&initial, &character("a")) == HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO);
        // Extended blocks and fillers classify like their base letters.
        assert!(
            state(&character("\u{a960}"), &character("\u{d7b0}"))
                == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE
        );
        assert!(
            state(&character("\u{115f}"), &character("\u{1160}"))
                == HangulJamoState::HANGULJAMO_STATE_COMPOSABLE
        );
    }
}
