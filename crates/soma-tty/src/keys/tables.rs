//! Ordered built-in terminal key definitions from upstream `tty-keys.c`.
//! Trie construction consumes this private entry vocabulary; these tables
//! preserve the raw sequences, xterm modifier templates and terminfo precedence.

use soma_kernel::key::key::{Key, KeyModifiers};

use crate::term::TtyCode;

/// A sequence terminals send whatever terminfo says.
/// Mirrors `struct tty_default_key_raw`: borrows static bytes paired with a key identity.
pub(super) struct RawKey {
    pub sequence: &'static [u8],
    pub key: Key,
}

/// An xterm sequence with `_` where the modifier parameter goes.
/// Mirrors `struct tty_default_key_xterm`: borrows a static template expanded while building the trie.
pub(super) struct XtermKeyTemplate {
    pub template: &'static [u8],
    pub key: Key,
}

/// A key whose sequence comes from the terminal's terminfo entry.
/// Mirrors `struct tty_default_key_code`: a capability/key pair, not an owned terminal sequence.
pub(super) struct TerminfoKey {
    pub code: TtyCode,
    pub key: Key,
}

/// Port of `tty_default_raw_keys`: fallback sequences installed before terminfo keys.
pub(super) static RAW_KEYS: [RawKey; 102] = [
    RawKey {
        sequence: b"\x1BO[",
        key: Key::from_char('\u{1b}'),
    },
    RawKey {
        sequence: b"\x1BOo",
        key: Key::KP_SLASH.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOj",
        key: Key::KP_STAR.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOm",
        key: Key::KP_MINUS.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOw",
        key: Key::KP_SEVEN.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOx",
        key: Key::KP_EIGHT.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOy",
        key: Key::KP_NINE.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOk",
        key: Key::KP_PLUS.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOt",
        key: Key::KP_FOUR.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOu",
        key: Key::KP_FIVE.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOv",
        key: Key::KP_SIX.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOq",
        key: Key::KP_ONE.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOr",
        key: Key::KP_TWO.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOs",
        key: Key::KP_THREE.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOM",
        key: Key::KP_ENTER.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOp",
        key: Key::KP_ZERO.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOn",
        key: Key::KP_PERIOD.with_modifiers(KeyModifiers::KEYPAD),
    },
    RawKey {
        sequence: b"\x1BOA",
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1BOB",
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1BOC",
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1BOD",
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1B[A",
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1B[B",
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1B[C",
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1B[D",
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR),
    },
    RawKey {
        sequence: b"\x1B\x1BOA",
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1BOB",
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1BOC",
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1BOD",
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1B[A",
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1B[B",
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1B[C",
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1B\x1B[D",
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::META)),
    },
    RawKey {
        sequence: b"\x1BOH",
        key: Key::HOME,
    },
    RawKey {
        sequence: b"\x1BOF",
        key: Key::END,
    },
    RawKey {
        sequence: b"\x1B\x1BOH",
        key: Key::HOME.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    RawKey {
        sequence: b"\x1B\x1BOF",
        key: Key::END.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    RawKey {
        sequence: b"\x1B[H",
        key: Key::HOME,
    },
    RawKey {
        sequence: b"\x1B[F",
        key: Key::END,
    },
    RawKey {
        sequence: b"\x1B\x1B[H",
        key: Key::HOME.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    RawKey {
        sequence: b"\x1B\x1B[F",
        key: Key::END.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    RawKey {
        sequence: b"\x1BOa",
        key: Key::UP.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1BOb",
        key: Key::DOWN.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1BOc",
        key: Key::RIGHT.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1BOd",
        key: Key::LEFT.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[a",
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[b",
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[c",
        key: Key::RIGHT.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[d",
        key: Key::LEFT.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[11~",
        key: Key::F1,
    },
    RawKey {
        sequence: b"\x1B[12~",
        key: Key::F2,
    },
    RawKey {
        sequence: b"\x1B[13~",
        key: Key::F3,
    },
    RawKey {
        sequence: b"\x1B[14~",
        key: Key::F4,
    },
    RawKey {
        sequence: b"\x1B[15~",
        key: Key::F5,
    },
    RawKey {
        sequence: b"\x1B[17~",
        key: Key::F6,
    },
    RawKey {
        sequence: b"\x1B[18~",
        key: Key::F7,
    },
    RawKey {
        sequence: b"\x1B[19~",
        key: Key::F8,
    },
    RawKey {
        sequence: b"\x1B[20~",
        key: Key::F9,
    },
    RawKey {
        sequence: b"\x1B[21~",
        key: Key::F10,
    },
    RawKey {
        sequence: b"\x1B[23~",
        key: Key::F1.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[24~",
        key: Key::F2.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[25~",
        key: Key::F3.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[26~",
        key: Key::F4.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[28~",
        key: Key::F5.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[29~",
        key: Key::F6.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[31~",
        key: Key::F7.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[32~",
        key: Key::F8.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[33~",
        key: Key::F9.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[34~",
        key: Key::F10.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[23$",
        key: Key::F11.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[24$",
        key: Key::F12.with_modifiers(KeyModifiers::SHIFT),
    },
    RawKey {
        sequence: b"\x1B[11^",
        key: Key::F1.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[12^",
        key: Key::F2.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[13^",
        key: Key::F3.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[14^",
        key: Key::F4.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[15^",
        key: Key::F5.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[17^",
        key: Key::F6.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[18^",
        key: Key::F7.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[19^",
        key: Key::F8.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[20^",
        key: Key::F9.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[21^",
        key: Key::F10.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[23^",
        key: Key::F11.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[24^",
        key: Key::F12.with_modifiers(KeyModifiers::CTRL),
    },
    RawKey {
        sequence: b"\x1B[11@",
        key: Key::F1.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[12@",
        key: Key::F2.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[13@",
        key: Key::F3.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[14@",
        key: Key::F4.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[15@",
        key: Key::F5.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[17@",
        key: Key::F6.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[18@",
        key: Key::F7.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[19@",
        key: Key::F8.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[20@",
        key: Key::F9.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[21@",
        key: Key::F10.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[23@",
        key: Key::F11.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[24@",
        key: Key::F12.with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[I",
        key: Key::FOCUS_IN,
    },
    RawKey {
        sequence: b"\x1B[O",
        key: Key::FOCUS_OUT,
    },
    RawKey {
        sequence: b"\x1B[200~",
        key: Key::PASTE_START.with_modifiers(KeyModifiers::IMPLIED_META),
    },
    RawKey {
        sequence: b"\x1B[201~",
        key: Key::PASTE_END.with_modifiers(KeyModifiers::IMPLIED_META),
    },
    RawKey {
        sequence: b"\x1B[1;5Z",
        key: Key::from_char('\t').with_modifiers(KeyModifiers::CTRL.union(KeyModifiers::SHIFT)),
    },
    RawKey {
        sequence: b"\x1B[?997;1n",
        key: Key::REPORT_DARK_THEME,
    },
    RawKey {
        sequence: b"\x1B[?997;2n",
        key: Key::REPORT_LIGHT_THEME,
    },
];

/// Port of `tty_default_xterm_keys`; `_` is replaced by each supported modifier digit.
pub(super) static XTERM_KEY_TEMPLATES: [XtermKeyTemplate; 30] = [
    XtermKeyTemplate {
        template: b"\x1B[1;_P",
        key: Key::F1,
    },
    XtermKeyTemplate {
        template: b"\x1BO1;_P",
        key: Key::F1,
    },
    XtermKeyTemplate {
        template: b"\x1BO_P",
        key: Key::F1,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_Q",
        key: Key::F2,
    },
    XtermKeyTemplate {
        template: b"\x1BO1;_Q",
        key: Key::F2,
    },
    XtermKeyTemplate {
        template: b"\x1BO_Q",
        key: Key::F2,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_R",
        key: Key::F3,
    },
    XtermKeyTemplate {
        template: b"\x1BO1;_R",
        key: Key::F3,
    },
    XtermKeyTemplate {
        template: b"\x1BO_R",
        key: Key::F3,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_S",
        key: Key::F4,
    },
    XtermKeyTemplate {
        template: b"\x1BO1;_S",
        key: Key::F4,
    },
    XtermKeyTemplate {
        template: b"\x1BO_S",
        key: Key::F4,
    },
    XtermKeyTemplate {
        template: b"\x1B[15;_~",
        key: Key::F5,
    },
    XtermKeyTemplate {
        template: b"\x1B[17;_~",
        key: Key::F6,
    },
    XtermKeyTemplate {
        template: b"\x1B[18;_~",
        key: Key::F7,
    },
    XtermKeyTemplate {
        template: b"\x1B[19;_~",
        key: Key::F8,
    },
    XtermKeyTemplate {
        template: b"\x1B[20;_~",
        key: Key::F9,
    },
    XtermKeyTemplate {
        template: b"\x1B[21;_~",
        key: Key::F10,
    },
    XtermKeyTemplate {
        template: b"\x1B[23;_~",
        key: Key::F11,
    },
    XtermKeyTemplate {
        template: b"\x1B[24;_~",
        key: Key::F12,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_A",
        key: Key::UP,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_B",
        key: Key::DOWN,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_C",
        key: Key::RIGHT,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_D",
        key: Key::LEFT,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_H",
        key: Key::HOME,
    },
    XtermKeyTemplate {
        template: b"\x1B[1;_F",
        key: Key::END,
    },
    XtermKeyTemplate {
        template: b"\x1B[5;_~",
        key: Key::PPAGE,
    },
    XtermKeyTemplate {
        template: b"\x1B[6;_~",
        key: Key::NPAGE,
    },
    XtermKeyTemplate {
        template: b"\x1B[2;_~",
        key: Key::IC,
    },
    XtermKeyTemplate {
        template: b"\x1B[3;_~",
        key: Key::DC,
    },
];

/// The modifiers for each xterm modifier parameter (one more than the
/// modifier bits it encodes); 0 and 1 carry none.
/// Port of `tty_default_xterm_modifiers`, indexed by the on-wire parameter.
pub(super) static XTERM_MODIFIERS: [KeyModifiers; 10] = [
    KeyModifiers::empty(),
    KeyModifiers::empty(),
    KeyModifiers::SHIFT,
    KeyModifiers::META.union(KeyModifiers::IMPLIED_META),
    KeyModifiers::SHIFT
        .union(KeyModifiers::META)
        .union(KeyModifiers::IMPLIED_META),
    KeyModifiers::CTRL,
    KeyModifiers::SHIFT.union(KeyModifiers::CTRL),
    KeyModifiers::META
        .union(KeyModifiers::IMPLIED_META)
        .union(KeyModifiers::CTRL),
    KeyModifiers::SHIFT
        .union(KeyModifiers::META)
        .union(KeyModifiers::IMPLIED_META)
        .union(KeyModifiers::CTRL),
    KeyModifiers::META.union(KeyModifiers::IMPLIED_META),
];

/// Port of `tty_default_code_keys`; later capabilities replace earlier trie matches.
pub(super) static TERMINFO_KEYS: [TerminfoKey; 136] = [
    TerminfoKey {
        code: TtyCode::TTYC_KF1,
        key: Key::F1,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF2,
        key: Key::F2,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF3,
        key: Key::F3,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF4,
        key: Key::F4,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF5,
        key: Key::F5,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF6,
        key: Key::F6,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF7,
        key: Key::F7,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF8,
        key: Key::F8,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF9,
        key: Key::F9,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF10,
        key: Key::F10,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF11,
        key: Key::F11,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF12,
        key: Key::F12,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF13,
        key: Key::F1.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF14,
        key: Key::F2.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF15,
        key: Key::F3.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF16,
        key: Key::F4.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF17,
        key: Key::F5.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF18,
        key: Key::F6.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF19,
        key: Key::F7.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF20,
        key: Key::F8.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF21,
        key: Key::F9.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF22,
        key: Key::F10.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF23,
        key: Key::F11.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF24,
        key: Key::F12.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF25,
        key: Key::F1.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF26,
        key: Key::F2.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF27,
        key: Key::F3.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF28,
        key: Key::F4.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF29,
        key: Key::F5.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF30,
        key: Key::F6.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF31,
        key: Key::F7.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF32,
        key: Key::F8.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF33,
        key: Key::F9.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF34,
        key: Key::F10.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF35,
        key: Key::F11.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF36,
        key: Key::F12.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF37,
        key: Key::F1.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF38,
        key: Key::F2.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF39,
        key: Key::F3.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF40,
        key: Key::F4.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF41,
        key: Key::F5.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF42,
        key: Key::F6.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF43,
        key: Key::F7.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF44,
        key: Key::F8.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF45,
        key: Key::F9.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF46,
        key: Key::F10.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF47,
        key: Key::F11.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF48,
        key: Key::F12.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF49,
        key: Key::F1.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF50,
        key: Key::F2.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF51,
        key: Key::F3.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF52,
        key: Key::F4.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF53,
        key: Key::F5.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF54,
        key: Key::F6.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF55,
        key: Key::F7.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF56,
        key: Key::F8.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF57,
        key: Key::F9.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF58,
        key: Key::F10.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF59,
        key: Key::F11.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF60,
        key: Key::F12.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF61,
        key: Key::F1.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::SHIFT),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF62,
        key: Key::F2.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::SHIFT),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KF63,
        key: Key::F3.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::SHIFT),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KICH1,
        key: Key::IC,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDCH1,
        key: Key::DC,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOME,
        key: Key::HOME,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND,
        key: Key::END,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNP,
        key: Key::NPAGE,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPP,
        key: Key::PPAGE,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KCBT,
        key: Key::BTAB,
    },
    TerminfoKey {
        code: TtyCode::TTYC_KCUU1,
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KCUD1,
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KCUB1,
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KCUF1,
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDC2,
        key: Key::DC.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDC3,
        key: Key::DC.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDC4,
        key: Key::DC.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDC5,
        key: Key::DC.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDC6,
        key: Key::DC.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDC7,
        key: Key::DC.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIND,
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDN2,
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDN3,
        key: Key::DOWN.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDN4,
        key: Key::DOWN.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDN5,
        key: Key::DOWN.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDN6,
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KDN7,
        key: Key::DOWN.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND2,
        key: Key::END.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND3,
        key: Key::END.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND4,
        key: Key::END.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND5,
        key: Key::END.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND6,
        key: Key::END.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KEND7,
        key: Key::END.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOM2,
        key: Key::HOME.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOM3,
        key: Key::HOME.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOM4,
        key: Key::HOME.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOM5,
        key: Key::HOME.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOM6,
        key: Key::HOME.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KHOM7,
        key: Key::HOME.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIC2,
        key: Key::IC.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIC3,
        key: Key::IC.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIC4,
        key: Key::IC.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIC5,
        key: Key::IC.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIC6,
        key: Key::IC.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KIC7,
        key: Key::IC.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KLFT2,
        key: Key::LEFT.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KLFT3,
        key: Key::LEFT.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KLFT4,
        key: Key::LEFT.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KLFT5,
        key: Key::LEFT.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KLFT6,
        key: Key::LEFT.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KLFT7,
        key: Key::LEFT.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNXT2,
        key: Key::NPAGE.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNXT3,
        key: Key::NPAGE.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNXT4,
        key: Key::NPAGE.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNXT5,
        key: Key::NPAGE.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNXT6,
        key: Key::NPAGE.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KNXT7,
        key: Key::NPAGE.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPRV2,
        key: Key::PPAGE.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPRV3,
        key: Key::PPAGE.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPRV4,
        key: Key::PPAGE.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPRV5,
        key: Key::PPAGE.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPRV6,
        key: Key::PPAGE.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KPRV7,
        key: Key::PPAGE.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRIT2,
        key: Key::RIGHT.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRIT3,
        key: Key::RIGHT.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRIT4,
        key: Key::RIGHT.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRIT5,
        key: Key::RIGHT.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRIT6,
        key: Key::RIGHT.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRIT7,
        key: Key::RIGHT.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KRI,
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KUP2,
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KUP3,
        key: Key::UP.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KUP4,
        key: Key::UP.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KUP5,
        key: Key::UP.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KUP6,
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: TtyCode::TTYC_KUP7,
        key: Key::UP.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
];
