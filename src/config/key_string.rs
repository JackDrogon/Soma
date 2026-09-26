use crate::platform::bytes::c_string_bytes;
use crate::terminal::grid::utf8_char;
use crate::terminal::utf8::{
    Utf8Char, utf8_append, utf8_from_data, utf8_open, utf8_state, utf8_to_data,
};
use std::ffi::CString;
/// A key as tmux encodes it: the key itself in the low 40 bits (a value in bits
/// 0-31 and its [`KeyType`] in bits 32-39), modifiers in bits 40-47 and
/// flags in bits 48-55.
///
/// The encoding is upstream's `key_code` bit for bit: key tables are ordered by
/// it, and `0x` key names and `Invalid#` output print it. Every `u64` is a key
/// (unknown bits are carried, as C did), so conversion from `u64` cannot fail.
/// The default is key 0 (`C-@`), which zero-initialised C structures held.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
// Keys still cross `extern "C"` signatures and C variadic calls of the
// translated code; transparency keeps that ABI identical to the old `u64`.
#[repr(transparent)]
pub struct Key(u64);

bitflags::bitflags! {
    /// Modifier and flag bits carried above the key.
    ///
    /// Upstream calls bits 40-47 modifiers (`META`, `CTRL`, `SHIFT`) and bits
    /// 48-55 flags (the rest). Both are OR-ed into the same key and are often
    /// combined (`META | IMPLIED_META`), so one type holds both;
    /// [`Key::modifiers`] and [`Key::flags`] select each range.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct KeyModifiers: u64 {
        const META = 0x0000_1000_0000_0000;
        const CTRL = 0x0000_2000_0000_0000;
        const SHIFT = 0x0000_4000_0000_0000;
        /// Send the low byte as it is (`send-keys -l`).
        const LITERAL = 0x0001_0000_0000_0000;
        /// The key came from the keypad in application keypad mode.
        const KEYPAD = 0x0002_0000_0000_0000;
        /// The key came from the cursor keys in application cursor mode.
        const CURSOR = 0x0004_0000_0000_0000;
        /// `META` is implied by the key's escape prefix rather than typed.
        const IMPLIED_META = 0x0008_0000_0000_0000;
        /// Modifiers must be rebuilt into the output sequence.
        const BUILD_MODIFIERS = 0x0010_0000_0000_0000;
        /// The prompt is in vi command mode.
        const VI = 0x0020_0000_0000_0000;
        /// The key was sent by `send-keys` and must not be sent again.
        const SENT = 0x0040_0000_0000_0000;
    }
}

impl Key {
    const TYPE_MASK: u64 = 0x0000_00ff_0000_0000;
    const MODIFIERS_MASK: u64 = 0x0000_ff00_0000_0000;
    const FLAGS_MASK: u64 = 0x00ff_0000_0000_0000;
    const KEY_MASK: u64 = 0x0000_00ff_ffff_ffff;

    /// The key typed as `character`; the `const` form for key tables.
    #[inline]
    #[must_use]
    pub const fn from_char(character: char) -> Key {
        Key(character as u64)
    }

    /// The raw encoding; the `const` form of `u64::from` for option tables.
    #[inline]
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// The key without modifiers or flags (upstream `& KEYC_MASK_KEY`).
    #[inline]
    #[must_use]
    pub const fn base(self) -> Key {
        Key(self.0 & Self::KEY_MASK)
    }

    /// The key and its modifiers without flags
    /// (upstream `& (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS)`).
    #[inline]
    #[must_use]
    pub const fn base_with_modifiers(self) -> Key {
        Key(self.0 & (Self::KEY_MASK | Self::MODIFIERS_MASK))
    }

    /// This key's modifiers and flags on `base` instead of its own key.
    #[inline]
    #[must_use]
    pub const fn with_base(self, base: Key) -> Key {
        Key(self.0 & !Self::KEY_MASK | base.0 & Self::KEY_MASK)
    }

    /// The key with every flag bit cleared (upstream `& ~KEYC_MASK_FLAGS`).
    #[inline]
    #[must_use]
    pub const fn without_flags(self) -> Key {
        Key(self.0 & !Self::FLAGS_MASK)
    }

    /// The bits in the modifier range (upstream `& KEYC_MASK_MODIFIERS`).
    #[inline]
    #[must_use]
    pub const fn modifiers(self) -> KeyModifiers {
        KeyModifiers::from_bits_retain(self.0 & Self::MODIFIERS_MASK)
    }

    /// The bits in the flag range (upstream `& KEYC_MASK_FLAGS`).
    #[inline]
    #[must_use]
    pub const fn flags(self) -> KeyModifiers {
        KeyModifiers::from_bits_retain(self.0 & Self::FLAGS_MASK)
    }

    /// Whether any of `bits` is set.
    #[inline]
    #[must_use]
    pub const fn has(self, bits: KeyModifiers) -> bool {
        self.0 & bits.bits() != 0
    }

    #[inline]
    #[must_use]
    pub const fn with_modifiers(self, bits: KeyModifiers) -> Key {
        Key(self.0 | bits.bits())
    }

    #[inline]
    #[must_use]
    pub const fn without_modifiers(self, bits: KeyModifiers) -> Key {
        Key(self.0 & !bits.bits())
    }

    /// Whether the key's type field is `key_type` (upstream `KEYC_IS_TYPE`).
    #[inline]
    #[must_use]
    pub const fn is_type(self, key_type: KeyType) -> bool {
        self.0 & Self::TYPE_MASK == (key_type as u64) << 32
    }

    /// Upstream `KEYC_IS_UNICODE`: a Unicode key above ASCII.
    #[inline]
    #[must_use]
    pub const fn is_unicode(self) -> bool {
        self.is_type(KeyType::Unicode) && self.0 & Self::KEY_MASK > 0x7f
    }

    /// Upstream `KEYC_IS_USER`.
    #[inline]
    #[must_use]
    pub const fn is_user(self) -> bool {
        self.is_type(KeyType::User)
    }

    /// Upstream `KEYC_IS_SPECIAL`: a function key such as `F1` or `Up`.
    #[inline]
    #[must_use]
    pub const fn is_special(self) -> bool {
        self.is_type(KeyType::Function)
    }

    /// Upstream `KEYC_IS_MOUSE`.
    #[must_use]
    pub const fn is_mouse(self) -> bool {
        let key_type = self.0 & Self::TYPE_MASK;
        self.0 & Self::KEY_MASK == Key::MOUSE.0
            || (key_type >= (KeyType::MouseMove as u64) << 32
                && key_type <= (KeyType::TripleClick as u64) << 32)
    }

    /// Upstream `KEYC_IS_PASTE`.
    #[must_use]
    pub const fn is_paste(self) -> bool {
        let base = self.0 & Self::KEY_MASK;
        self.is_special() && (base == Key::PASTE_START.0 || base == Key::PASTE_END.0)
    }
}

impl From<u64> for Key {
    #[inline]
    fn from(bits: u64) -> Key {
        Key(bits)
    }
}

impl From<Key> for u64 {
    #[inline]
    fn from(key: Key) -> u64 {
        key.0
    }
}

impl core::ops::BitOr<KeyModifiers> for Key {
    type Output = Key;

    #[inline]
    fn bitor(self, bits: KeyModifiers) -> Key {
        self.with_modifiers(bits)
    }
}

impl core::ops::BitOrAssign<KeyModifiers> for Key {
    #[inline]
    fn bitor_assign(&mut self, bits: KeyModifiers) {
        *self = self.with_modifiers(bits);
    }
}

/// What kind of key a [`Key`] is: bits 32-39 of the encoding (upstream
/// `enum key_code_type`).
///
/// The discriminants are upstream's; the mouse kinds run from `MouseMove` to
/// `TripleClick`, which [`Key::is_mouse`] relies on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum KeyType {
    Unicode = 0,
    User,
    Function,
    MouseMove,
    MouseDown,
    MouseUp,
    MouseDrag,
    MouseDragEnd,
    WheelDown,
    WheelUp,
    SecondClick,
    DoubleClick,
    TripleClick,
    /// No mouse event recognised yet; never part of a key.
    NoType,
}

/// Where a mouse event happened: bits 0-7 of a mouse [`Key`] (upstream
/// `enum key_code_mouse_location`), with upstream's discriminants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum MouseLocation {
    Pane = 0,
    Status,
    StatusLeft,
    StatusRight,
    StatusDefault,
    Border,
    ScrollbarUp,
    ScrollbarSlider,
    ScrollbarDown,
    Empty,
    /// `Control0` to `Control9` follow the index of a `range=control|N` style.
    Control0,
    Control1,
    Control2,
    Control3,
    Control4,
    Control5,
    Control6,
    Control7,
    Control8,
    Control9,
    Nowhere,
}

impl MouseLocation {
    /// Every location, indexed by discriminant.
    const ALL: [MouseLocation; 21] = [
        MouseLocation::Pane,
        MouseLocation::Status,
        MouseLocation::StatusLeft,
        MouseLocation::StatusRight,
        MouseLocation::StatusDefault,
        MouseLocation::Border,
        MouseLocation::ScrollbarUp,
        MouseLocation::ScrollbarSlider,
        MouseLocation::ScrollbarDown,
        MouseLocation::Empty,
        MouseLocation::Control0,
        MouseLocation::Control1,
        MouseLocation::Control2,
        MouseLocation::Control3,
        MouseLocation::Control4,
        MouseLocation::Control5,
        MouseLocation::Control6,
        MouseLocation::Control7,
        MouseLocation::Control8,
        MouseLocation::Control9,
        MouseLocation::Nowhere,
    ];
}

impl TryFrom<u32> for MouseLocation {
    type Error = u32;

    /// The location with discriminant `value`; the value back if there is none.
    fn try_from(value: u32) -> Result<Self, u32> {
        usize::try_from(value)
            .ok()
            .and_then(|index| Self::ALL.get(index))
            .copied()
            .ok_or(value)
    }
}
/// C0 control characters.
///
/// Mirrors the anonymous "C0 control characters" enum in upstream `tmux.h`, and is the
/// single owner of those values for the whole crate; consumers import it from here
/// instead of restating the table.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct c0_control(pub ::core::ffi::c_uint);
impl c0_control {
    pub const C0_NUL: Self = Self(0);
    pub const C0_SOH: Self = Self(1);
    pub const C0_STX: Self = Self(2);
    pub const C0_ETX: Self = Self(3);
    pub const C0_EOT: Self = Self(4);
    pub const C0_ENQ: Self = Self(5);
    pub const C0_ASC: Self = Self(6);
    pub const C0_BEL: Self = Self(7);
    pub const C0_BS: Self = Self(8);
    pub const C0_HT: Self = Self(9);
    pub const C0_LF: Self = Self(10);
    pub const C0_VT: Self = Self(11);
    pub const C0_FF: Self = Self(12);
    pub const C0_CR: Self = Self(13);
    pub const C0_SO: Self = Self(14);
    pub const C0_SI: Self = Self(15);
    pub const C0_DLE: Self = Self(16);
    pub const C0_DC1: Self = Self(17);
    pub const C0_DC2: Self = Self(18);
    pub const C0_DC3: Self = Self(19);
    pub const C0_DC4: Self = Self(20);
    pub const C0_NAK: Self = Self(21);
    pub const C0_SYN: Self = Self(22);
    pub const C0_ETB: Self = Self(23);
    pub const C0_CAN: Self = Self(24);
    pub const C0_EM: Self = Self(25);
    pub const C0_SUB: Self = Self(26);
    pub const C0_ESC: Self = Self(27);
    pub const C0_FS: Self = Self(28);
    pub const C0_GS: Self = Self(29);
    pub const C0_RS: Self = Self(30);
    pub const C0_US: Self = Self(31);

    /// The key this control character is typed as.
    #[inline]
    #[must_use]
    pub const fn key(self) -> Key {
        Key(self.0 as u64)
    }
}
/// Special keys: the keys that are not plain Unicode.
///
/// Mirrors the anonymous "Special key codes" enum in upstream `tmux.h` (without the
/// `KEYC_` prefix) and is the single owner of those values for the whole crate. The
/// values are upstream's, in the same order, because key tables sort by them.
impl Key {
    pub const USER: Self = Self(4294967296);
    pub const NONE: Self = Self(8589934592);
    pub const UNKNOWN: Self = Self(8589934593);
    pub const FOCUS_IN: Self = Self(8589934594);
    pub const FOCUS_OUT: Self = Self(8589934595);
    pub const ANY: Self = Self(8589934596);
    pub const PASTE_START: Self = Self(8589934597);
    pub const PASTE_END: Self = Self(8589934598);
    pub const BSPACE: Self = Self(8589934599);
    pub const F1: Self = Self(8589934600);
    pub const F2: Self = Self(8589934601);
    pub const F3: Self = Self(8589934602);
    pub const F4: Self = Self(8589934603);
    pub const F5: Self = Self(8589934604);
    pub const F6: Self = Self(8589934605);
    pub const F7: Self = Self(8589934606);
    pub const F8: Self = Self(8589934607);
    pub const F9: Self = Self(8589934608);
    pub const F10: Self = Self(8589934609);
    pub const F11: Self = Self(8589934610);
    pub const F12: Self = Self(8589934611);
    pub const IC: Self = Self(8589934612);
    pub const DC: Self = Self(8589934613);
    pub const HOME: Self = Self(8589934614);
    pub const END: Self = Self(8589934615);
    pub const NPAGE: Self = Self(8589934616);
    pub const PPAGE: Self = Self(8589934617);
    pub const BTAB: Self = Self(8589934618);
    pub const UP: Self = Self(8589934619);
    pub const DOWN: Self = Self(8589934620);
    pub const LEFT: Self = Self(8589934621);
    pub const RIGHT: Self = Self(8589934622);
    pub const KP_SLASH: Self = Self(8589934623);
    pub const KP_STAR: Self = Self(8589934624);
    pub const KP_MINUS: Self = Self(8589934625);
    pub const KP_SEVEN: Self = Self(8589934626);
    pub const KP_EIGHT: Self = Self(8589934627);
    pub const KP_NINE: Self = Self(8589934628);
    pub const KP_PLUS: Self = Self(8589934629);
    pub const KP_FOUR: Self = Self(8589934630);
    pub const KP_FIVE: Self = Self(8589934631);
    pub const KP_SIX: Self = Self(8589934632);
    pub const KP_ONE: Self = Self(8589934633);
    pub const KP_TWO: Self = Self(8589934634);
    pub const KP_THREE: Self = Self(8589934635);
    pub const KP_ENTER: Self = Self(8589934636);
    pub const KP_ZERO: Self = Self(8589934637);
    pub const KP_PERIOD: Self = Self(8589934638);
    pub const REPORT_DARK_THEME: Self = Self(8589934639);
    pub const REPORT_LIGHT_THEME: Self = Self(8589934640);
    pub const MOUSE: Self = Self(8589934641);
    pub const DRAGGING: Self = Self(8589934642);
    pub const DOUBLECLICK: Self = Self(8589934643);
    pub const MOUSEMOVE_PANE: Self = Self(12884901888);
    pub const MOUSEMOVE1_PANE: Self = Self(12884902144);
    pub const MOUSEMOVE2_PANE: Self = Self(12884902400);
    pub const MOUSEMOVE3_PANE: Self = Self(12884902656);
    pub const MOUSEMOVE6_PANE: Self = Self(12884903424);
    pub const MOUSEMOVE7_PANE: Self = Self(12884903680);
    pub const MOUSEMOVE8_PANE: Self = Self(12884903936);
    pub const MOUSEMOVE9_PANE: Self = Self(12884904192);
    pub const MOUSEMOVE10_PANE: Self = Self(12884904448);
    pub const MOUSEMOVE11_PANE: Self = Self(12884904704);
    pub const MOUSEMOVE_STATUS: Self = Self(12884901889);
    pub const MOUSEMOVE1_STATUS: Self = Self(12884902145);
    pub const MOUSEMOVE2_STATUS: Self = Self(12884902401);
    pub const MOUSEMOVE3_STATUS: Self = Self(12884902657);
    pub const MOUSEMOVE6_STATUS: Self = Self(12884903425);
    pub const MOUSEMOVE7_STATUS: Self = Self(12884903681);
    pub const MOUSEMOVE8_STATUS: Self = Self(12884903937);
    pub const MOUSEMOVE9_STATUS: Self = Self(12884904193);
    pub const MOUSEMOVE10_STATUS: Self = Self(12884904449);
    pub const MOUSEMOVE11_STATUS: Self = Self(12884904705);
    pub const MOUSEMOVE_STATUS_LEFT: Self = Self(12884901890);
    pub const MOUSEMOVE1_STATUS_LEFT: Self = Self(12884902146);
    pub const MOUSEMOVE2_STATUS_LEFT: Self = Self(12884902402);
    pub const MOUSEMOVE3_STATUS_LEFT: Self = Self(12884902658);
    pub const MOUSEMOVE6_STATUS_LEFT: Self = Self(12884903426);
    pub const MOUSEMOVE7_STATUS_LEFT: Self = Self(12884903682);
    pub const MOUSEMOVE8_STATUS_LEFT: Self = Self(12884903938);
    pub const MOUSEMOVE9_STATUS_LEFT: Self = Self(12884904194);
    pub const MOUSEMOVE10_STATUS_LEFT: Self = Self(12884904450);
    pub const MOUSEMOVE11_STATUS_LEFT: Self = Self(12884904706);
    pub const MOUSEMOVE_STATUS_RIGHT: Self = Self(12884901891);
    pub const MOUSEMOVE1_STATUS_RIGHT: Self = Self(12884902147);
    pub const MOUSEMOVE2_STATUS_RIGHT: Self = Self(12884902403);
    pub const MOUSEMOVE3_STATUS_RIGHT: Self = Self(12884902659);
    pub const MOUSEMOVE6_STATUS_RIGHT: Self = Self(12884903427);
    pub const MOUSEMOVE7_STATUS_RIGHT: Self = Self(12884903683);
    pub const MOUSEMOVE8_STATUS_RIGHT: Self = Self(12884903939);
    pub const MOUSEMOVE9_STATUS_RIGHT: Self = Self(12884904195);
    pub const MOUSEMOVE10_STATUS_RIGHT: Self = Self(12884904451);
    pub const MOUSEMOVE11_STATUS_RIGHT: Self = Self(12884904707);
    pub const MOUSEMOVE_STATUS_DEFAULT: Self = Self(12884901892);
    pub const MOUSEMOVE1_STATUS_DEFAULT: Self = Self(12884902148);
    pub const MOUSEMOVE2_STATUS_DEFAULT: Self = Self(12884902404);
    pub const MOUSEMOVE3_STATUS_DEFAULT: Self = Self(12884902660);
    pub const MOUSEMOVE6_STATUS_DEFAULT: Self = Self(12884903428);
    pub const MOUSEMOVE7_STATUS_DEFAULT: Self = Self(12884903684);
    pub const MOUSEMOVE8_STATUS_DEFAULT: Self = Self(12884903940);
    pub const MOUSEMOVE9_STATUS_DEFAULT: Self = Self(12884904196);
    pub const MOUSEMOVE10_STATUS_DEFAULT: Self = Self(12884904452);
    pub const MOUSEMOVE11_STATUS_DEFAULT: Self = Self(12884904708);
    pub const MOUSEMOVE_BORDER: Self = Self(12884901893);
    pub const MOUSEMOVE1_BORDER: Self = Self(12884902149);
    pub const MOUSEMOVE2_BORDER: Self = Self(12884902405);
    pub const MOUSEMOVE3_BORDER: Self = Self(12884902661);
    pub const MOUSEMOVE6_BORDER: Self = Self(12884903429);
    pub const MOUSEMOVE7_BORDER: Self = Self(12884903685);
    pub const MOUSEMOVE8_BORDER: Self = Self(12884903941);
    pub const MOUSEMOVE9_BORDER: Self = Self(12884904197);
    pub const MOUSEMOVE10_BORDER: Self = Self(12884904453);
    pub const MOUSEMOVE11_BORDER: Self = Self(12884904709);
    pub const MOUSEMOVE_SCROLLBAR_UP: Self = Self(12884901894);
    pub const MOUSEMOVE1_SCROLLBAR_UP: Self = Self(12884902150);
    pub const MOUSEMOVE2_SCROLLBAR_UP: Self = Self(12884902406);
    pub const MOUSEMOVE3_SCROLLBAR_UP: Self = Self(12884902662);
    pub const MOUSEMOVE6_SCROLLBAR_UP: Self = Self(12884903430);
    pub const MOUSEMOVE7_SCROLLBAR_UP: Self = Self(12884903686);
    pub const MOUSEMOVE8_SCROLLBAR_UP: Self = Self(12884903942);
    pub const MOUSEMOVE9_SCROLLBAR_UP: Self = Self(12884904198);
    pub const MOUSEMOVE10_SCROLLBAR_UP: Self = Self(12884904454);
    pub const MOUSEMOVE11_SCROLLBAR_UP: Self = Self(12884904710);
    pub const MOUSEMOVE_SCROLLBAR_SLIDER: Self = Self(12884901895);
    pub const MOUSEMOVE1_SCROLLBAR_SLIDER: Self = Self(12884902151);
    pub const MOUSEMOVE2_SCROLLBAR_SLIDER: Self = Self(12884902407);
    pub const MOUSEMOVE3_SCROLLBAR_SLIDER: Self = Self(12884902663);
    pub const MOUSEMOVE6_SCROLLBAR_SLIDER: Self = Self(12884903431);
    pub const MOUSEMOVE7_SCROLLBAR_SLIDER: Self = Self(12884903687);
    pub const MOUSEMOVE8_SCROLLBAR_SLIDER: Self = Self(12884903943);
    pub const MOUSEMOVE9_SCROLLBAR_SLIDER: Self = Self(12884904199);
    pub const MOUSEMOVE10_SCROLLBAR_SLIDER: Self = Self(12884904455);
    pub const MOUSEMOVE11_SCROLLBAR_SLIDER: Self = Self(12884904711);
    pub const MOUSEMOVE_SCROLLBAR_DOWN: Self = Self(12884901896);
    pub const MOUSEMOVE1_SCROLLBAR_DOWN: Self = Self(12884902152);
    pub const MOUSEMOVE2_SCROLLBAR_DOWN: Self = Self(12884902408);
    pub const MOUSEMOVE3_SCROLLBAR_DOWN: Self = Self(12884902664);
    pub const MOUSEMOVE6_SCROLLBAR_DOWN: Self = Self(12884903432);
    pub const MOUSEMOVE7_SCROLLBAR_DOWN: Self = Self(12884903688);
    pub const MOUSEMOVE8_SCROLLBAR_DOWN: Self = Self(12884903944);
    pub const MOUSEMOVE9_SCROLLBAR_DOWN: Self = Self(12884904200);
    pub const MOUSEMOVE10_SCROLLBAR_DOWN: Self = Self(12884904456);
    pub const MOUSEMOVE11_SCROLLBAR_DOWN: Self = Self(12884904712);
    pub const MOUSEMOVE_EMPTY: Self = Self(12884901897);
    pub const MOUSEMOVE1_EMPTY: Self = Self(12884902153);
    pub const MOUSEMOVE2_EMPTY: Self = Self(12884902409);
    pub const MOUSEMOVE3_EMPTY: Self = Self(12884902665);
    pub const MOUSEMOVE6_EMPTY: Self = Self(12884903433);
    pub const MOUSEMOVE7_EMPTY: Self = Self(12884903689);
    pub const MOUSEMOVE8_EMPTY: Self = Self(12884903945);
    pub const MOUSEMOVE9_EMPTY: Self = Self(12884904201);
    pub const MOUSEMOVE10_EMPTY: Self = Self(12884904457);
    pub const MOUSEMOVE11_EMPTY: Self = Self(12884904713);
    pub const MOUSEMOVE_CONTROL0: Self = Self(12884901898);
    pub const MOUSEMOVE1_CONTROL0: Self = Self(12884902154);
    pub const MOUSEMOVE2_CONTROL0: Self = Self(12884902410);
    pub const MOUSEMOVE3_CONTROL0: Self = Self(12884902666);
    pub const MOUSEMOVE6_CONTROL0: Self = Self(12884903434);
    pub const MOUSEMOVE7_CONTROL0: Self = Self(12884903690);
    pub const MOUSEMOVE8_CONTROL0: Self = Self(12884903946);
    pub const MOUSEMOVE9_CONTROL0: Self = Self(12884904202);
    pub const MOUSEMOVE10_CONTROL0: Self = Self(12884904458);
    pub const MOUSEMOVE11_CONTROL0: Self = Self(12884904714);
    pub const MOUSEMOVE_CONTROL1: Self = Self(12884901899);
    pub const MOUSEMOVE1_CONTROL1: Self = Self(12884902155);
    pub const MOUSEMOVE2_CONTROL1: Self = Self(12884902411);
    pub const MOUSEMOVE3_CONTROL1: Self = Self(12884902667);
    pub const MOUSEMOVE6_CONTROL1: Self = Self(12884903435);
    pub const MOUSEMOVE7_CONTROL1: Self = Self(12884903691);
    pub const MOUSEMOVE8_CONTROL1: Self = Self(12884903947);
    pub const MOUSEMOVE9_CONTROL1: Self = Self(12884904203);
    pub const MOUSEMOVE10_CONTROL1: Self = Self(12884904459);
    pub const MOUSEMOVE11_CONTROL1: Self = Self(12884904715);
    pub const MOUSEMOVE_CONTROL2: Self = Self(12884901900);
    pub const MOUSEMOVE1_CONTROL2: Self = Self(12884902156);
    pub const MOUSEMOVE2_CONTROL2: Self = Self(12884902412);
    pub const MOUSEMOVE3_CONTROL2: Self = Self(12884902668);
    pub const MOUSEMOVE6_CONTROL2: Self = Self(12884903436);
    pub const MOUSEMOVE7_CONTROL2: Self = Self(12884903692);
    pub const MOUSEMOVE8_CONTROL2: Self = Self(12884903948);
    pub const MOUSEMOVE9_CONTROL2: Self = Self(12884904204);
    pub const MOUSEMOVE10_CONTROL2: Self = Self(12884904460);
    pub const MOUSEMOVE11_CONTROL2: Self = Self(12884904716);
    pub const MOUSEMOVE_CONTROL3: Self = Self(12884901901);
    pub const MOUSEMOVE1_CONTROL3: Self = Self(12884902157);
    pub const MOUSEMOVE2_CONTROL3: Self = Self(12884902413);
    pub const MOUSEMOVE3_CONTROL3: Self = Self(12884902669);
    pub const MOUSEMOVE6_CONTROL3: Self = Self(12884903437);
    pub const MOUSEMOVE7_CONTROL3: Self = Self(12884903693);
    pub const MOUSEMOVE8_CONTROL3: Self = Self(12884903949);
    pub const MOUSEMOVE9_CONTROL3: Self = Self(12884904205);
    pub const MOUSEMOVE10_CONTROL3: Self = Self(12884904461);
    pub const MOUSEMOVE11_CONTROL3: Self = Self(12884904717);
    pub const MOUSEMOVE_CONTROL4: Self = Self(12884901902);
    pub const MOUSEMOVE1_CONTROL4: Self = Self(12884902158);
    pub const MOUSEMOVE2_CONTROL4: Self = Self(12884902414);
    pub const MOUSEMOVE3_CONTROL4: Self = Self(12884902670);
    pub const MOUSEMOVE6_CONTROL4: Self = Self(12884903438);
    pub const MOUSEMOVE7_CONTROL4: Self = Self(12884903694);
    pub const MOUSEMOVE8_CONTROL4: Self = Self(12884903950);
    pub const MOUSEMOVE9_CONTROL4: Self = Self(12884904206);
    pub const MOUSEMOVE10_CONTROL4: Self = Self(12884904462);
    pub const MOUSEMOVE11_CONTROL4: Self = Self(12884904718);
    pub const MOUSEMOVE_CONTROL5: Self = Self(12884901903);
    pub const MOUSEMOVE1_CONTROL5: Self = Self(12884902159);
    pub const MOUSEMOVE2_CONTROL5: Self = Self(12884902415);
    pub const MOUSEMOVE3_CONTROL5: Self = Self(12884902671);
    pub const MOUSEMOVE6_CONTROL5: Self = Self(12884903439);
    pub const MOUSEMOVE7_CONTROL5: Self = Self(12884903695);
    pub const MOUSEMOVE8_CONTROL5: Self = Self(12884903951);
    pub const MOUSEMOVE9_CONTROL5: Self = Self(12884904207);
    pub const MOUSEMOVE10_CONTROL5: Self = Self(12884904463);
    pub const MOUSEMOVE11_CONTROL5: Self = Self(12884904719);
    pub const MOUSEMOVE_CONTROL6: Self = Self(12884901904);
    pub const MOUSEMOVE1_CONTROL6: Self = Self(12884902160);
    pub const MOUSEMOVE2_CONTROL6: Self = Self(12884902416);
    pub const MOUSEMOVE3_CONTROL6: Self = Self(12884902672);
    pub const MOUSEMOVE6_CONTROL6: Self = Self(12884903440);
    pub const MOUSEMOVE7_CONTROL6: Self = Self(12884903696);
    pub const MOUSEMOVE8_CONTROL6: Self = Self(12884903952);
    pub const MOUSEMOVE9_CONTROL6: Self = Self(12884904208);
    pub const MOUSEMOVE10_CONTROL6: Self = Self(12884904464);
    pub const MOUSEMOVE11_CONTROL6: Self = Self(12884904720);
    pub const MOUSEMOVE_CONTROL7: Self = Self(12884901905);
    pub const MOUSEMOVE1_CONTROL7: Self = Self(12884902161);
    pub const MOUSEMOVE2_CONTROL7: Self = Self(12884902417);
    pub const MOUSEMOVE3_CONTROL7: Self = Self(12884902673);
    pub const MOUSEMOVE6_CONTROL7: Self = Self(12884903441);
    pub const MOUSEMOVE7_CONTROL7: Self = Self(12884903697);
    pub const MOUSEMOVE8_CONTROL7: Self = Self(12884903953);
    pub const MOUSEMOVE9_CONTROL7: Self = Self(12884904209);
    pub const MOUSEMOVE10_CONTROL7: Self = Self(12884904465);
    pub const MOUSEMOVE11_CONTROL7: Self = Self(12884904721);
    pub const MOUSEMOVE_CONTROL8: Self = Self(12884901906);
    pub const MOUSEMOVE1_CONTROL8: Self = Self(12884902162);
    pub const MOUSEMOVE2_CONTROL8: Self = Self(12884902418);
    pub const MOUSEMOVE3_CONTROL8: Self = Self(12884902674);
    pub const MOUSEMOVE6_CONTROL8: Self = Self(12884903442);
    pub const MOUSEMOVE7_CONTROL8: Self = Self(12884903698);
    pub const MOUSEMOVE8_CONTROL8: Self = Self(12884903954);
    pub const MOUSEMOVE9_CONTROL8: Self = Self(12884904210);
    pub const MOUSEMOVE10_CONTROL8: Self = Self(12884904466);
    pub const MOUSEMOVE11_CONTROL8: Self = Self(12884904722);
    pub const MOUSEMOVE_CONTROL9: Self = Self(12884901907);
    pub const MOUSEMOVE1_CONTROL9: Self = Self(12884902163);
    pub const MOUSEMOVE2_CONTROL9: Self = Self(12884902419);
    pub const MOUSEMOVE3_CONTROL9: Self = Self(12884902675);
    pub const MOUSEMOVE6_CONTROL9: Self = Self(12884903443);
    pub const MOUSEMOVE7_CONTROL9: Self = Self(12884903699);
    pub const MOUSEMOVE8_CONTROL9: Self = Self(12884903955);
    pub const MOUSEMOVE9_CONTROL9: Self = Self(12884904211);
    pub const MOUSEMOVE10_CONTROL9: Self = Self(12884904467);
    pub const MOUSEMOVE11_CONTROL9: Self = Self(12884904723);
    pub const WHEELDOWN_PANE: Self = Self(34359738368);
    pub const WHEELDOWN1_PANE: Self = Self(34359738624);
    pub const WHEELDOWN2_PANE: Self = Self(34359738880);
    pub const WHEELDOWN3_PANE: Self = Self(34359739136);
    pub const WHEELDOWN6_PANE: Self = Self(34359739904);
    pub const WHEELDOWN7_PANE: Self = Self(34359740160);
    pub const WHEELDOWN8_PANE: Self = Self(34359740416);
    pub const WHEELDOWN9_PANE: Self = Self(34359740672);
    pub const WHEELDOWN10_PANE: Self = Self(34359740928);
    pub const WHEELDOWN11_PANE: Self = Self(34359741184);
    pub const WHEELDOWN_STATUS: Self = Self(34359738369);
    pub const WHEELDOWN1_STATUS: Self = Self(34359738625);
    pub const WHEELDOWN2_STATUS: Self = Self(34359738881);
    pub const WHEELDOWN3_STATUS: Self = Self(34359739137);
    pub const WHEELDOWN6_STATUS: Self = Self(34359739905);
    pub const WHEELDOWN7_STATUS: Self = Self(34359740161);
    pub const WHEELDOWN8_STATUS: Self = Self(34359740417);
    pub const WHEELDOWN9_STATUS: Self = Self(34359740673);
    pub const WHEELDOWN10_STATUS: Self = Self(34359740929);
    pub const WHEELDOWN11_STATUS: Self = Self(34359741185);
    pub const WHEELDOWN_STATUS_LEFT: Self = Self(34359738370);
    pub const WHEELDOWN1_STATUS_LEFT: Self = Self(34359738626);
    pub const WHEELDOWN2_STATUS_LEFT: Self = Self(34359738882);
    pub const WHEELDOWN3_STATUS_LEFT: Self = Self(34359739138);
    pub const WHEELDOWN6_STATUS_LEFT: Self = Self(34359739906);
    pub const WHEELDOWN7_STATUS_LEFT: Self = Self(34359740162);
    pub const WHEELDOWN8_STATUS_LEFT: Self = Self(34359740418);
    pub const WHEELDOWN9_STATUS_LEFT: Self = Self(34359740674);
    pub const WHEELDOWN10_STATUS_LEFT: Self = Self(34359740930);
    pub const WHEELDOWN11_STATUS_LEFT: Self = Self(34359741186);
    pub const WHEELDOWN_STATUS_RIGHT: Self = Self(34359738371);
    pub const WHEELDOWN1_STATUS_RIGHT: Self = Self(34359738627);
    pub const WHEELDOWN2_STATUS_RIGHT: Self = Self(34359738883);
    pub const WHEELDOWN3_STATUS_RIGHT: Self = Self(34359739139);
    pub const WHEELDOWN6_STATUS_RIGHT: Self = Self(34359739907);
    pub const WHEELDOWN7_STATUS_RIGHT: Self = Self(34359740163);
    pub const WHEELDOWN8_STATUS_RIGHT: Self = Self(34359740419);
    pub const WHEELDOWN9_STATUS_RIGHT: Self = Self(34359740675);
    pub const WHEELDOWN10_STATUS_RIGHT: Self = Self(34359740931);
    pub const WHEELDOWN11_STATUS_RIGHT: Self = Self(34359741187);
    pub const WHEELDOWN_STATUS_DEFAULT: Self = Self(34359738372);
    pub const WHEELDOWN1_STATUS_DEFAULT: Self = Self(34359738628);
    pub const WHEELDOWN2_STATUS_DEFAULT: Self = Self(34359738884);
    pub const WHEELDOWN3_STATUS_DEFAULT: Self = Self(34359739140);
    pub const WHEELDOWN6_STATUS_DEFAULT: Self = Self(34359739908);
    pub const WHEELDOWN7_STATUS_DEFAULT: Self = Self(34359740164);
    pub const WHEELDOWN8_STATUS_DEFAULT: Self = Self(34359740420);
    pub const WHEELDOWN9_STATUS_DEFAULT: Self = Self(34359740676);
    pub const WHEELDOWN10_STATUS_DEFAULT: Self = Self(34359740932);
    pub const WHEELDOWN11_STATUS_DEFAULT: Self = Self(34359741188);
    pub const WHEELDOWN_BORDER: Self = Self(34359738373);
    pub const WHEELDOWN1_BORDER: Self = Self(34359738629);
    pub const WHEELDOWN2_BORDER: Self = Self(34359738885);
    pub const WHEELDOWN3_BORDER: Self = Self(34359739141);
    pub const WHEELDOWN6_BORDER: Self = Self(34359739909);
    pub const WHEELDOWN7_BORDER: Self = Self(34359740165);
    pub const WHEELDOWN8_BORDER: Self = Self(34359740421);
    pub const WHEELDOWN9_BORDER: Self = Self(34359740677);
    pub const WHEELDOWN10_BORDER: Self = Self(34359740933);
    pub const WHEELDOWN11_BORDER: Self = Self(34359741189);
    pub const WHEELDOWN_SCROLLBAR_UP: Self = Self(34359738374);
    pub const WHEELDOWN1_SCROLLBAR_UP: Self = Self(34359738630);
    pub const WHEELDOWN2_SCROLLBAR_UP: Self = Self(34359738886);
    pub const WHEELDOWN3_SCROLLBAR_UP: Self = Self(34359739142);
    pub const WHEELDOWN6_SCROLLBAR_UP: Self = Self(34359739910);
    pub const WHEELDOWN7_SCROLLBAR_UP: Self = Self(34359740166);
    pub const WHEELDOWN8_SCROLLBAR_UP: Self = Self(34359740422);
    pub const WHEELDOWN9_SCROLLBAR_UP: Self = Self(34359740678);
    pub const WHEELDOWN10_SCROLLBAR_UP: Self = Self(34359740934);
    pub const WHEELDOWN11_SCROLLBAR_UP: Self = Self(34359741190);
    pub const WHEELDOWN_SCROLLBAR_SLIDER: Self = Self(34359738375);
    pub const WHEELDOWN1_SCROLLBAR_SLIDER: Self = Self(34359738631);
    pub const WHEELDOWN2_SCROLLBAR_SLIDER: Self = Self(34359738887);
    pub const WHEELDOWN3_SCROLLBAR_SLIDER: Self = Self(34359739143);
    pub const WHEELDOWN6_SCROLLBAR_SLIDER: Self = Self(34359739911);
    pub const WHEELDOWN7_SCROLLBAR_SLIDER: Self = Self(34359740167);
    pub const WHEELDOWN8_SCROLLBAR_SLIDER: Self = Self(34359740423);
    pub const WHEELDOWN9_SCROLLBAR_SLIDER: Self = Self(34359740679);
    pub const WHEELDOWN10_SCROLLBAR_SLIDER: Self = Self(34359740935);
    pub const WHEELDOWN11_SCROLLBAR_SLIDER: Self = Self(34359741191);
    pub const WHEELDOWN_SCROLLBAR_DOWN: Self = Self(34359738376);
    pub const WHEELDOWN1_SCROLLBAR_DOWN: Self = Self(34359738632);
    pub const WHEELDOWN2_SCROLLBAR_DOWN: Self = Self(34359738888);
    pub const WHEELDOWN3_SCROLLBAR_DOWN: Self = Self(34359739144);
    pub const WHEELDOWN6_SCROLLBAR_DOWN: Self = Self(34359739912);
    pub const WHEELDOWN7_SCROLLBAR_DOWN: Self = Self(34359740168);
    pub const WHEELDOWN8_SCROLLBAR_DOWN: Self = Self(34359740424);
    pub const WHEELDOWN9_SCROLLBAR_DOWN: Self = Self(34359740680);
    pub const WHEELDOWN10_SCROLLBAR_DOWN: Self = Self(34359740936);
    pub const WHEELDOWN11_SCROLLBAR_DOWN: Self = Self(34359741192);
    pub const WHEELDOWN_EMPTY: Self = Self(34359738377);
    pub const WHEELDOWN1_EMPTY: Self = Self(34359738633);
    pub const WHEELDOWN2_EMPTY: Self = Self(34359738889);
    pub const WHEELDOWN3_EMPTY: Self = Self(34359739145);
    pub const WHEELDOWN6_EMPTY: Self = Self(34359739913);
    pub const WHEELDOWN7_EMPTY: Self = Self(34359740169);
    pub const WHEELDOWN8_EMPTY: Self = Self(34359740425);
    pub const WHEELDOWN9_EMPTY: Self = Self(34359740681);
    pub const WHEELDOWN10_EMPTY: Self = Self(34359740937);
    pub const WHEELDOWN11_EMPTY: Self = Self(34359741193);
    pub const WHEELDOWN_CONTROL0: Self = Self(34359738378);
    pub const WHEELDOWN1_CONTROL0: Self = Self(34359738634);
    pub const WHEELDOWN2_CONTROL0: Self = Self(34359738890);
    pub const WHEELDOWN3_CONTROL0: Self = Self(34359739146);
    pub const WHEELDOWN6_CONTROL0: Self = Self(34359739914);
    pub const WHEELDOWN7_CONTROL0: Self = Self(34359740170);
    pub const WHEELDOWN8_CONTROL0: Self = Self(34359740426);
    pub const WHEELDOWN9_CONTROL0: Self = Self(34359740682);
    pub const WHEELDOWN10_CONTROL0: Self = Self(34359740938);
    pub const WHEELDOWN11_CONTROL0: Self = Self(34359741194);
    pub const WHEELDOWN_CONTROL1: Self = Self(34359738379);
    pub const WHEELDOWN1_CONTROL1: Self = Self(34359738635);
    pub const WHEELDOWN2_CONTROL1: Self = Self(34359738891);
    pub const WHEELDOWN3_CONTROL1: Self = Self(34359739147);
    pub const WHEELDOWN6_CONTROL1: Self = Self(34359739915);
    pub const WHEELDOWN7_CONTROL1: Self = Self(34359740171);
    pub const WHEELDOWN8_CONTROL1: Self = Self(34359740427);
    pub const WHEELDOWN9_CONTROL1: Self = Self(34359740683);
    pub const WHEELDOWN10_CONTROL1: Self = Self(34359740939);
    pub const WHEELDOWN11_CONTROL1: Self = Self(34359741195);
    pub const WHEELDOWN_CONTROL2: Self = Self(34359738380);
    pub const WHEELDOWN1_CONTROL2: Self = Self(34359738636);
    pub const WHEELDOWN2_CONTROL2: Self = Self(34359738892);
    pub const WHEELDOWN3_CONTROL2: Self = Self(34359739148);
    pub const WHEELDOWN6_CONTROL2: Self = Self(34359739916);
    pub const WHEELDOWN7_CONTROL2: Self = Self(34359740172);
    pub const WHEELDOWN8_CONTROL2: Self = Self(34359740428);
    pub const WHEELDOWN9_CONTROL2: Self = Self(34359740684);
    pub const WHEELDOWN10_CONTROL2: Self = Self(34359740940);
    pub const WHEELDOWN11_CONTROL2: Self = Self(34359741196);
    pub const WHEELDOWN_CONTROL3: Self = Self(34359738381);
    pub const WHEELDOWN1_CONTROL3: Self = Self(34359738637);
    pub const WHEELDOWN2_CONTROL3: Self = Self(34359738893);
    pub const WHEELDOWN3_CONTROL3: Self = Self(34359739149);
    pub const WHEELDOWN6_CONTROL3: Self = Self(34359739917);
    pub const WHEELDOWN7_CONTROL3: Self = Self(34359740173);
    pub const WHEELDOWN8_CONTROL3: Self = Self(34359740429);
    pub const WHEELDOWN9_CONTROL3: Self = Self(34359740685);
    pub const WHEELDOWN10_CONTROL3: Self = Self(34359740941);
    pub const WHEELDOWN11_CONTROL3: Self = Self(34359741197);
    pub const WHEELDOWN_CONTROL4: Self = Self(34359738382);
    pub const WHEELDOWN1_CONTROL4: Self = Self(34359738638);
    pub const WHEELDOWN2_CONTROL4: Self = Self(34359738894);
    pub const WHEELDOWN3_CONTROL4: Self = Self(34359739150);
    pub const WHEELDOWN6_CONTROL4: Self = Self(34359739918);
    pub const WHEELDOWN7_CONTROL4: Self = Self(34359740174);
    pub const WHEELDOWN8_CONTROL4: Self = Self(34359740430);
    pub const WHEELDOWN9_CONTROL4: Self = Self(34359740686);
    pub const WHEELDOWN10_CONTROL4: Self = Self(34359740942);
    pub const WHEELDOWN11_CONTROL4: Self = Self(34359741198);
    pub const WHEELDOWN_CONTROL5: Self = Self(34359738383);
    pub const WHEELDOWN1_CONTROL5: Self = Self(34359738639);
    pub const WHEELDOWN2_CONTROL5: Self = Self(34359738895);
    pub const WHEELDOWN3_CONTROL5: Self = Self(34359739151);
    pub const WHEELDOWN6_CONTROL5: Self = Self(34359739919);
    pub const WHEELDOWN7_CONTROL5: Self = Self(34359740175);
    pub const WHEELDOWN8_CONTROL5: Self = Self(34359740431);
    pub const WHEELDOWN9_CONTROL5: Self = Self(34359740687);
    pub const WHEELDOWN10_CONTROL5: Self = Self(34359740943);
    pub const WHEELDOWN11_CONTROL5: Self = Self(34359741199);
    pub const WHEELDOWN_CONTROL6: Self = Self(34359738384);
    pub const WHEELDOWN1_CONTROL6: Self = Self(34359738640);
    pub const WHEELDOWN2_CONTROL6: Self = Self(34359738896);
    pub const WHEELDOWN3_CONTROL6: Self = Self(34359739152);
    pub const WHEELDOWN6_CONTROL6: Self = Self(34359739920);
    pub const WHEELDOWN7_CONTROL6: Self = Self(34359740176);
    pub const WHEELDOWN8_CONTROL6: Self = Self(34359740432);
    pub const WHEELDOWN9_CONTROL6: Self = Self(34359740688);
    pub const WHEELDOWN10_CONTROL6: Self = Self(34359740944);
    pub const WHEELDOWN11_CONTROL6: Self = Self(34359741200);
    pub const WHEELDOWN_CONTROL7: Self = Self(34359738385);
    pub const WHEELDOWN1_CONTROL7: Self = Self(34359738641);
    pub const WHEELDOWN2_CONTROL7: Self = Self(34359738897);
    pub const WHEELDOWN3_CONTROL7: Self = Self(34359739153);
    pub const WHEELDOWN6_CONTROL7: Self = Self(34359739921);
    pub const WHEELDOWN7_CONTROL7: Self = Self(34359740177);
    pub const WHEELDOWN8_CONTROL7: Self = Self(34359740433);
    pub const WHEELDOWN9_CONTROL7: Self = Self(34359740689);
    pub const WHEELDOWN10_CONTROL7: Self = Self(34359740945);
    pub const WHEELDOWN11_CONTROL7: Self = Self(34359741201);
    pub const WHEELDOWN_CONTROL8: Self = Self(34359738386);
    pub const WHEELDOWN1_CONTROL8: Self = Self(34359738642);
    pub const WHEELDOWN2_CONTROL8: Self = Self(34359738898);
    pub const WHEELDOWN3_CONTROL8: Self = Self(34359739154);
    pub const WHEELDOWN6_CONTROL8: Self = Self(34359739922);
    pub const WHEELDOWN7_CONTROL8: Self = Self(34359740178);
    pub const WHEELDOWN8_CONTROL8: Self = Self(34359740434);
    pub const WHEELDOWN9_CONTROL8: Self = Self(34359740690);
    pub const WHEELDOWN10_CONTROL8: Self = Self(34359740946);
    pub const WHEELDOWN11_CONTROL8: Self = Self(34359741202);
    pub const WHEELDOWN_CONTROL9: Self = Self(34359738387);
    pub const WHEELDOWN1_CONTROL9: Self = Self(34359738643);
    pub const WHEELDOWN2_CONTROL9: Self = Self(34359738899);
    pub const WHEELDOWN3_CONTROL9: Self = Self(34359739155);
    pub const WHEELDOWN6_CONTROL9: Self = Self(34359739923);
    pub const WHEELDOWN7_CONTROL9: Self = Self(34359740179);
    pub const WHEELDOWN8_CONTROL9: Self = Self(34359740435);
    pub const WHEELDOWN9_CONTROL9: Self = Self(34359740691);
    pub const WHEELDOWN10_CONTROL9: Self = Self(34359740947);
    pub const WHEELDOWN11_CONTROL9: Self = Self(34359741203);
    pub const WHEELUP_PANE: Self = Self(38654705664);
    pub const WHEELUP1_PANE: Self = Self(38654705920);
    pub const WHEELUP2_PANE: Self = Self(38654706176);
    pub const WHEELUP3_PANE: Self = Self(38654706432);
    pub const WHEELUP6_PANE: Self = Self(38654707200);
    pub const WHEELUP7_PANE: Self = Self(38654707456);
    pub const WHEELUP8_PANE: Self = Self(38654707712);
    pub const WHEELUP9_PANE: Self = Self(38654707968);
    pub const WHEELUP10_PANE: Self = Self(38654708224);
    pub const WHEELUP11_PANE: Self = Self(38654708480);
    pub const WHEELUP_STATUS: Self = Self(38654705665);
    pub const WHEELUP1_STATUS: Self = Self(38654705921);
    pub const WHEELUP2_STATUS: Self = Self(38654706177);
    pub const WHEELUP3_STATUS: Self = Self(38654706433);
    pub const WHEELUP6_STATUS: Self = Self(38654707201);
    pub const WHEELUP7_STATUS: Self = Self(38654707457);
    pub const WHEELUP8_STATUS: Self = Self(38654707713);
    pub const WHEELUP9_STATUS: Self = Self(38654707969);
    pub const WHEELUP10_STATUS: Self = Self(38654708225);
    pub const WHEELUP11_STATUS: Self = Self(38654708481);
    pub const WHEELUP_STATUS_LEFT: Self = Self(38654705666);
    pub const WHEELUP1_STATUS_LEFT: Self = Self(38654705922);
    pub const WHEELUP2_STATUS_LEFT: Self = Self(38654706178);
    pub const WHEELUP3_STATUS_LEFT: Self = Self(38654706434);
    pub const WHEELUP6_STATUS_LEFT: Self = Self(38654707202);
    pub const WHEELUP7_STATUS_LEFT: Self = Self(38654707458);
    pub const WHEELUP8_STATUS_LEFT: Self = Self(38654707714);
    pub const WHEELUP9_STATUS_LEFT: Self = Self(38654707970);
    pub const WHEELUP10_STATUS_LEFT: Self = Self(38654708226);
    pub const WHEELUP11_STATUS_LEFT: Self = Self(38654708482);
    pub const WHEELUP_STATUS_RIGHT: Self = Self(38654705667);
    pub const WHEELUP1_STATUS_RIGHT: Self = Self(38654705923);
    pub const WHEELUP2_STATUS_RIGHT: Self = Self(38654706179);
    pub const WHEELUP3_STATUS_RIGHT: Self = Self(38654706435);
    pub const WHEELUP6_STATUS_RIGHT: Self = Self(38654707203);
    pub const WHEELUP7_STATUS_RIGHT: Self = Self(38654707459);
    pub const WHEELUP8_STATUS_RIGHT: Self = Self(38654707715);
    pub const WHEELUP9_STATUS_RIGHT: Self = Self(38654707971);
    pub const WHEELUP10_STATUS_RIGHT: Self = Self(38654708227);
    pub const WHEELUP11_STATUS_RIGHT: Self = Self(38654708483);
    pub const WHEELUP_STATUS_DEFAULT: Self = Self(38654705668);
    pub const WHEELUP1_STATUS_DEFAULT: Self = Self(38654705924);
    pub const WHEELUP2_STATUS_DEFAULT: Self = Self(38654706180);
    pub const WHEELUP3_STATUS_DEFAULT: Self = Self(38654706436);
    pub const WHEELUP6_STATUS_DEFAULT: Self = Self(38654707204);
    pub const WHEELUP7_STATUS_DEFAULT: Self = Self(38654707460);
    pub const WHEELUP8_STATUS_DEFAULT: Self = Self(38654707716);
    pub const WHEELUP9_STATUS_DEFAULT: Self = Self(38654707972);
    pub const WHEELUP10_STATUS_DEFAULT: Self = Self(38654708228);
    pub const WHEELUP11_STATUS_DEFAULT: Self = Self(38654708484);
    pub const WHEELUP_BORDER: Self = Self(38654705669);
    pub const WHEELUP1_BORDER: Self = Self(38654705925);
    pub const WHEELUP2_BORDER: Self = Self(38654706181);
    pub const WHEELUP3_BORDER: Self = Self(38654706437);
    pub const WHEELUP6_BORDER: Self = Self(38654707205);
    pub const WHEELUP7_BORDER: Self = Self(38654707461);
    pub const WHEELUP8_BORDER: Self = Self(38654707717);
    pub const WHEELUP9_BORDER: Self = Self(38654707973);
    pub const WHEELUP10_BORDER: Self = Self(38654708229);
    pub const WHEELUP11_BORDER: Self = Self(38654708485);
    pub const WHEELUP_SCROLLBAR_UP: Self = Self(38654705670);
    pub const WHEELUP1_SCROLLBAR_UP: Self = Self(38654705926);
    pub const WHEELUP2_SCROLLBAR_UP: Self = Self(38654706182);
    pub const WHEELUP3_SCROLLBAR_UP: Self = Self(38654706438);
    pub const WHEELUP6_SCROLLBAR_UP: Self = Self(38654707206);
    pub const WHEELUP7_SCROLLBAR_UP: Self = Self(38654707462);
    pub const WHEELUP8_SCROLLBAR_UP: Self = Self(38654707718);
    pub const WHEELUP9_SCROLLBAR_UP: Self = Self(38654707974);
    pub const WHEELUP10_SCROLLBAR_UP: Self = Self(38654708230);
    pub const WHEELUP11_SCROLLBAR_UP: Self = Self(38654708486);
    pub const WHEELUP_SCROLLBAR_SLIDER: Self = Self(38654705671);
    pub const WHEELUP1_SCROLLBAR_SLIDER: Self = Self(38654705927);
    pub const WHEELUP2_SCROLLBAR_SLIDER: Self = Self(38654706183);
    pub const WHEELUP3_SCROLLBAR_SLIDER: Self = Self(38654706439);
    pub const WHEELUP6_SCROLLBAR_SLIDER: Self = Self(38654707207);
    pub const WHEELUP7_SCROLLBAR_SLIDER: Self = Self(38654707463);
    pub const WHEELUP8_SCROLLBAR_SLIDER: Self = Self(38654707719);
    pub const WHEELUP9_SCROLLBAR_SLIDER: Self = Self(38654707975);
    pub const WHEELUP10_SCROLLBAR_SLIDER: Self = Self(38654708231);
    pub const WHEELUP11_SCROLLBAR_SLIDER: Self = Self(38654708487);
    pub const WHEELUP_SCROLLBAR_DOWN: Self = Self(38654705672);
    pub const WHEELUP1_SCROLLBAR_DOWN: Self = Self(38654705928);
    pub const WHEELUP2_SCROLLBAR_DOWN: Self = Self(38654706184);
    pub const WHEELUP3_SCROLLBAR_DOWN: Self = Self(38654706440);
    pub const WHEELUP6_SCROLLBAR_DOWN: Self = Self(38654707208);
    pub const WHEELUP7_SCROLLBAR_DOWN: Self = Self(38654707464);
    pub const WHEELUP8_SCROLLBAR_DOWN: Self = Self(38654707720);
    pub const WHEELUP9_SCROLLBAR_DOWN: Self = Self(38654707976);
    pub const WHEELUP10_SCROLLBAR_DOWN: Self = Self(38654708232);
    pub const WHEELUP11_SCROLLBAR_DOWN: Self = Self(38654708488);
    pub const WHEELUP_EMPTY: Self = Self(38654705673);
    pub const WHEELUP1_EMPTY: Self = Self(38654705929);
    pub const WHEELUP2_EMPTY: Self = Self(38654706185);
    pub const WHEELUP3_EMPTY: Self = Self(38654706441);
    pub const WHEELUP6_EMPTY: Self = Self(38654707209);
    pub const WHEELUP7_EMPTY: Self = Self(38654707465);
    pub const WHEELUP8_EMPTY: Self = Self(38654707721);
    pub const WHEELUP9_EMPTY: Self = Self(38654707977);
    pub const WHEELUP10_EMPTY: Self = Self(38654708233);
    pub const WHEELUP11_EMPTY: Self = Self(38654708489);
    pub const WHEELUP_CONTROL0: Self = Self(38654705674);
    pub const WHEELUP1_CONTROL0: Self = Self(38654705930);
    pub const WHEELUP2_CONTROL0: Self = Self(38654706186);
    pub const WHEELUP3_CONTROL0: Self = Self(38654706442);
    pub const WHEELUP6_CONTROL0: Self = Self(38654707210);
    pub const WHEELUP7_CONTROL0: Self = Self(38654707466);
    pub const WHEELUP8_CONTROL0: Self = Self(38654707722);
    pub const WHEELUP9_CONTROL0: Self = Self(38654707978);
    pub const WHEELUP10_CONTROL0: Self = Self(38654708234);
    pub const WHEELUP11_CONTROL0: Self = Self(38654708490);
    pub const WHEELUP_CONTROL1: Self = Self(38654705675);
    pub const WHEELUP1_CONTROL1: Self = Self(38654705931);
    pub const WHEELUP2_CONTROL1: Self = Self(38654706187);
    pub const WHEELUP3_CONTROL1: Self = Self(38654706443);
    pub const WHEELUP6_CONTROL1: Self = Self(38654707211);
    pub const WHEELUP7_CONTROL1: Self = Self(38654707467);
    pub const WHEELUP8_CONTROL1: Self = Self(38654707723);
    pub const WHEELUP9_CONTROL1: Self = Self(38654707979);
    pub const WHEELUP10_CONTROL1: Self = Self(38654708235);
    pub const WHEELUP11_CONTROL1: Self = Self(38654708491);
    pub const WHEELUP_CONTROL2: Self = Self(38654705676);
    pub const WHEELUP1_CONTROL2: Self = Self(38654705932);
    pub const WHEELUP2_CONTROL2: Self = Self(38654706188);
    pub const WHEELUP3_CONTROL2: Self = Self(38654706444);
    pub const WHEELUP6_CONTROL2: Self = Self(38654707212);
    pub const WHEELUP7_CONTROL2: Self = Self(38654707468);
    pub const WHEELUP8_CONTROL2: Self = Self(38654707724);
    pub const WHEELUP9_CONTROL2: Self = Self(38654707980);
    pub const WHEELUP10_CONTROL2: Self = Self(38654708236);
    pub const WHEELUP11_CONTROL2: Self = Self(38654708492);
    pub const WHEELUP_CONTROL3: Self = Self(38654705677);
    pub const WHEELUP1_CONTROL3: Self = Self(38654705933);
    pub const WHEELUP2_CONTROL3: Self = Self(38654706189);
    pub const WHEELUP3_CONTROL3: Self = Self(38654706445);
    pub const WHEELUP6_CONTROL3: Self = Self(38654707213);
    pub const WHEELUP7_CONTROL3: Self = Self(38654707469);
    pub const WHEELUP8_CONTROL3: Self = Self(38654707725);
    pub const WHEELUP9_CONTROL3: Self = Self(38654707981);
    pub const WHEELUP10_CONTROL3: Self = Self(38654708237);
    pub const WHEELUP11_CONTROL3: Self = Self(38654708493);
    pub const WHEELUP_CONTROL4: Self = Self(38654705678);
    pub const WHEELUP1_CONTROL4: Self = Self(38654705934);
    pub const WHEELUP2_CONTROL4: Self = Self(38654706190);
    pub const WHEELUP3_CONTROL4: Self = Self(38654706446);
    pub const WHEELUP6_CONTROL4: Self = Self(38654707214);
    pub const WHEELUP7_CONTROL4: Self = Self(38654707470);
    pub const WHEELUP8_CONTROL4: Self = Self(38654707726);
    pub const WHEELUP9_CONTROL4: Self = Self(38654707982);
    pub const WHEELUP10_CONTROL4: Self = Self(38654708238);
    pub const WHEELUP11_CONTROL4: Self = Self(38654708494);
    pub const WHEELUP_CONTROL5: Self = Self(38654705679);
    pub const WHEELUP1_CONTROL5: Self = Self(38654705935);
    pub const WHEELUP2_CONTROL5: Self = Self(38654706191);
    pub const WHEELUP3_CONTROL5: Self = Self(38654706447);
    pub const WHEELUP6_CONTROL5: Self = Self(38654707215);
    pub const WHEELUP7_CONTROL5: Self = Self(38654707471);
    pub const WHEELUP8_CONTROL5: Self = Self(38654707727);
    pub const WHEELUP9_CONTROL5: Self = Self(38654707983);
    pub const WHEELUP10_CONTROL5: Self = Self(38654708239);
    pub const WHEELUP11_CONTROL5: Self = Self(38654708495);
    pub const WHEELUP_CONTROL6: Self = Self(38654705680);
    pub const WHEELUP1_CONTROL6: Self = Self(38654705936);
    pub const WHEELUP2_CONTROL6: Self = Self(38654706192);
    pub const WHEELUP3_CONTROL6: Self = Self(38654706448);
    pub const WHEELUP6_CONTROL6: Self = Self(38654707216);
    pub const WHEELUP7_CONTROL6: Self = Self(38654707472);
    pub const WHEELUP8_CONTROL6: Self = Self(38654707728);
    pub const WHEELUP9_CONTROL6: Self = Self(38654707984);
    pub const WHEELUP10_CONTROL6: Self = Self(38654708240);
    pub const WHEELUP11_CONTROL6: Self = Self(38654708496);
    pub const WHEELUP_CONTROL7: Self = Self(38654705681);
    pub const WHEELUP1_CONTROL7: Self = Self(38654705937);
    pub const WHEELUP2_CONTROL7: Self = Self(38654706193);
    pub const WHEELUP3_CONTROL7: Self = Self(38654706449);
    pub const WHEELUP6_CONTROL7: Self = Self(38654707217);
    pub const WHEELUP7_CONTROL7: Self = Self(38654707473);
    pub const WHEELUP8_CONTROL7: Self = Self(38654707729);
    pub const WHEELUP9_CONTROL7: Self = Self(38654707985);
    pub const WHEELUP10_CONTROL7: Self = Self(38654708241);
    pub const WHEELUP11_CONTROL7: Self = Self(38654708497);
    pub const WHEELUP_CONTROL8: Self = Self(38654705682);
    pub const WHEELUP1_CONTROL8: Self = Self(38654705938);
    pub const WHEELUP2_CONTROL8: Self = Self(38654706194);
    pub const WHEELUP3_CONTROL8: Self = Self(38654706450);
    pub const WHEELUP6_CONTROL8: Self = Self(38654707218);
    pub const WHEELUP7_CONTROL8: Self = Self(38654707474);
    pub const WHEELUP8_CONTROL8: Self = Self(38654707730);
    pub const WHEELUP9_CONTROL8: Self = Self(38654707986);
    pub const WHEELUP10_CONTROL8: Self = Self(38654708242);
    pub const WHEELUP11_CONTROL8: Self = Self(38654708498);
    pub const WHEELUP_CONTROL9: Self = Self(38654705683);
    pub const WHEELUP1_CONTROL9: Self = Self(38654705939);
    pub const WHEELUP2_CONTROL9: Self = Self(38654706195);
    pub const WHEELUP3_CONTROL9: Self = Self(38654706451);
    pub const WHEELUP6_CONTROL9: Self = Self(38654707219);
    pub const WHEELUP7_CONTROL9: Self = Self(38654707475);
    pub const WHEELUP8_CONTROL9: Self = Self(38654707731);
    pub const WHEELUP9_CONTROL9: Self = Self(38654707987);
    pub const WHEELUP10_CONTROL9: Self = Self(38654708243);
    pub const WHEELUP11_CONTROL9: Self = Self(38654708499);
    pub const MOUSEDOWN_PANE: Self = Self(17179869184);
    pub const MOUSEDOWN1_PANE: Self = Self(17179869440);
    pub const MOUSEDOWN2_PANE: Self = Self(17179869696);
    pub const MOUSEDOWN3_PANE: Self = Self(17179869952);
    pub const MOUSEDOWN6_PANE: Self = Self(17179870720);
    pub const MOUSEDOWN7_PANE: Self = Self(17179870976);
    pub const MOUSEDOWN8_PANE: Self = Self(17179871232);
    pub const MOUSEDOWN9_PANE: Self = Self(17179871488);
    pub const MOUSEDOWN10_PANE: Self = Self(17179871744);
    pub const MOUSEDOWN11_PANE: Self = Self(17179872000);
    pub const MOUSEDOWN_STATUS: Self = Self(17179869185);
    pub const MOUSEDOWN1_STATUS: Self = Self(17179869441);
    pub const MOUSEDOWN2_STATUS: Self = Self(17179869697);
    pub const MOUSEDOWN3_STATUS: Self = Self(17179869953);
    pub const MOUSEDOWN6_STATUS: Self = Self(17179870721);
    pub const MOUSEDOWN7_STATUS: Self = Self(17179870977);
    pub const MOUSEDOWN8_STATUS: Self = Self(17179871233);
    pub const MOUSEDOWN9_STATUS: Self = Self(17179871489);
    pub const MOUSEDOWN10_STATUS: Self = Self(17179871745);
    pub const MOUSEDOWN11_STATUS: Self = Self(17179872001);
    pub const MOUSEDOWN_STATUS_LEFT: Self = Self(17179869186);
    pub const MOUSEDOWN1_STATUS_LEFT: Self = Self(17179869442);
    pub const MOUSEDOWN2_STATUS_LEFT: Self = Self(17179869698);
    pub const MOUSEDOWN3_STATUS_LEFT: Self = Self(17179869954);
    pub const MOUSEDOWN6_STATUS_LEFT: Self = Self(17179870722);
    pub const MOUSEDOWN7_STATUS_LEFT: Self = Self(17179870978);
    pub const MOUSEDOWN8_STATUS_LEFT: Self = Self(17179871234);
    pub const MOUSEDOWN9_STATUS_LEFT: Self = Self(17179871490);
    pub const MOUSEDOWN10_STATUS_LEFT: Self = Self(17179871746);
    pub const MOUSEDOWN11_STATUS_LEFT: Self = Self(17179872002);
    pub const MOUSEDOWN_STATUS_RIGHT: Self = Self(17179869187);
    pub const MOUSEDOWN1_STATUS_RIGHT: Self = Self(17179869443);
    pub const MOUSEDOWN2_STATUS_RIGHT: Self = Self(17179869699);
    pub const MOUSEDOWN3_STATUS_RIGHT: Self = Self(17179869955);
    pub const MOUSEDOWN6_STATUS_RIGHT: Self = Self(17179870723);
    pub const MOUSEDOWN7_STATUS_RIGHT: Self = Self(17179870979);
    pub const MOUSEDOWN8_STATUS_RIGHT: Self = Self(17179871235);
    pub const MOUSEDOWN9_STATUS_RIGHT: Self = Self(17179871491);
    pub const MOUSEDOWN10_STATUS_RIGHT: Self = Self(17179871747);
    pub const MOUSEDOWN11_STATUS_RIGHT: Self = Self(17179872003);
    pub const MOUSEDOWN_STATUS_DEFAULT: Self = Self(17179869188);
    pub const MOUSEDOWN1_STATUS_DEFAULT: Self = Self(17179869444);
    pub const MOUSEDOWN2_STATUS_DEFAULT: Self = Self(17179869700);
    pub const MOUSEDOWN3_STATUS_DEFAULT: Self = Self(17179869956);
    pub const MOUSEDOWN6_STATUS_DEFAULT: Self = Self(17179870724);
    pub const MOUSEDOWN7_STATUS_DEFAULT: Self = Self(17179870980);
    pub const MOUSEDOWN8_STATUS_DEFAULT: Self = Self(17179871236);
    pub const MOUSEDOWN9_STATUS_DEFAULT: Self = Self(17179871492);
    pub const MOUSEDOWN10_STATUS_DEFAULT: Self = Self(17179871748);
    pub const MOUSEDOWN11_STATUS_DEFAULT: Self = Self(17179872004);
    pub const MOUSEDOWN_BORDER: Self = Self(17179869189);
    pub const MOUSEDOWN1_BORDER: Self = Self(17179869445);
    pub const MOUSEDOWN2_BORDER: Self = Self(17179869701);
    pub const MOUSEDOWN3_BORDER: Self = Self(17179869957);
    pub const MOUSEDOWN6_BORDER: Self = Self(17179870725);
    pub const MOUSEDOWN7_BORDER: Self = Self(17179870981);
    pub const MOUSEDOWN8_BORDER: Self = Self(17179871237);
    pub const MOUSEDOWN9_BORDER: Self = Self(17179871493);
    pub const MOUSEDOWN10_BORDER: Self = Self(17179871749);
    pub const MOUSEDOWN11_BORDER: Self = Self(17179872005);
    pub const MOUSEDOWN_SCROLLBAR_UP: Self = Self(17179869190);
    pub const MOUSEDOWN1_SCROLLBAR_UP: Self = Self(17179869446);
    pub const MOUSEDOWN2_SCROLLBAR_UP: Self = Self(17179869702);
    pub const MOUSEDOWN3_SCROLLBAR_UP: Self = Self(17179869958);
    pub const MOUSEDOWN6_SCROLLBAR_UP: Self = Self(17179870726);
    pub const MOUSEDOWN7_SCROLLBAR_UP: Self = Self(17179870982);
    pub const MOUSEDOWN8_SCROLLBAR_UP: Self = Self(17179871238);
    pub const MOUSEDOWN9_SCROLLBAR_UP: Self = Self(17179871494);
    pub const MOUSEDOWN10_SCROLLBAR_UP: Self = Self(17179871750);
    pub const MOUSEDOWN11_SCROLLBAR_UP: Self = Self(17179872006);
    pub const MOUSEDOWN_SCROLLBAR_SLIDER: Self = Self(17179869191);
    pub const MOUSEDOWN1_SCROLLBAR_SLIDER: Self = Self(17179869447);
    pub const MOUSEDOWN2_SCROLLBAR_SLIDER: Self = Self(17179869703);
    pub const MOUSEDOWN3_SCROLLBAR_SLIDER: Self = Self(17179869959);
    pub const MOUSEDOWN6_SCROLLBAR_SLIDER: Self = Self(17179870727);
    pub const MOUSEDOWN7_SCROLLBAR_SLIDER: Self = Self(17179870983);
    pub const MOUSEDOWN8_SCROLLBAR_SLIDER: Self = Self(17179871239);
    pub const MOUSEDOWN9_SCROLLBAR_SLIDER: Self = Self(17179871495);
    pub const MOUSEDOWN10_SCROLLBAR_SLIDER: Self = Self(17179871751);
    pub const MOUSEDOWN11_SCROLLBAR_SLIDER: Self = Self(17179872007);
    pub const MOUSEDOWN_SCROLLBAR_DOWN: Self = Self(17179869192);
    pub const MOUSEDOWN1_SCROLLBAR_DOWN: Self = Self(17179869448);
    pub const MOUSEDOWN2_SCROLLBAR_DOWN: Self = Self(17179869704);
    pub const MOUSEDOWN3_SCROLLBAR_DOWN: Self = Self(17179869960);
    pub const MOUSEDOWN6_SCROLLBAR_DOWN: Self = Self(17179870728);
    pub const MOUSEDOWN7_SCROLLBAR_DOWN: Self = Self(17179870984);
    pub const MOUSEDOWN8_SCROLLBAR_DOWN: Self = Self(17179871240);
    pub const MOUSEDOWN9_SCROLLBAR_DOWN: Self = Self(17179871496);
    pub const MOUSEDOWN10_SCROLLBAR_DOWN: Self = Self(17179871752);
    pub const MOUSEDOWN11_SCROLLBAR_DOWN: Self = Self(17179872008);
    pub const MOUSEDOWN_EMPTY: Self = Self(17179869193);
    pub const MOUSEDOWN1_EMPTY: Self = Self(17179869449);
    pub const MOUSEDOWN2_EMPTY: Self = Self(17179869705);
    pub const MOUSEDOWN3_EMPTY: Self = Self(17179869961);
    pub const MOUSEDOWN6_EMPTY: Self = Self(17179870729);
    pub const MOUSEDOWN7_EMPTY: Self = Self(17179870985);
    pub const MOUSEDOWN8_EMPTY: Self = Self(17179871241);
    pub const MOUSEDOWN9_EMPTY: Self = Self(17179871497);
    pub const MOUSEDOWN10_EMPTY: Self = Self(17179871753);
    pub const MOUSEDOWN11_EMPTY: Self = Self(17179872009);
    pub const MOUSEDOWN_CONTROL0: Self = Self(17179869194);
    pub const MOUSEDOWN1_CONTROL0: Self = Self(17179869450);
    pub const MOUSEDOWN2_CONTROL0: Self = Self(17179869706);
    pub const MOUSEDOWN3_CONTROL0: Self = Self(17179869962);
    pub const MOUSEDOWN6_CONTROL0: Self = Self(17179870730);
    pub const MOUSEDOWN7_CONTROL0: Self = Self(17179870986);
    pub const MOUSEDOWN8_CONTROL0: Self = Self(17179871242);
    pub const MOUSEDOWN9_CONTROL0: Self = Self(17179871498);
    pub const MOUSEDOWN10_CONTROL0: Self = Self(17179871754);
    pub const MOUSEDOWN11_CONTROL0: Self = Self(17179872010);
    pub const MOUSEDOWN_CONTROL1: Self = Self(17179869195);
    pub const MOUSEDOWN1_CONTROL1: Self = Self(17179869451);
    pub const MOUSEDOWN2_CONTROL1: Self = Self(17179869707);
    pub const MOUSEDOWN3_CONTROL1: Self = Self(17179869963);
    pub const MOUSEDOWN6_CONTROL1: Self = Self(17179870731);
    pub const MOUSEDOWN7_CONTROL1: Self = Self(17179870987);
    pub const MOUSEDOWN8_CONTROL1: Self = Self(17179871243);
    pub const MOUSEDOWN9_CONTROL1: Self = Self(17179871499);
    pub const MOUSEDOWN10_CONTROL1: Self = Self(17179871755);
    pub const MOUSEDOWN11_CONTROL1: Self = Self(17179872011);
    pub const MOUSEDOWN_CONTROL2: Self = Self(17179869196);
    pub const MOUSEDOWN1_CONTROL2: Self = Self(17179869452);
    pub const MOUSEDOWN2_CONTROL2: Self = Self(17179869708);
    pub const MOUSEDOWN3_CONTROL2: Self = Self(17179869964);
    pub const MOUSEDOWN6_CONTROL2: Self = Self(17179870732);
    pub const MOUSEDOWN7_CONTROL2: Self = Self(17179870988);
    pub const MOUSEDOWN8_CONTROL2: Self = Self(17179871244);
    pub const MOUSEDOWN9_CONTROL2: Self = Self(17179871500);
    pub const MOUSEDOWN10_CONTROL2: Self = Self(17179871756);
    pub const MOUSEDOWN11_CONTROL2: Self = Self(17179872012);
    pub const MOUSEDOWN_CONTROL3: Self = Self(17179869197);
    pub const MOUSEDOWN1_CONTROL3: Self = Self(17179869453);
    pub const MOUSEDOWN2_CONTROL3: Self = Self(17179869709);
    pub const MOUSEDOWN3_CONTROL3: Self = Self(17179869965);
    pub const MOUSEDOWN6_CONTROL3: Self = Self(17179870733);
    pub const MOUSEDOWN7_CONTROL3: Self = Self(17179870989);
    pub const MOUSEDOWN8_CONTROL3: Self = Self(17179871245);
    pub const MOUSEDOWN9_CONTROL3: Self = Self(17179871501);
    pub const MOUSEDOWN10_CONTROL3: Self = Self(17179871757);
    pub const MOUSEDOWN11_CONTROL3: Self = Self(17179872013);
    pub const MOUSEDOWN_CONTROL4: Self = Self(17179869198);
    pub const MOUSEDOWN1_CONTROL4: Self = Self(17179869454);
    pub const MOUSEDOWN2_CONTROL4: Self = Self(17179869710);
    pub const MOUSEDOWN3_CONTROL4: Self = Self(17179869966);
    pub const MOUSEDOWN6_CONTROL4: Self = Self(17179870734);
    pub const MOUSEDOWN7_CONTROL4: Self = Self(17179870990);
    pub const MOUSEDOWN8_CONTROL4: Self = Self(17179871246);
    pub const MOUSEDOWN9_CONTROL4: Self = Self(17179871502);
    pub const MOUSEDOWN10_CONTROL4: Self = Self(17179871758);
    pub const MOUSEDOWN11_CONTROL4: Self = Self(17179872014);
    pub const MOUSEDOWN_CONTROL5: Self = Self(17179869199);
    pub const MOUSEDOWN1_CONTROL5: Self = Self(17179869455);
    pub const MOUSEDOWN2_CONTROL5: Self = Self(17179869711);
    pub const MOUSEDOWN3_CONTROL5: Self = Self(17179869967);
    pub const MOUSEDOWN6_CONTROL5: Self = Self(17179870735);
    pub const MOUSEDOWN7_CONTROL5: Self = Self(17179870991);
    pub const MOUSEDOWN8_CONTROL5: Self = Self(17179871247);
    pub const MOUSEDOWN9_CONTROL5: Self = Self(17179871503);
    pub const MOUSEDOWN10_CONTROL5: Self = Self(17179871759);
    pub const MOUSEDOWN11_CONTROL5: Self = Self(17179872015);
    pub const MOUSEDOWN_CONTROL6: Self = Self(17179869200);
    pub const MOUSEDOWN1_CONTROL6: Self = Self(17179869456);
    pub const MOUSEDOWN2_CONTROL6: Self = Self(17179869712);
    pub const MOUSEDOWN3_CONTROL6: Self = Self(17179869968);
    pub const MOUSEDOWN6_CONTROL6: Self = Self(17179870736);
    pub const MOUSEDOWN7_CONTROL6: Self = Self(17179870992);
    pub const MOUSEDOWN8_CONTROL6: Self = Self(17179871248);
    pub const MOUSEDOWN9_CONTROL6: Self = Self(17179871504);
    pub const MOUSEDOWN10_CONTROL6: Self = Self(17179871760);
    pub const MOUSEDOWN11_CONTROL6: Self = Self(17179872016);
    pub const MOUSEDOWN_CONTROL7: Self = Self(17179869201);
    pub const MOUSEDOWN1_CONTROL7: Self = Self(17179869457);
    pub const MOUSEDOWN2_CONTROL7: Self = Self(17179869713);
    pub const MOUSEDOWN3_CONTROL7: Self = Self(17179869969);
    pub const MOUSEDOWN6_CONTROL7: Self = Self(17179870737);
    pub const MOUSEDOWN7_CONTROL7: Self = Self(17179870993);
    pub const MOUSEDOWN8_CONTROL7: Self = Self(17179871249);
    pub const MOUSEDOWN9_CONTROL7: Self = Self(17179871505);
    pub const MOUSEDOWN10_CONTROL7: Self = Self(17179871761);
    pub const MOUSEDOWN11_CONTROL7: Self = Self(17179872017);
    pub const MOUSEDOWN_CONTROL8: Self = Self(17179869202);
    pub const MOUSEDOWN1_CONTROL8: Self = Self(17179869458);
    pub const MOUSEDOWN2_CONTROL8: Self = Self(17179869714);
    pub const MOUSEDOWN3_CONTROL8: Self = Self(17179869970);
    pub const MOUSEDOWN6_CONTROL8: Self = Self(17179870738);
    pub const MOUSEDOWN7_CONTROL8: Self = Self(17179870994);
    pub const MOUSEDOWN8_CONTROL8: Self = Self(17179871250);
    pub const MOUSEDOWN9_CONTROL8: Self = Self(17179871506);
    pub const MOUSEDOWN10_CONTROL8: Self = Self(17179871762);
    pub const MOUSEDOWN11_CONTROL8: Self = Self(17179872018);
    pub const MOUSEDOWN_CONTROL9: Self = Self(17179869203);
    pub const MOUSEDOWN1_CONTROL9: Self = Self(17179869459);
    pub const MOUSEDOWN2_CONTROL9: Self = Self(17179869715);
    pub const MOUSEDOWN3_CONTROL9: Self = Self(17179869971);
    pub const MOUSEDOWN6_CONTROL9: Self = Self(17179870739);
    pub const MOUSEDOWN7_CONTROL9: Self = Self(17179870995);
    pub const MOUSEDOWN8_CONTROL9: Self = Self(17179871251);
    pub const MOUSEDOWN9_CONTROL9: Self = Self(17179871507);
    pub const MOUSEDOWN10_CONTROL9: Self = Self(17179871763);
    pub const MOUSEDOWN11_CONTROL9: Self = Self(17179872019);
    pub const MOUSEUP_PANE: Self = Self(21474836480);
    pub const MOUSEUP1_PANE: Self = Self(21474836736);
    pub const MOUSEUP2_PANE: Self = Self(21474836992);
    pub const MOUSEUP3_PANE: Self = Self(21474837248);
    pub const MOUSEUP6_PANE: Self = Self(21474838016);
    pub const MOUSEUP7_PANE: Self = Self(21474838272);
    pub const MOUSEUP8_PANE: Self = Self(21474838528);
    pub const MOUSEUP9_PANE: Self = Self(21474838784);
    pub const MOUSEUP10_PANE: Self = Self(21474839040);
    pub const MOUSEUP11_PANE: Self = Self(21474839296);
    pub const MOUSEUP_STATUS: Self = Self(21474836481);
    pub const MOUSEUP1_STATUS: Self = Self(21474836737);
    pub const MOUSEUP2_STATUS: Self = Self(21474836993);
    pub const MOUSEUP3_STATUS: Self = Self(21474837249);
    pub const MOUSEUP6_STATUS: Self = Self(21474838017);
    pub const MOUSEUP7_STATUS: Self = Self(21474838273);
    pub const MOUSEUP8_STATUS: Self = Self(21474838529);
    pub const MOUSEUP9_STATUS: Self = Self(21474838785);
    pub const MOUSEUP10_STATUS: Self = Self(21474839041);
    pub const MOUSEUP11_STATUS: Self = Self(21474839297);
    pub const MOUSEUP_STATUS_LEFT: Self = Self(21474836482);
    pub const MOUSEUP1_STATUS_LEFT: Self = Self(21474836738);
    pub const MOUSEUP2_STATUS_LEFT: Self = Self(21474836994);
    pub const MOUSEUP3_STATUS_LEFT: Self = Self(21474837250);
    pub const MOUSEUP6_STATUS_LEFT: Self = Self(21474838018);
    pub const MOUSEUP7_STATUS_LEFT: Self = Self(21474838274);
    pub const MOUSEUP8_STATUS_LEFT: Self = Self(21474838530);
    pub const MOUSEUP9_STATUS_LEFT: Self = Self(21474838786);
    pub const MOUSEUP10_STATUS_LEFT: Self = Self(21474839042);
    pub const MOUSEUP11_STATUS_LEFT: Self = Self(21474839298);
    pub const MOUSEUP_STATUS_RIGHT: Self = Self(21474836483);
    pub const MOUSEUP1_STATUS_RIGHT: Self = Self(21474836739);
    pub const MOUSEUP2_STATUS_RIGHT: Self = Self(21474836995);
    pub const MOUSEUP3_STATUS_RIGHT: Self = Self(21474837251);
    pub const MOUSEUP6_STATUS_RIGHT: Self = Self(21474838019);
    pub const MOUSEUP7_STATUS_RIGHT: Self = Self(21474838275);
    pub const MOUSEUP8_STATUS_RIGHT: Self = Self(21474838531);
    pub const MOUSEUP9_STATUS_RIGHT: Self = Self(21474838787);
    pub const MOUSEUP10_STATUS_RIGHT: Self = Self(21474839043);
    pub const MOUSEUP11_STATUS_RIGHT: Self = Self(21474839299);
    pub const MOUSEUP_STATUS_DEFAULT: Self = Self(21474836484);
    pub const MOUSEUP1_STATUS_DEFAULT: Self = Self(21474836740);
    pub const MOUSEUP2_STATUS_DEFAULT: Self = Self(21474836996);
    pub const MOUSEUP3_STATUS_DEFAULT: Self = Self(21474837252);
    pub const MOUSEUP6_STATUS_DEFAULT: Self = Self(21474838020);
    pub const MOUSEUP7_STATUS_DEFAULT: Self = Self(21474838276);
    pub const MOUSEUP8_STATUS_DEFAULT: Self = Self(21474838532);
    pub const MOUSEUP9_STATUS_DEFAULT: Self = Self(21474838788);
    pub const MOUSEUP10_STATUS_DEFAULT: Self = Self(21474839044);
    pub const MOUSEUP11_STATUS_DEFAULT: Self = Self(21474839300);
    pub const MOUSEUP_BORDER: Self = Self(21474836485);
    pub const MOUSEUP1_BORDER: Self = Self(21474836741);
    pub const MOUSEUP2_BORDER: Self = Self(21474836997);
    pub const MOUSEUP3_BORDER: Self = Self(21474837253);
    pub const MOUSEUP6_BORDER: Self = Self(21474838021);
    pub const MOUSEUP7_BORDER: Self = Self(21474838277);
    pub const MOUSEUP8_BORDER: Self = Self(21474838533);
    pub const MOUSEUP9_BORDER: Self = Self(21474838789);
    pub const MOUSEUP10_BORDER: Self = Self(21474839045);
    pub const MOUSEUP11_BORDER: Self = Self(21474839301);
    pub const MOUSEUP_SCROLLBAR_UP: Self = Self(21474836486);
    pub const MOUSEUP1_SCROLLBAR_UP: Self = Self(21474836742);
    pub const MOUSEUP2_SCROLLBAR_UP: Self = Self(21474836998);
    pub const MOUSEUP3_SCROLLBAR_UP: Self = Self(21474837254);
    pub const MOUSEUP6_SCROLLBAR_UP: Self = Self(21474838022);
    pub const MOUSEUP7_SCROLLBAR_UP: Self = Self(21474838278);
    pub const MOUSEUP8_SCROLLBAR_UP: Self = Self(21474838534);
    pub const MOUSEUP9_SCROLLBAR_UP: Self = Self(21474838790);
    pub const MOUSEUP10_SCROLLBAR_UP: Self = Self(21474839046);
    pub const MOUSEUP11_SCROLLBAR_UP: Self = Self(21474839302);
    pub const MOUSEUP_SCROLLBAR_SLIDER: Self = Self(21474836487);
    pub const MOUSEUP1_SCROLLBAR_SLIDER: Self = Self(21474836743);
    pub const MOUSEUP2_SCROLLBAR_SLIDER: Self = Self(21474836999);
    pub const MOUSEUP3_SCROLLBAR_SLIDER: Self = Self(21474837255);
    pub const MOUSEUP6_SCROLLBAR_SLIDER: Self = Self(21474838023);
    pub const MOUSEUP7_SCROLLBAR_SLIDER: Self = Self(21474838279);
    pub const MOUSEUP8_SCROLLBAR_SLIDER: Self = Self(21474838535);
    pub const MOUSEUP9_SCROLLBAR_SLIDER: Self = Self(21474838791);
    pub const MOUSEUP10_SCROLLBAR_SLIDER: Self = Self(21474839047);
    pub const MOUSEUP11_SCROLLBAR_SLIDER: Self = Self(21474839303);
    pub const MOUSEUP_SCROLLBAR_DOWN: Self = Self(21474836488);
    pub const MOUSEUP1_SCROLLBAR_DOWN: Self = Self(21474836744);
    pub const MOUSEUP2_SCROLLBAR_DOWN: Self = Self(21474837000);
    pub const MOUSEUP3_SCROLLBAR_DOWN: Self = Self(21474837256);
    pub const MOUSEUP6_SCROLLBAR_DOWN: Self = Self(21474838024);
    pub const MOUSEUP7_SCROLLBAR_DOWN: Self = Self(21474838280);
    pub const MOUSEUP8_SCROLLBAR_DOWN: Self = Self(21474838536);
    pub const MOUSEUP9_SCROLLBAR_DOWN: Self = Self(21474838792);
    pub const MOUSEUP10_SCROLLBAR_DOWN: Self = Self(21474839048);
    pub const MOUSEUP11_SCROLLBAR_DOWN: Self = Self(21474839304);
    pub const MOUSEUP_EMPTY: Self = Self(21474836489);
    pub const MOUSEUP1_EMPTY: Self = Self(21474836745);
    pub const MOUSEUP2_EMPTY: Self = Self(21474837001);
    pub const MOUSEUP3_EMPTY: Self = Self(21474837257);
    pub const MOUSEUP6_EMPTY: Self = Self(21474838025);
    pub const MOUSEUP7_EMPTY: Self = Self(21474838281);
    pub const MOUSEUP8_EMPTY: Self = Self(21474838537);
    pub const MOUSEUP9_EMPTY: Self = Self(21474838793);
    pub const MOUSEUP10_EMPTY: Self = Self(21474839049);
    pub const MOUSEUP11_EMPTY: Self = Self(21474839305);
    pub const MOUSEUP_CONTROL0: Self = Self(21474836490);
    pub const MOUSEUP1_CONTROL0: Self = Self(21474836746);
    pub const MOUSEUP2_CONTROL0: Self = Self(21474837002);
    pub const MOUSEUP3_CONTROL0: Self = Self(21474837258);
    pub const MOUSEUP6_CONTROL0: Self = Self(21474838026);
    pub const MOUSEUP7_CONTROL0: Self = Self(21474838282);
    pub const MOUSEUP8_CONTROL0: Self = Self(21474838538);
    pub const MOUSEUP9_CONTROL0: Self = Self(21474838794);
    pub const MOUSEUP10_CONTROL0: Self = Self(21474839050);
    pub const MOUSEUP11_CONTROL0: Self = Self(21474839306);
    pub const MOUSEUP_CONTROL1: Self = Self(21474836491);
    pub const MOUSEUP1_CONTROL1: Self = Self(21474836747);
    pub const MOUSEUP2_CONTROL1: Self = Self(21474837003);
    pub const MOUSEUP3_CONTROL1: Self = Self(21474837259);
    pub const MOUSEUP6_CONTROL1: Self = Self(21474838027);
    pub const MOUSEUP7_CONTROL1: Self = Self(21474838283);
    pub const MOUSEUP8_CONTROL1: Self = Self(21474838539);
    pub const MOUSEUP9_CONTROL1: Self = Self(21474838795);
    pub const MOUSEUP10_CONTROL1: Self = Self(21474839051);
    pub const MOUSEUP11_CONTROL1: Self = Self(21474839307);
    pub const MOUSEUP_CONTROL2: Self = Self(21474836492);
    pub const MOUSEUP1_CONTROL2: Self = Self(21474836748);
    pub const MOUSEUP2_CONTROL2: Self = Self(21474837004);
    pub const MOUSEUP3_CONTROL2: Self = Self(21474837260);
    pub const MOUSEUP6_CONTROL2: Self = Self(21474838028);
    pub const MOUSEUP7_CONTROL2: Self = Self(21474838284);
    pub const MOUSEUP8_CONTROL2: Self = Self(21474838540);
    pub const MOUSEUP9_CONTROL2: Self = Self(21474838796);
    pub const MOUSEUP10_CONTROL2: Self = Self(21474839052);
    pub const MOUSEUP11_CONTROL2: Self = Self(21474839308);
    pub const MOUSEUP_CONTROL3: Self = Self(21474836493);
    pub const MOUSEUP1_CONTROL3: Self = Self(21474836749);
    pub const MOUSEUP2_CONTROL3: Self = Self(21474837005);
    pub const MOUSEUP3_CONTROL3: Self = Self(21474837261);
    pub const MOUSEUP6_CONTROL3: Self = Self(21474838029);
    pub const MOUSEUP7_CONTROL3: Self = Self(21474838285);
    pub const MOUSEUP8_CONTROL3: Self = Self(21474838541);
    pub const MOUSEUP9_CONTROL3: Self = Self(21474838797);
    pub const MOUSEUP10_CONTROL3: Self = Self(21474839053);
    pub const MOUSEUP11_CONTROL3: Self = Self(21474839309);
    pub const MOUSEUP_CONTROL4: Self = Self(21474836494);
    pub const MOUSEUP1_CONTROL4: Self = Self(21474836750);
    pub const MOUSEUP2_CONTROL4: Self = Self(21474837006);
    pub const MOUSEUP3_CONTROL4: Self = Self(21474837262);
    pub const MOUSEUP6_CONTROL4: Self = Self(21474838030);
    pub const MOUSEUP7_CONTROL4: Self = Self(21474838286);
    pub const MOUSEUP8_CONTROL4: Self = Self(21474838542);
    pub const MOUSEUP9_CONTROL4: Self = Self(21474838798);
    pub const MOUSEUP10_CONTROL4: Self = Self(21474839054);
    pub const MOUSEUP11_CONTROL4: Self = Self(21474839310);
    pub const MOUSEUP_CONTROL5: Self = Self(21474836495);
    pub const MOUSEUP1_CONTROL5: Self = Self(21474836751);
    pub const MOUSEUP2_CONTROL5: Self = Self(21474837007);
    pub const MOUSEUP3_CONTROL5: Self = Self(21474837263);
    pub const MOUSEUP6_CONTROL5: Self = Self(21474838031);
    pub const MOUSEUP7_CONTROL5: Self = Self(21474838287);
    pub const MOUSEUP8_CONTROL5: Self = Self(21474838543);
    pub const MOUSEUP9_CONTROL5: Self = Self(21474838799);
    pub const MOUSEUP10_CONTROL5: Self = Self(21474839055);
    pub const MOUSEUP11_CONTROL5: Self = Self(21474839311);
    pub const MOUSEUP_CONTROL6: Self = Self(21474836496);
    pub const MOUSEUP1_CONTROL6: Self = Self(21474836752);
    pub const MOUSEUP2_CONTROL6: Self = Self(21474837008);
    pub const MOUSEUP3_CONTROL6: Self = Self(21474837264);
    pub const MOUSEUP6_CONTROL6: Self = Self(21474838032);
    pub const MOUSEUP7_CONTROL6: Self = Self(21474838288);
    pub const MOUSEUP8_CONTROL6: Self = Self(21474838544);
    pub const MOUSEUP9_CONTROL6: Self = Self(21474838800);
    pub const MOUSEUP10_CONTROL6: Self = Self(21474839056);
    pub const MOUSEUP11_CONTROL6: Self = Self(21474839312);
    pub const MOUSEUP_CONTROL7: Self = Self(21474836497);
    pub const MOUSEUP1_CONTROL7: Self = Self(21474836753);
    pub const MOUSEUP2_CONTROL7: Self = Self(21474837009);
    pub const MOUSEUP3_CONTROL7: Self = Self(21474837265);
    pub const MOUSEUP6_CONTROL7: Self = Self(21474838033);
    pub const MOUSEUP7_CONTROL7: Self = Self(21474838289);
    pub const MOUSEUP8_CONTROL7: Self = Self(21474838545);
    pub const MOUSEUP9_CONTROL7: Self = Self(21474838801);
    pub const MOUSEUP10_CONTROL7: Self = Self(21474839057);
    pub const MOUSEUP11_CONTROL7: Self = Self(21474839313);
    pub const MOUSEUP_CONTROL8: Self = Self(21474836498);
    pub const MOUSEUP1_CONTROL8: Self = Self(21474836754);
    pub const MOUSEUP2_CONTROL8: Self = Self(21474837010);
    pub const MOUSEUP3_CONTROL8: Self = Self(21474837266);
    pub const MOUSEUP6_CONTROL8: Self = Self(21474838034);
    pub const MOUSEUP7_CONTROL8: Self = Self(21474838290);
    pub const MOUSEUP8_CONTROL8: Self = Self(21474838546);
    pub const MOUSEUP9_CONTROL8: Self = Self(21474838802);
    pub const MOUSEUP10_CONTROL8: Self = Self(21474839058);
    pub const MOUSEUP11_CONTROL8: Self = Self(21474839314);
    pub const MOUSEUP_CONTROL9: Self = Self(21474836499);
    pub const MOUSEUP1_CONTROL9: Self = Self(21474836755);
    pub const MOUSEUP2_CONTROL9: Self = Self(21474837011);
    pub const MOUSEUP3_CONTROL9: Self = Self(21474837267);
    pub const MOUSEUP6_CONTROL9: Self = Self(21474838035);
    pub const MOUSEUP7_CONTROL9: Self = Self(21474838291);
    pub const MOUSEUP8_CONTROL9: Self = Self(21474838547);
    pub const MOUSEUP9_CONTROL9: Self = Self(21474838803);
    pub const MOUSEUP10_CONTROL9: Self = Self(21474839059);
    pub const MOUSEUP11_CONTROL9: Self = Self(21474839315);
    pub const MOUSEDRAG_PANE: Self = Self(25769803776);
    pub const MOUSEDRAG1_PANE: Self = Self(25769804032);
    pub const MOUSEDRAG2_PANE: Self = Self(25769804288);
    pub const MOUSEDRAG3_PANE: Self = Self(25769804544);
    pub const MOUSEDRAG6_PANE: Self = Self(25769805312);
    pub const MOUSEDRAG7_PANE: Self = Self(25769805568);
    pub const MOUSEDRAG8_PANE: Self = Self(25769805824);
    pub const MOUSEDRAG9_PANE: Self = Self(25769806080);
    pub const MOUSEDRAG10_PANE: Self = Self(25769806336);
    pub const MOUSEDRAG11_PANE: Self = Self(25769806592);
    pub const MOUSEDRAG_STATUS: Self = Self(25769803777);
    pub const MOUSEDRAG1_STATUS: Self = Self(25769804033);
    pub const MOUSEDRAG2_STATUS: Self = Self(25769804289);
    pub const MOUSEDRAG3_STATUS: Self = Self(25769804545);
    pub const MOUSEDRAG6_STATUS: Self = Self(25769805313);
    pub const MOUSEDRAG7_STATUS: Self = Self(25769805569);
    pub const MOUSEDRAG8_STATUS: Self = Self(25769805825);
    pub const MOUSEDRAG9_STATUS: Self = Self(25769806081);
    pub const MOUSEDRAG10_STATUS: Self = Self(25769806337);
    pub const MOUSEDRAG11_STATUS: Self = Self(25769806593);
    pub const MOUSEDRAG_STATUS_LEFT: Self = Self(25769803778);
    pub const MOUSEDRAG1_STATUS_LEFT: Self = Self(25769804034);
    pub const MOUSEDRAG2_STATUS_LEFT: Self = Self(25769804290);
    pub const MOUSEDRAG3_STATUS_LEFT: Self = Self(25769804546);
    pub const MOUSEDRAG6_STATUS_LEFT: Self = Self(25769805314);
    pub const MOUSEDRAG7_STATUS_LEFT: Self = Self(25769805570);
    pub const MOUSEDRAG8_STATUS_LEFT: Self = Self(25769805826);
    pub const MOUSEDRAG9_STATUS_LEFT: Self = Self(25769806082);
    pub const MOUSEDRAG10_STATUS_LEFT: Self = Self(25769806338);
    pub const MOUSEDRAG11_STATUS_LEFT: Self = Self(25769806594);
    pub const MOUSEDRAG_STATUS_RIGHT: Self = Self(25769803779);
    pub const MOUSEDRAG1_STATUS_RIGHT: Self = Self(25769804035);
    pub const MOUSEDRAG2_STATUS_RIGHT: Self = Self(25769804291);
    pub const MOUSEDRAG3_STATUS_RIGHT: Self = Self(25769804547);
    pub const MOUSEDRAG6_STATUS_RIGHT: Self = Self(25769805315);
    pub const MOUSEDRAG7_STATUS_RIGHT: Self = Self(25769805571);
    pub const MOUSEDRAG8_STATUS_RIGHT: Self = Self(25769805827);
    pub const MOUSEDRAG9_STATUS_RIGHT: Self = Self(25769806083);
    pub const MOUSEDRAG10_STATUS_RIGHT: Self = Self(25769806339);
    pub const MOUSEDRAG11_STATUS_RIGHT: Self = Self(25769806595);
    pub const MOUSEDRAG_STATUS_DEFAULT: Self = Self(25769803780);
    pub const MOUSEDRAG1_STATUS_DEFAULT: Self = Self(25769804036);
    pub const MOUSEDRAG2_STATUS_DEFAULT: Self = Self(25769804292);
    pub const MOUSEDRAG3_STATUS_DEFAULT: Self = Self(25769804548);
    pub const MOUSEDRAG6_STATUS_DEFAULT: Self = Self(25769805316);
    pub const MOUSEDRAG7_STATUS_DEFAULT: Self = Self(25769805572);
    pub const MOUSEDRAG8_STATUS_DEFAULT: Self = Self(25769805828);
    pub const MOUSEDRAG9_STATUS_DEFAULT: Self = Self(25769806084);
    pub const MOUSEDRAG10_STATUS_DEFAULT: Self = Self(25769806340);
    pub const MOUSEDRAG11_STATUS_DEFAULT: Self = Self(25769806596);
    pub const MOUSEDRAG_BORDER: Self = Self(25769803781);
    pub const MOUSEDRAG1_BORDER: Self = Self(25769804037);
    pub const MOUSEDRAG2_BORDER: Self = Self(25769804293);
    pub const MOUSEDRAG3_BORDER: Self = Self(25769804549);
    pub const MOUSEDRAG6_BORDER: Self = Self(25769805317);
    pub const MOUSEDRAG7_BORDER: Self = Self(25769805573);
    pub const MOUSEDRAG8_BORDER: Self = Self(25769805829);
    pub const MOUSEDRAG9_BORDER: Self = Self(25769806085);
    pub const MOUSEDRAG10_BORDER: Self = Self(25769806341);
    pub const MOUSEDRAG11_BORDER: Self = Self(25769806597);
    pub const MOUSEDRAG_SCROLLBAR_UP: Self = Self(25769803782);
    pub const MOUSEDRAG1_SCROLLBAR_UP: Self = Self(25769804038);
    pub const MOUSEDRAG2_SCROLLBAR_UP: Self = Self(25769804294);
    pub const MOUSEDRAG3_SCROLLBAR_UP: Self = Self(25769804550);
    pub const MOUSEDRAG6_SCROLLBAR_UP: Self = Self(25769805318);
    pub const MOUSEDRAG7_SCROLLBAR_UP: Self = Self(25769805574);
    pub const MOUSEDRAG8_SCROLLBAR_UP: Self = Self(25769805830);
    pub const MOUSEDRAG9_SCROLLBAR_UP: Self = Self(25769806086);
    pub const MOUSEDRAG10_SCROLLBAR_UP: Self = Self(25769806342);
    pub const MOUSEDRAG11_SCROLLBAR_UP: Self = Self(25769806598);
    pub const MOUSEDRAG_SCROLLBAR_SLIDER: Self = Self(25769803783);
    pub const MOUSEDRAG1_SCROLLBAR_SLIDER: Self = Self(25769804039);
    pub const MOUSEDRAG2_SCROLLBAR_SLIDER: Self = Self(25769804295);
    pub const MOUSEDRAG3_SCROLLBAR_SLIDER: Self = Self(25769804551);
    pub const MOUSEDRAG6_SCROLLBAR_SLIDER: Self = Self(25769805319);
    pub const MOUSEDRAG7_SCROLLBAR_SLIDER: Self = Self(25769805575);
    pub const MOUSEDRAG8_SCROLLBAR_SLIDER: Self = Self(25769805831);
    pub const MOUSEDRAG9_SCROLLBAR_SLIDER: Self = Self(25769806087);
    pub const MOUSEDRAG10_SCROLLBAR_SLIDER: Self = Self(25769806343);
    pub const MOUSEDRAG11_SCROLLBAR_SLIDER: Self = Self(25769806599);
    pub const MOUSEDRAG_SCROLLBAR_DOWN: Self = Self(25769803784);
    pub const MOUSEDRAG1_SCROLLBAR_DOWN: Self = Self(25769804040);
    pub const MOUSEDRAG2_SCROLLBAR_DOWN: Self = Self(25769804296);
    pub const MOUSEDRAG3_SCROLLBAR_DOWN: Self = Self(25769804552);
    pub const MOUSEDRAG6_SCROLLBAR_DOWN: Self = Self(25769805320);
    pub const MOUSEDRAG7_SCROLLBAR_DOWN: Self = Self(25769805576);
    pub const MOUSEDRAG8_SCROLLBAR_DOWN: Self = Self(25769805832);
    pub const MOUSEDRAG9_SCROLLBAR_DOWN: Self = Self(25769806088);
    pub const MOUSEDRAG10_SCROLLBAR_DOWN: Self = Self(25769806344);
    pub const MOUSEDRAG11_SCROLLBAR_DOWN: Self = Self(25769806600);
    pub const MOUSEDRAG_EMPTY: Self = Self(25769803785);
    pub const MOUSEDRAG1_EMPTY: Self = Self(25769804041);
    pub const MOUSEDRAG2_EMPTY: Self = Self(25769804297);
    pub const MOUSEDRAG3_EMPTY: Self = Self(25769804553);
    pub const MOUSEDRAG6_EMPTY: Self = Self(25769805321);
    pub const MOUSEDRAG7_EMPTY: Self = Self(25769805577);
    pub const MOUSEDRAG8_EMPTY: Self = Self(25769805833);
    pub const MOUSEDRAG9_EMPTY: Self = Self(25769806089);
    pub const MOUSEDRAG10_EMPTY: Self = Self(25769806345);
    pub const MOUSEDRAG11_EMPTY: Self = Self(25769806601);
    pub const MOUSEDRAG_CONTROL0: Self = Self(25769803786);
    pub const MOUSEDRAG1_CONTROL0: Self = Self(25769804042);
    pub const MOUSEDRAG2_CONTROL0: Self = Self(25769804298);
    pub const MOUSEDRAG3_CONTROL0: Self = Self(25769804554);
    pub const MOUSEDRAG6_CONTROL0: Self = Self(25769805322);
    pub const MOUSEDRAG7_CONTROL0: Self = Self(25769805578);
    pub const MOUSEDRAG8_CONTROL0: Self = Self(25769805834);
    pub const MOUSEDRAG9_CONTROL0: Self = Self(25769806090);
    pub const MOUSEDRAG10_CONTROL0: Self = Self(25769806346);
    pub const MOUSEDRAG11_CONTROL0: Self = Self(25769806602);
    pub const MOUSEDRAG_CONTROL1: Self = Self(25769803787);
    pub const MOUSEDRAG1_CONTROL1: Self = Self(25769804043);
    pub const MOUSEDRAG2_CONTROL1: Self = Self(25769804299);
    pub const MOUSEDRAG3_CONTROL1: Self = Self(25769804555);
    pub const MOUSEDRAG6_CONTROL1: Self = Self(25769805323);
    pub const MOUSEDRAG7_CONTROL1: Self = Self(25769805579);
    pub const MOUSEDRAG8_CONTROL1: Self = Self(25769805835);
    pub const MOUSEDRAG9_CONTROL1: Self = Self(25769806091);
    pub const MOUSEDRAG10_CONTROL1: Self = Self(25769806347);
    pub const MOUSEDRAG11_CONTROL1: Self = Self(25769806603);
    pub const MOUSEDRAG_CONTROL2: Self = Self(25769803788);
    pub const MOUSEDRAG1_CONTROL2: Self = Self(25769804044);
    pub const MOUSEDRAG2_CONTROL2: Self = Self(25769804300);
    pub const MOUSEDRAG3_CONTROL2: Self = Self(25769804556);
    pub const MOUSEDRAG6_CONTROL2: Self = Self(25769805324);
    pub const MOUSEDRAG7_CONTROL2: Self = Self(25769805580);
    pub const MOUSEDRAG8_CONTROL2: Self = Self(25769805836);
    pub const MOUSEDRAG9_CONTROL2: Self = Self(25769806092);
    pub const MOUSEDRAG10_CONTROL2: Self = Self(25769806348);
    pub const MOUSEDRAG11_CONTROL2: Self = Self(25769806604);
    pub const MOUSEDRAG_CONTROL3: Self = Self(25769803789);
    pub const MOUSEDRAG1_CONTROL3: Self = Self(25769804045);
    pub const MOUSEDRAG2_CONTROL3: Self = Self(25769804301);
    pub const MOUSEDRAG3_CONTROL3: Self = Self(25769804557);
    pub const MOUSEDRAG6_CONTROL3: Self = Self(25769805325);
    pub const MOUSEDRAG7_CONTROL3: Self = Self(25769805581);
    pub const MOUSEDRAG8_CONTROL3: Self = Self(25769805837);
    pub const MOUSEDRAG9_CONTROL3: Self = Self(25769806093);
    pub const MOUSEDRAG10_CONTROL3: Self = Self(25769806349);
    pub const MOUSEDRAG11_CONTROL3: Self = Self(25769806605);
    pub const MOUSEDRAG_CONTROL4: Self = Self(25769803790);
    pub const MOUSEDRAG1_CONTROL4: Self = Self(25769804046);
    pub const MOUSEDRAG2_CONTROL4: Self = Self(25769804302);
    pub const MOUSEDRAG3_CONTROL4: Self = Self(25769804558);
    pub const MOUSEDRAG6_CONTROL4: Self = Self(25769805326);
    pub const MOUSEDRAG7_CONTROL4: Self = Self(25769805582);
    pub const MOUSEDRAG8_CONTROL4: Self = Self(25769805838);
    pub const MOUSEDRAG9_CONTROL4: Self = Self(25769806094);
    pub const MOUSEDRAG10_CONTROL4: Self = Self(25769806350);
    pub const MOUSEDRAG11_CONTROL4: Self = Self(25769806606);
    pub const MOUSEDRAG_CONTROL5: Self = Self(25769803791);
    pub const MOUSEDRAG1_CONTROL5: Self = Self(25769804047);
    pub const MOUSEDRAG2_CONTROL5: Self = Self(25769804303);
    pub const MOUSEDRAG3_CONTROL5: Self = Self(25769804559);
    pub const MOUSEDRAG6_CONTROL5: Self = Self(25769805327);
    pub const MOUSEDRAG7_CONTROL5: Self = Self(25769805583);
    pub const MOUSEDRAG8_CONTROL5: Self = Self(25769805839);
    pub const MOUSEDRAG9_CONTROL5: Self = Self(25769806095);
    pub const MOUSEDRAG10_CONTROL5: Self = Self(25769806351);
    pub const MOUSEDRAG11_CONTROL5: Self = Self(25769806607);
    pub const MOUSEDRAG_CONTROL6: Self = Self(25769803792);
    pub const MOUSEDRAG1_CONTROL6: Self = Self(25769804048);
    pub const MOUSEDRAG2_CONTROL6: Self = Self(25769804304);
    pub const MOUSEDRAG3_CONTROL6: Self = Self(25769804560);
    pub const MOUSEDRAG6_CONTROL6: Self = Self(25769805328);
    pub const MOUSEDRAG7_CONTROL6: Self = Self(25769805584);
    pub const MOUSEDRAG8_CONTROL6: Self = Self(25769805840);
    pub const MOUSEDRAG9_CONTROL6: Self = Self(25769806096);
    pub const MOUSEDRAG10_CONTROL6: Self = Self(25769806352);
    pub const MOUSEDRAG11_CONTROL6: Self = Self(25769806608);
    pub const MOUSEDRAG_CONTROL7: Self = Self(25769803793);
    pub const MOUSEDRAG1_CONTROL7: Self = Self(25769804049);
    pub const MOUSEDRAG2_CONTROL7: Self = Self(25769804305);
    pub const MOUSEDRAG3_CONTROL7: Self = Self(25769804561);
    pub const MOUSEDRAG6_CONTROL7: Self = Self(25769805329);
    pub const MOUSEDRAG7_CONTROL7: Self = Self(25769805585);
    pub const MOUSEDRAG8_CONTROL7: Self = Self(25769805841);
    pub const MOUSEDRAG9_CONTROL7: Self = Self(25769806097);
    pub const MOUSEDRAG10_CONTROL7: Self = Self(25769806353);
    pub const MOUSEDRAG11_CONTROL7: Self = Self(25769806609);
    pub const MOUSEDRAG_CONTROL8: Self = Self(25769803794);
    pub const MOUSEDRAG1_CONTROL8: Self = Self(25769804050);
    pub const MOUSEDRAG2_CONTROL8: Self = Self(25769804306);
    pub const MOUSEDRAG3_CONTROL8: Self = Self(25769804562);
    pub const MOUSEDRAG6_CONTROL8: Self = Self(25769805330);
    pub const MOUSEDRAG7_CONTROL8: Self = Self(25769805586);
    pub const MOUSEDRAG8_CONTROL8: Self = Self(25769805842);
    pub const MOUSEDRAG9_CONTROL8: Self = Self(25769806098);
    pub const MOUSEDRAG10_CONTROL8: Self = Self(25769806354);
    pub const MOUSEDRAG11_CONTROL8: Self = Self(25769806610);
    pub const MOUSEDRAG_CONTROL9: Self = Self(25769803795);
    pub const MOUSEDRAG1_CONTROL9: Self = Self(25769804051);
    pub const MOUSEDRAG2_CONTROL9: Self = Self(25769804307);
    pub const MOUSEDRAG3_CONTROL9: Self = Self(25769804563);
    pub const MOUSEDRAG6_CONTROL9: Self = Self(25769805331);
    pub const MOUSEDRAG7_CONTROL9: Self = Self(25769805587);
    pub const MOUSEDRAG8_CONTROL9: Self = Self(25769805843);
    pub const MOUSEDRAG9_CONTROL9: Self = Self(25769806099);
    pub const MOUSEDRAG10_CONTROL9: Self = Self(25769806355);
    pub const MOUSEDRAG11_CONTROL9: Self = Self(25769806611);
    pub const MOUSEDRAGEND_PANE: Self = Self(30064771072);
    pub const MOUSEDRAGEND1_PANE: Self = Self(30064771328);
    pub const MOUSEDRAGEND2_PANE: Self = Self(30064771584);
    pub const MOUSEDRAGEND3_PANE: Self = Self(30064771840);
    pub const MOUSEDRAGEND6_PANE: Self = Self(30064772608);
    pub const MOUSEDRAGEND7_PANE: Self = Self(30064772864);
    pub const MOUSEDRAGEND8_PANE: Self = Self(30064773120);
    pub const MOUSEDRAGEND9_PANE: Self = Self(30064773376);
    pub const MOUSEDRAGEND10_PANE: Self = Self(30064773632);
    pub const MOUSEDRAGEND11_PANE: Self = Self(30064773888);
    pub const MOUSEDRAGEND_STATUS: Self = Self(30064771073);
    pub const MOUSEDRAGEND1_STATUS: Self = Self(30064771329);
    pub const MOUSEDRAGEND2_STATUS: Self = Self(30064771585);
    pub const MOUSEDRAGEND3_STATUS: Self = Self(30064771841);
    pub const MOUSEDRAGEND6_STATUS: Self = Self(30064772609);
    pub const MOUSEDRAGEND7_STATUS: Self = Self(30064772865);
    pub const MOUSEDRAGEND8_STATUS: Self = Self(30064773121);
    pub const MOUSEDRAGEND9_STATUS: Self = Self(30064773377);
    pub const MOUSEDRAGEND10_STATUS: Self = Self(30064773633);
    pub const MOUSEDRAGEND11_STATUS: Self = Self(30064773889);
    pub const MOUSEDRAGEND_STATUS_LEFT: Self = Self(30064771074);
    pub const MOUSEDRAGEND1_STATUS_LEFT: Self = Self(30064771330);
    pub const MOUSEDRAGEND2_STATUS_LEFT: Self = Self(30064771586);
    pub const MOUSEDRAGEND3_STATUS_LEFT: Self = Self(30064771842);
    pub const MOUSEDRAGEND6_STATUS_LEFT: Self = Self(30064772610);
    pub const MOUSEDRAGEND7_STATUS_LEFT: Self = Self(30064772866);
    pub const MOUSEDRAGEND8_STATUS_LEFT: Self = Self(30064773122);
    pub const MOUSEDRAGEND9_STATUS_LEFT: Self = Self(30064773378);
    pub const MOUSEDRAGEND10_STATUS_LEFT: Self = Self(30064773634);
    pub const MOUSEDRAGEND11_STATUS_LEFT: Self = Self(30064773890);
    pub const MOUSEDRAGEND_STATUS_RIGHT: Self = Self(30064771075);
    pub const MOUSEDRAGEND1_STATUS_RIGHT: Self = Self(30064771331);
    pub const MOUSEDRAGEND2_STATUS_RIGHT: Self = Self(30064771587);
    pub const MOUSEDRAGEND3_STATUS_RIGHT: Self = Self(30064771843);
    pub const MOUSEDRAGEND6_STATUS_RIGHT: Self = Self(30064772611);
    pub const MOUSEDRAGEND7_STATUS_RIGHT: Self = Self(30064772867);
    pub const MOUSEDRAGEND8_STATUS_RIGHT: Self = Self(30064773123);
    pub const MOUSEDRAGEND9_STATUS_RIGHT: Self = Self(30064773379);
    pub const MOUSEDRAGEND10_STATUS_RIGHT: Self = Self(30064773635);
    pub const MOUSEDRAGEND11_STATUS_RIGHT: Self = Self(30064773891);
    pub const MOUSEDRAGEND_STATUS_DEFAULT: Self = Self(30064771076);
    pub const MOUSEDRAGEND1_STATUS_DEFAULT: Self = Self(30064771332);
    pub const MOUSEDRAGEND2_STATUS_DEFAULT: Self = Self(30064771588);
    pub const MOUSEDRAGEND3_STATUS_DEFAULT: Self = Self(30064771844);
    pub const MOUSEDRAGEND6_STATUS_DEFAULT: Self = Self(30064772612);
    pub const MOUSEDRAGEND7_STATUS_DEFAULT: Self = Self(30064772868);
    pub const MOUSEDRAGEND8_STATUS_DEFAULT: Self = Self(30064773124);
    pub const MOUSEDRAGEND9_STATUS_DEFAULT: Self = Self(30064773380);
    pub const MOUSEDRAGEND10_STATUS_DEFAULT: Self = Self(30064773636);
    pub const MOUSEDRAGEND11_STATUS_DEFAULT: Self = Self(30064773892);
    pub const MOUSEDRAGEND_BORDER: Self = Self(30064771077);
    pub const MOUSEDRAGEND1_BORDER: Self = Self(30064771333);
    pub const MOUSEDRAGEND2_BORDER: Self = Self(30064771589);
    pub const MOUSEDRAGEND3_BORDER: Self = Self(30064771845);
    pub const MOUSEDRAGEND6_BORDER: Self = Self(30064772613);
    pub const MOUSEDRAGEND7_BORDER: Self = Self(30064772869);
    pub const MOUSEDRAGEND8_BORDER: Self = Self(30064773125);
    pub const MOUSEDRAGEND9_BORDER: Self = Self(30064773381);
    pub const MOUSEDRAGEND10_BORDER: Self = Self(30064773637);
    pub const MOUSEDRAGEND11_BORDER: Self = Self(30064773893);
    pub const MOUSEDRAGEND_SCROLLBAR_UP: Self = Self(30064771078);
    pub const MOUSEDRAGEND1_SCROLLBAR_UP: Self = Self(30064771334);
    pub const MOUSEDRAGEND2_SCROLLBAR_UP: Self = Self(30064771590);
    pub const MOUSEDRAGEND3_SCROLLBAR_UP: Self = Self(30064771846);
    pub const MOUSEDRAGEND6_SCROLLBAR_UP: Self = Self(30064772614);
    pub const MOUSEDRAGEND7_SCROLLBAR_UP: Self = Self(30064772870);
    pub const MOUSEDRAGEND8_SCROLLBAR_UP: Self = Self(30064773126);
    pub const MOUSEDRAGEND9_SCROLLBAR_UP: Self = Self(30064773382);
    pub const MOUSEDRAGEND10_SCROLLBAR_UP: Self = Self(30064773638);
    pub const MOUSEDRAGEND11_SCROLLBAR_UP: Self = Self(30064773894);
    pub const MOUSEDRAGEND_SCROLLBAR_SLIDER: Self = Self(30064771079);
    pub const MOUSEDRAGEND1_SCROLLBAR_SLIDER: Self = Self(30064771335);
    pub const MOUSEDRAGEND2_SCROLLBAR_SLIDER: Self = Self(30064771591);
    pub const MOUSEDRAGEND3_SCROLLBAR_SLIDER: Self = Self(30064771847);
    pub const MOUSEDRAGEND6_SCROLLBAR_SLIDER: Self = Self(30064772615);
    pub const MOUSEDRAGEND7_SCROLLBAR_SLIDER: Self = Self(30064772871);
    pub const MOUSEDRAGEND8_SCROLLBAR_SLIDER: Self = Self(30064773127);
    pub const MOUSEDRAGEND9_SCROLLBAR_SLIDER: Self = Self(30064773383);
    pub const MOUSEDRAGEND10_SCROLLBAR_SLIDER: Self = Self(30064773639);
    pub const MOUSEDRAGEND11_SCROLLBAR_SLIDER: Self = Self(30064773895);
    pub const MOUSEDRAGEND_SCROLLBAR_DOWN: Self = Self(30064771080);
    pub const MOUSEDRAGEND1_SCROLLBAR_DOWN: Self = Self(30064771336);
    pub const MOUSEDRAGEND2_SCROLLBAR_DOWN: Self = Self(30064771592);
    pub const MOUSEDRAGEND3_SCROLLBAR_DOWN: Self = Self(30064771848);
    pub const MOUSEDRAGEND6_SCROLLBAR_DOWN: Self = Self(30064772616);
    pub const MOUSEDRAGEND7_SCROLLBAR_DOWN: Self = Self(30064772872);
    pub const MOUSEDRAGEND8_SCROLLBAR_DOWN: Self = Self(30064773128);
    pub const MOUSEDRAGEND9_SCROLLBAR_DOWN: Self = Self(30064773384);
    pub const MOUSEDRAGEND10_SCROLLBAR_DOWN: Self = Self(30064773640);
    pub const MOUSEDRAGEND11_SCROLLBAR_DOWN: Self = Self(30064773896);
    pub const MOUSEDRAGEND_EMPTY: Self = Self(30064771081);
    pub const MOUSEDRAGEND1_EMPTY: Self = Self(30064771337);
    pub const MOUSEDRAGEND2_EMPTY: Self = Self(30064771593);
    pub const MOUSEDRAGEND3_EMPTY: Self = Self(30064771849);
    pub const MOUSEDRAGEND6_EMPTY: Self = Self(30064772617);
    pub const MOUSEDRAGEND7_EMPTY: Self = Self(30064772873);
    pub const MOUSEDRAGEND8_EMPTY: Self = Self(30064773129);
    pub const MOUSEDRAGEND9_EMPTY: Self = Self(30064773385);
    pub const MOUSEDRAGEND10_EMPTY: Self = Self(30064773641);
    pub const MOUSEDRAGEND11_EMPTY: Self = Self(30064773897);
    pub const MOUSEDRAGEND_CONTROL0: Self = Self(30064771082);
    pub const MOUSEDRAGEND1_CONTROL0: Self = Self(30064771338);
    pub const MOUSEDRAGEND2_CONTROL0: Self = Self(30064771594);
    pub const MOUSEDRAGEND3_CONTROL0: Self = Self(30064771850);
    pub const MOUSEDRAGEND6_CONTROL0: Self = Self(30064772618);
    pub const MOUSEDRAGEND7_CONTROL0: Self = Self(30064772874);
    pub const MOUSEDRAGEND8_CONTROL0: Self = Self(30064773130);
    pub const MOUSEDRAGEND9_CONTROL0: Self = Self(30064773386);
    pub const MOUSEDRAGEND10_CONTROL0: Self = Self(30064773642);
    pub const MOUSEDRAGEND11_CONTROL0: Self = Self(30064773898);
    pub const MOUSEDRAGEND_CONTROL1: Self = Self(30064771083);
    pub const MOUSEDRAGEND1_CONTROL1: Self = Self(30064771339);
    pub const MOUSEDRAGEND2_CONTROL1: Self = Self(30064771595);
    pub const MOUSEDRAGEND3_CONTROL1: Self = Self(30064771851);
    pub const MOUSEDRAGEND6_CONTROL1: Self = Self(30064772619);
    pub const MOUSEDRAGEND7_CONTROL1: Self = Self(30064772875);
    pub const MOUSEDRAGEND8_CONTROL1: Self = Self(30064773131);
    pub const MOUSEDRAGEND9_CONTROL1: Self = Self(30064773387);
    pub const MOUSEDRAGEND10_CONTROL1: Self = Self(30064773643);
    pub const MOUSEDRAGEND11_CONTROL1: Self = Self(30064773899);
    pub const MOUSEDRAGEND_CONTROL2: Self = Self(30064771084);
    pub const MOUSEDRAGEND1_CONTROL2: Self = Self(30064771340);
    pub const MOUSEDRAGEND2_CONTROL2: Self = Self(30064771596);
    pub const MOUSEDRAGEND3_CONTROL2: Self = Self(30064771852);
    pub const MOUSEDRAGEND6_CONTROL2: Self = Self(30064772620);
    pub const MOUSEDRAGEND7_CONTROL2: Self = Self(30064772876);
    pub const MOUSEDRAGEND8_CONTROL2: Self = Self(30064773132);
    pub const MOUSEDRAGEND9_CONTROL2: Self = Self(30064773388);
    pub const MOUSEDRAGEND10_CONTROL2: Self = Self(30064773644);
    pub const MOUSEDRAGEND11_CONTROL2: Self = Self(30064773900);
    pub const MOUSEDRAGEND_CONTROL3: Self = Self(30064771085);
    pub const MOUSEDRAGEND1_CONTROL3: Self = Self(30064771341);
    pub const MOUSEDRAGEND2_CONTROL3: Self = Self(30064771597);
    pub const MOUSEDRAGEND3_CONTROL3: Self = Self(30064771853);
    pub const MOUSEDRAGEND6_CONTROL3: Self = Self(30064772621);
    pub const MOUSEDRAGEND7_CONTROL3: Self = Self(30064772877);
    pub const MOUSEDRAGEND8_CONTROL3: Self = Self(30064773133);
    pub const MOUSEDRAGEND9_CONTROL3: Self = Self(30064773389);
    pub const MOUSEDRAGEND10_CONTROL3: Self = Self(30064773645);
    pub const MOUSEDRAGEND11_CONTROL3: Self = Self(30064773901);
    pub const MOUSEDRAGEND_CONTROL4: Self = Self(30064771086);
    pub const MOUSEDRAGEND1_CONTROL4: Self = Self(30064771342);
    pub const MOUSEDRAGEND2_CONTROL4: Self = Self(30064771598);
    pub const MOUSEDRAGEND3_CONTROL4: Self = Self(30064771854);
    pub const MOUSEDRAGEND6_CONTROL4: Self = Self(30064772622);
    pub const MOUSEDRAGEND7_CONTROL4: Self = Self(30064772878);
    pub const MOUSEDRAGEND8_CONTROL4: Self = Self(30064773134);
    pub const MOUSEDRAGEND9_CONTROL4: Self = Self(30064773390);
    pub const MOUSEDRAGEND10_CONTROL4: Self = Self(30064773646);
    pub const MOUSEDRAGEND11_CONTROL4: Self = Self(30064773902);
    pub const MOUSEDRAGEND_CONTROL5: Self = Self(30064771087);
    pub const MOUSEDRAGEND1_CONTROL5: Self = Self(30064771343);
    pub const MOUSEDRAGEND2_CONTROL5: Self = Self(30064771599);
    pub const MOUSEDRAGEND3_CONTROL5: Self = Self(30064771855);
    pub const MOUSEDRAGEND6_CONTROL5: Self = Self(30064772623);
    pub const MOUSEDRAGEND7_CONTROL5: Self = Self(30064772879);
    pub const MOUSEDRAGEND8_CONTROL5: Self = Self(30064773135);
    pub const MOUSEDRAGEND9_CONTROL5: Self = Self(30064773391);
    pub const MOUSEDRAGEND10_CONTROL5: Self = Self(30064773647);
    pub const MOUSEDRAGEND11_CONTROL5: Self = Self(30064773903);
    pub const MOUSEDRAGEND_CONTROL6: Self = Self(30064771088);
    pub const MOUSEDRAGEND1_CONTROL6: Self = Self(30064771344);
    pub const MOUSEDRAGEND2_CONTROL6: Self = Self(30064771600);
    pub const MOUSEDRAGEND3_CONTROL6: Self = Self(30064771856);
    pub const MOUSEDRAGEND6_CONTROL6: Self = Self(30064772624);
    pub const MOUSEDRAGEND7_CONTROL6: Self = Self(30064772880);
    pub const MOUSEDRAGEND8_CONTROL6: Self = Self(30064773136);
    pub const MOUSEDRAGEND9_CONTROL6: Self = Self(30064773392);
    pub const MOUSEDRAGEND10_CONTROL6: Self = Self(30064773648);
    pub const MOUSEDRAGEND11_CONTROL6: Self = Self(30064773904);
    pub const MOUSEDRAGEND_CONTROL7: Self = Self(30064771089);
    pub const MOUSEDRAGEND1_CONTROL7: Self = Self(30064771345);
    pub const MOUSEDRAGEND2_CONTROL7: Self = Self(30064771601);
    pub const MOUSEDRAGEND3_CONTROL7: Self = Self(30064771857);
    pub const MOUSEDRAGEND6_CONTROL7: Self = Self(30064772625);
    pub const MOUSEDRAGEND7_CONTROL7: Self = Self(30064772881);
    pub const MOUSEDRAGEND8_CONTROL7: Self = Self(30064773137);
    pub const MOUSEDRAGEND9_CONTROL7: Self = Self(30064773393);
    pub const MOUSEDRAGEND10_CONTROL7: Self = Self(30064773649);
    pub const MOUSEDRAGEND11_CONTROL7: Self = Self(30064773905);
    pub const MOUSEDRAGEND_CONTROL8: Self = Self(30064771090);
    pub const MOUSEDRAGEND1_CONTROL8: Self = Self(30064771346);
    pub const MOUSEDRAGEND2_CONTROL8: Self = Self(30064771602);
    pub const MOUSEDRAGEND3_CONTROL8: Self = Self(30064771858);
    pub const MOUSEDRAGEND6_CONTROL8: Self = Self(30064772626);
    pub const MOUSEDRAGEND7_CONTROL8: Self = Self(30064772882);
    pub const MOUSEDRAGEND8_CONTROL8: Self = Self(30064773138);
    pub const MOUSEDRAGEND9_CONTROL8: Self = Self(30064773394);
    pub const MOUSEDRAGEND10_CONTROL8: Self = Self(30064773650);
    pub const MOUSEDRAGEND11_CONTROL8: Self = Self(30064773906);
    pub const MOUSEDRAGEND_CONTROL9: Self = Self(30064771091);
    pub const MOUSEDRAGEND1_CONTROL9: Self = Self(30064771347);
    pub const MOUSEDRAGEND2_CONTROL9: Self = Self(30064771603);
    pub const MOUSEDRAGEND3_CONTROL9: Self = Self(30064771859);
    pub const MOUSEDRAGEND6_CONTROL9: Self = Self(30064772627);
    pub const MOUSEDRAGEND7_CONTROL9: Self = Self(30064772883);
    pub const MOUSEDRAGEND8_CONTROL9: Self = Self(30064773139);
    pub const MOUSEDRAGEND9_CONTROL9: Self = Self(30064773395);
    pub const MOUSEDRAGEND10_CONTROL9: Self = Self(30064773651);
    pub const MOUSEDRAGEND11_CONTROL9: Self = Self(30064773907);
    pub const SECONDCLICK_PANE: Self = Self(42949672960);
    pub const SECONDCLICK1_PANE: Self = Self(42949673216);
    pub const SECONDCLICK2_PANE: Self = Self(42949673472);
    pub const SECONDCLICK3_PANE: Self = Self(42949673728);
    pub const SECONDCLICK6_PANE: Self = Self(42949674496);
    pub const SECONDCLICK7_PANE: Self = Self(42949674752);
    pub const SECONDCLICK8_PANE: Self = Self(42949675008);
    pub const SECONDCLICK9_PANE: Self = Self(42949675264);
    pub const SECONDCLICK10_PANE: Self = Self(42949675520);
    pub const SECONDCLICK11_PANE: Self = Self(42949675776);
    pub const SECONDCLICK_STATUS: Self = Self(42949672961);
    pub const SECONDCLICK1_STATUS: Self = Self(42949673217);
    pub const SECONDCLICK2_STATUS: Self = Self(42949673473);
    pub const SECONDCLICK3_STATUS: Self = Self(42949673729);
    pub const SECONDCLICK6_STATUS: Self = Self(42949674497);
    pub const SECONDCLICK7_STATUS: Self = Self(42949674753);
    pub const SECONDCLICK8_STATUS: Self = Self(42949675009);
    pub const SECONDCLICK9_STATUS: Self = Self(42949675265);
    pub const SECONDCLICK10_STATUS: Self = Self(42949675521);
    pub const SECONDCLICK11_STATUS: Self = Self(42949675777);
    pub const SECONDCLICK_STATUS_LEFT: Self = Self(42949672962);
    pub const SECONDCLICK1_STATUS_LEFT: Self = Self(42949673218);
    pub const SECONDCLICK2_STATUS_LEFT: Self = Self(42949673474);
    pub const SECONDCLICK3_STATUS_LEFT: Self = Self(42949673730);
    pub const SECONDCLICK6_STATUS_LEFT: Self = Self(42949674498);
    pub const SECONDCLICK7_STATUS_LEFT: Self = Self(42949674754);
    pub const SECONDCLICK8_STATUS_LEFT: Self = Self(42949675010);
    pub const SECONDCLICK9_STATUS_LEFT: Self = Self(42949675266);
    pub const SECONDCLICK10_STATUS_LEFT: Self = Self(42949675522);
    pub const SECONDCLICK11_STATUS_LEFT: Self = Self(42949675778);
    pub const SECONDCLICK_STATUS_RIGHT: Self = Self(42949672963);
    pub const SECONDCLICK1_STATUS_RIGHT: Self = Self(42949673219);
    pub const SECONDCLICK2_STATUS_RIGHT: Self = Self(42949673475);
    pub const SECONDCLICK3_STATUS_RIGHT: Self = Self(42949673731);
    pub const SECONDCLICK6_STATUS_RIGHT: Self = Self(42949674499);
    pub const SECONDCLICK7_STATUS_RIGHT: Self = Self(42949674755);
    pub const SECONDCLICK8_STATUS_RIGHT: Self = Self(42949675011);
    pub const SECONDCLICK9_STATUS_RIGHT: Self = Self(42949675267);
    pub const SECONDCLICK10_STATUS_RIGHT: Self = Self(42949675523);
    pub const SECONDCLICK11_STATUS_RIGHT: Self = Self(42949675779);
    pub const SECONDCLICK_STATUS_DEFAULT: Self = Self(42949672964);
    pub const SECONDCLICK1_STATUS_DEFAULT: Self = Self(42949673220);
    pub const SECONDCLICK2_STATUS_DEFAULT: Self = Self(42949673476);
    pub const SECONDCLICK3_STATUS_DEFAULT: Self = Self(42949673732);
    pub const SECONDCLICK6_STATUS_DEFAULT: Self = Self(42949674500);
    pub const SECONDCLICK7_STATUS_DEFAULT: Self = Self(42949674756);
    pub const SECONDCLICK8_STATUS_DEFAULT: Self = Self(42949675012);
    pub const SECONDCLICK9_STATUS_DEFAULT: Self = Self(42949675268);
    pub const SECONDCLICK10_STATUS_DEFAULT: Self = Self(42949675524);
    pub const SECONDCLICK11_STATUS_DEFAULT: Self = Self(42949675780);
    pub const SECONDCLICK_BORDER: Self = Self(42949672965);
    pub const SECONDCLICK1_BORDER: Self = Self(42949673221);
    pub const SECONDCLICK2_BORDER: Self = Self(42949673477);
    pub const SECONDCLICK3_BORDER: Self = Self(42949673733);
    pub const SECONDCLICK6_BORDER: Self = Self(42949674501);
    pub const SECONDCLICK7_BORDER: Self = Self(42949674757);
    pub const SECONDCLICK8_BORDER: Self = Self(42949675013);
    pub const SECONDCLICK9_BORDER: Self = Self(42949675269);
    pub const SECONDCLICK10_BORDER: Self = Self(42949675525);
    pub const SECONDCLICK11_BORDER: Self = Self(42949675781);
    pub const SECONDCLICK_SCROLLBAR_UP: Self = Self(42949672966);
    pub const SECONDCLICK1_SCROLLBAR_UP: Self = Self(42949673222);
    pub const SECONDCLICK2_SCROLLBAR_UP: Self = Self(42949673478);
    pub const SECONDCLICK3_SCROLLBAR_UP: Self = Self(42949673734);
    pub const SECONDCLICK6_SCROLLBAR_UP: Self = Self(42949674502);
    pub const SECONDCLICK7_SCROLLBAR_UP: Self = Self(42949674758);
    pub const SECONDCLICK8_SCROLLBAR_UP: Self = Self(42949675014);
    pub const SECONDCLICK9_SCROLLBAR_UP: Self = Self(42949675270);
    pub const SECONDCLICK10_SCROLLBAR_UP: Self = Self(42949675526);
    pub const SECONDCLICK11_SCROLLBAR_UP: Self = Self(42949675782);
    pub const SECONDCLICK_SCROLLBAR_SLIDER: Self = Self(42949672967);
    pub const SECONDCLICK1_SCROLLBAR_SLIDER: Self = Self(42949673223);
    pub const SECONDCLICK2_SCROLLBAR_SLIDER: Self = Self(42949673479);
    pub const SECONDCLICK3_SCROLLBAR_SLIDER: Self = Self(42949673735);
    pub const SECONDCLICK6_SCROLLBAR_SLIDER: Self = Self(42949674503);
    pub const SECONDCLICK7_SCROLLBAR_SLIDER: Self = Self(42949674759);
    pub const SECONDCLICK8_SCROLLBAR_SLIDER: Self = Self(42949675015);
    pub const SECONDCLICK9_SCROLLBAR_SLIDER: Self = Self(42949675271);
    pub const SECONDCLICK10_SCROLLBAR_SLIDER: Self = Self(42949675527);
    pub const SECONDCLICK11_SCROLLBAR_SLIDER: Self = Self(42949675783);
    pub const SECONDCLICK_SCROLLBAR_DOWN: Self = Self(42949672968);
    pub const SECONDCLICK1_SCROLLBAR_DOWN: Self = Self(42949673224);
    pub const SECONDCLICK2_SCROLLBAR_DOWN: Self = Self(42949673480);
    pub const SECONDCLICK3_SCROLLBAR_DOWN: Self = Self(42949673736);
    pub const SECONDCLICK6_SCROLLBAR_DOWN: Self = Self(42949674504);
    pub const SECONDCLICK7_SCROLLBAR_DOWN: Self = Self(42949674760);
    pub const SECONDCLICK8_SCROLLBAR_DOWN: Self = Self(42949675016);
    pub const SECONDCLICK9_SCROLLBAR_DOWN: Self = Self(42949675272);
    pub const SECONDCLICK10_SCROLLBAR_DOWN: Self = Self(42949675528);
    pub const SECONDCLICK11_SCROLLBAR_DOWN: Self = Self(42949675784);
    pub const SECONDCLICK_EMPTY: Self = Self(42949672969);
    pub const SECONDCLICK1_EMPTY: Self = Self(42949673225);
    pub const SECONDCLICK2_EMPTY: Self = Self(42949673481);
    pub const SECONDCLICK3_EMPTY: Self = Self(42949673737);
    pub const SECONDCLICK6_EMPTY: Self = Self(42949674505);
    pub const SECONDCLICK7_EMPTY: Self = Self(42949674761);
    pub const SECONDCLICK8_EMPTY: Self = Self(42949675017);
    pub const SECONDCLICK9_EMPTY: Self = Self(42949675273);
    pub const SECONDCLICK10_EMPTY: Self = Self(42949675529);
    pub const SECONDCLICK11_EMPTY: Self = Self(42949675785);
    pub const SECONDCLICK_CONTROL0: Self = Self(42949672970);
    pub const SECONDCLICK1_CONTROL0: Self = Self(42949673226);
    pub const SECONDCLICK2_CONTROL0: Self = Self(42949673482);
    pub const SECONDCLICK3_CONTROL0: Self = Self(42949673738);
    pub const SECONDCLICK6_CONTROL0: Self = Self(42949674506);
    pub const SECONDCLICK7_CONTROL0: Self = Self(42949674762);
    pub const SECONDCLICK8_CONTROL0: Self = Self(42949675018);
    pub const SECONDCLICK9_CONTROL0: Self = Self(42949675274);
    pub const SECONDCLICK10_CONTROL0: Self = Self(42949675530);
    pub const SECONDCLICK11_CONTROL0: Self = Self(42949675786);
    pub const SECONDCLICK_CONTROL1: Self = Self(42949672971);
    pub const SECONDCLICK1_CONTROL1: Self = Self(42949673227);
    pub const SECONDCLICK2_CONTROL1: Self = Self(42949673483);
    pub const SECONDCLICK3_CONTROL1: Self = Self(42949673739);
    pub const SECONDCLICK6_CONTROL1: Self = Self(42949674507);
    pub const SECONDCLICK7_CONTROL1: Self = Self(42949674763);
    pub const SECONDCLICK8_CONTROL1: Self = Self(42949675019);
    pub const SECONDCLICK9_CONTROL1: Self = Self(42949675275);
    pub const SECONDCLICK10_CONTROL1: Self = Self(42949675531);
    pub const SECONDCLICK11_CONTROL1: Self = Self(42949675787);
    pub const SECONDCLICK_CONTROL2: Self = Self(42949672972);
    pub const SECONDCLICK1_CONTROL2: Self = Self(42949673228);
    pub const SECONDCLICK2_CONTROL2: Self = Self(42949673484);
    pub const SECONDCLICK3_CONTROL2: Self = Self(42949673740);
    pub const SECONDCLICK6_CONTROL2: Self = Self(42949674508);
    pub const SECONDCLICK7_CONTROL2: Self = Self(42949674764);
    pub const SECONDCLICK8_CONTROL2: Self = Self(42949675020);
    pub const SECONDCLICK9_CONTROL2: Self = Self(42949675276);
    pub const SECONDCLICK10_CONTROL2: Self = Self(42949675532);
    pub const SECONDCLICK11_CONTROL2: Self = Self(42949675788);
    pub const SECONDCLICK_CONTROL3: Self = Self(42949672973);
    pub const SECONDCLICK1_CONTROL3: Self = Self(42949673229);
    pub const SECONDCLICK2_CONTROL3: Self = Self(42949673485);
    pub const SECONDCLICK3_CONTROL3: Self = Self(42949673741);
    pub const SECONDCLICK6_CONTROL3: Self = Self(42949674509);
    pub const SECONDCLICK7_CONTROL3: Self = Self(42949674765);
    pub const SECONDCLICK8_CONTROL3: Self = Self(42949675021);
    pub const SECONDCLICK9_CONTROL3: Self = Self(42949675277);
    pub const SECONDCLICK10_CONTROL3: Self = Self(42949675533);
    pub const SECONDCLICK11_CONTROL3: Self = Self(42949675789);
    pub const SECONDCLICK_CONTROL4: Self = Self(42949672974);
    pub const SECONDCLICK1_CONTROL4: Self = Self(42949673230);
    pub const SECONDCLICK2_CONTROL4: Self = Self(42949673486);
    pub const SECONDCLICK3_CONTROL4: Self = Self(42949673742);
    pub const SECONDCLICK6_CONTROL4: Self = Self(42949674510);
    pub const SECONDCLICK7_CONTROL4: Self = Self(42949674766);
    pub const SECONDCLICK8_CONTROL4: Self = Self(42949675022);
    pub const SECONDCLICK9_CONTROL4: Self = Self(42949675278);
    pub const SECONDCLICK10_CONTROL4: Self = Self(42949675534);
    pub const SECONDCLICK11_CONTROL4: Self = Self(42949675790);
    pub const SECONDCLICK_CONTROL5: Self = Self(42949672975);
    pub const SECONDCLICK1_CONTROL5: Self = Self(42949673231);
    pub const SECONDCLICK2_CONTROL5: Self = Self(42949673487);
    pub const SECONDCLICK3_CONTROL5: Self = Self(42949673743);
    pub const SECONDCLICK6_CONTROL5: Self = Self(42949674511);
    pub const SECONDCLICK7_CONTROL5: Self = Self(42949674767);
    pub const SECONDCLICK8_CONTROL5: Self = Self(42949675023);
    pub const SECONDCLICK9_CONTROL5: Self = Self(42949675279);
    pub const SECONDCLICK10_CONTROL5: Self = Self(42949675535);
    pub const SECONDCLICK11_CONTROL5: Self = Self(42949675791);
    pub const SECONDCLICK_CONTROL6: Self = Self(42949672976);
    pub const SECONDCLICK1_CONTROL6: Self = Self(42949673232);
    pub const SECONDCLICK2_CONTROL6: Self = Self(42949673488);
    pub const SECONDCLICK3_CONTROL6: Self = Self(42949673744);
    pub const SECONDCLICK6_CONTROL6: Self = Self(42949674512);
    pub const SECONDCLICK7_CONTROL6: Self = Self(42949674768);
    pub const SECONDCLICK8_CONTROL6: Self = Self(42949675024);
    pub const SECONDCLICK9_CONTROL6: Self = Self(42949675280);
    pub const SECONDCLICK10_CONTROL6: Self = Self(42949675536);
    pub const SECONDCLICK11_CONTROL6: Self = Self(42949675792);
    pub const SECONDCLICK_CONTROL7: Self = Self(42949672977);
    pub const SECONDCLICK1_CONTROL7: Self = Self(42949673233);
    pub const SECONDCLICK2_CONTROL7: Self = Self(42949673489);
    pub const SECONDCLICK3_CONTROL7: Self = Self(42949673745);
    pub const SECONDCLICK6_CONTROL7: Self = Self(42949674513);
    pub const SECONDCLICK7_CONTROL7: Self = Self(42949674769);
    pub const SECONDCLICK8_CONTROL7: Self = Self(42949675025);
    pub const SECONDCLICK9_CONTROL7: Self = Self(42949675281);
    pub const SECONDCLICK10_CONTROL7: Self = Self(42949675537);
    pub const SECONDCLICK11_CONTROL7: Self = Self(42949675793);
    pub const SECONDCLICK_CONTROL8: Self = Self(42949672978);
    pub const SECONDCLICK1_CONTROL8: Self = Self(42949673234);
    pub const SECONDCLICK2_CONTROL8: Self = Self(42949673490);
    pub const SECONDCLICK3_CONTROL8: Self = Self(42949673746);
    pub const SECONDCLICK6_CONTROL8: Self = Self(42949674514);
    pub const SECONDCLICK7_CONTROL8: Self = Self(42949674770);
    pub const SECONDCLICK8_CONTROL8: Self = Self(42949675026);
    pub const SECONDCLICK9_CONTROL8: Self = Self(42949675282);
    pub const SECONDCLICK10_CONTROL8: Self = Self(42949675538);
    pub const SECONDCLICK11_CONTROL8: Self = Self(42949675794);
    pub const SECONDCLICK_CONTROL9: Self = Self(42949672979);
    pub const SECONDCLICK1_CONTROL9: Self = Self(42949673235);
    pub const SECONDCLICK2_CONTROL9: Self = Self(42949673491);
    pub const SECONDCLICK3_CONTROL9: Self = Self(42949673747);
    pub const SECONDCLICK6_CONTROL9: Self = Self(42949674515);
    pub const SECONDCLICK7_CONTROL9: Self = Self(42949674771);
    pub const SECONDCLICK8_CONTROL9: Self = Self(42949675027);
    pub const SECONDCLICK9_CONTROL9: Self = Self(42949675283);
    pub const SECONDCLICK10_CONTROL9: Self = Self(42949675539);
    pub const SECONDCLICK11_CONTROL9: Self = Self(42949675795);
    pub const DOUBLECLICK_PANE: Self = Self(47244640256);
    pub const DOUBLECLICK1_PANE: Self = Self(47244640512);
    pub const DOUBLECLICK2_PANE: Self = Self(47244640768);
    pub const DOUBLECLICK3_PANE: Self = Self(47244641024);
    pub const DOUBLECLICK6_PANE: Self = Self(47244641792);
    pub const DOUBLECLICK7_PANE: Self = Self(47244642048);
    pub const DOUBLECLICK8_PANE: Self = Self(47244642304);
    pub const DOUBLECLICK9_PANE: Self = Self(47244642560);
    pub const DOUBLECLICK10_PANE: Self = Self(47244642816);
    pub const DOUBLECLICK11_PANE: Self = Self(47244643072);
    pub const DOUBLECLICK_STATUS: Self = Self(47244640257);
    pub const DOUBLECLICK1_STATUS: Self = Self(47244640513);
    pub const DOUBLECLICK2_STATUS: Self = Self(47244640769);
    pub const DOUBLECLICK3_STATUS: Self = Self(47244641025);
    pub const DOUBLECLICK6_STATUS: Self = Self(47244641793);
    pub const DOUBLECLICK7_STATUS: Self = Self(47244642049);
    pub const DOUBLECLICK8_STATUS: Self = Self(47244642305);
    pub const DOUBLECLICK9_STATUS: Self = Self(47244642561);
    pub const DOUBLECLICK10_STATUS: Self = Self(47244642817);
    pub const DOUBLECLICK11_STATUS: Self = Self(47244643073);
    pub const DOUBLECLICK_STATUS_LEFT: Self = Self(47244640258);
    pub const DOUBLECLICK1_STATUS_LEFT: Self = Self(47244640514);
    pub const DOUBLECLICK2_STATUS_LEFT: Self = Self(47244640770);
    pub const DOUBLECLICK3_STATUS_LEFT: Self = Self(47244641026);
    pub const DOUBLECLICK6_STATUS_LEFT: Self = Self(47244641794);
    pub const DOUBLECLICK7_STATUS_LEFT: Self = Self(47244642050);
    pub const DOUBLECLICK8_STATUS_LEFT: Self = Self(47244642306);
    pub const DOUBLECLICK9_STATUS_LEFT: Self = Self(47244642562);
    pub const DOUBLECLICK10_STATUS_LEFT: Self = Self(47244642818);
    pub const DOUBLECLICK11_STATUS_LEFT: Self = Self(47244643074);
    pub const DOUBLECLICK_STATUS_RIGHT: Self = Self(47244640259);
    pub const DOUBLECLICK1_STATUS_RIGHT: Self = Self(47244640515);
    pub const DOUBLECLICK2_STATUS_RIGHT: Self = Self(47244640771);
    pub const DOUBLECLICK3_STATUS_RIGHT: Self = Self(47244641027);
    pub const DOUBLECLICK6_STATUS_RIGHT: Self = Self(47244641795);
    pub const DOUBLECLICK7_STATUS_RIGHT: Self = Self(47244642051);
    pub const DOUBLECLICK8_STATUS_RIGHT: Self = Self(47244642307);
    pub const DOUBLECLICK9_STATUS_RIGHT: Self = Self(47244642563);
    pub const DOUBLECLICK10_STATUS_RIGHT: Self = Self(47244642819);
    pub const DOUBLECLICK11_STATUS_RIGHT: Self = Self(47244643075);
    pub const DOUBLECLICK_STATUS_DEFAULT: Self = Self(47244640260);
    pub const DOUBLECLICK1_STATUS_DEFAULT: Self = Self(47244640516);
    pub const DOUBLECLICK2_STATUS_DEFAULT: Self = Self(47244640772);
    pub const DOUBLECLICK3_STATUS_DEFAULT: Self = Self(47244641028);
    pub const DOUBLECLICK6_STATUS_DEFAULT: Self = Self(47244641796);
    pub const DOUBLECLICK7_STATUS_DEFAULT: Self = Self(47244642052);
    pub const DOUBLECLICK8_STATUS_DEFAULT: Self = Self(47244642308);
    pub const DOUBLECLICK9_STATUS_DEFAULT: Self = Self(47244642564);
    pub const DOUBLECLICK10_STATUS_DEFAULT: Self = Self(47244642820);
    pub const DOUBLECLICK11_STATUS_DEFAULT: Self = Self(47244643076);
    pub const DOUBLECLICK_BORDER: Self = Self(47244640261);
    pub const DOUBLECLICK1_BORDER: Self = Self(47244640517);
    pub const DOUBLECLICK2_BORDER: Self = Self(47244640773);
    pub const DOUBLECLICK3_BORDER: Self = Self(47244641029);
    pub const DOUBLECLICK6_BORDER: Self = Self(47244641797);
    pub const DOUBLECLICK7_BORDER: Self = Self(47244642053);
    pub const DOUBLECLICK8_BORDER: Self = Self(47244642309);
    pub const DOUBLECLICK9_BORDER: Self = Self(47244642565);
    pub const DOUBLECLICK10_BORDER: Self = Self(47244642821);
    pub const DOUBLECLICK11_BORDER: Self = Self(47244643077);
    pub const DOUBLECLICK_SCROLLBAR_UP: Self = Self(47244640262);
    pub const DOUBLECLICK1_SCROLLBAR_UP: Self = Self(47244640518);
    pub const DOUBLECLICK2_SCROLLBAR_UP: Self = Self(47244640774);
    pub const DOUBLECLICK3_SCROLLBAR_UP: Self = Self(47244641030);
    pub const DOUBLECLICK6_SCROLLBAR_UP: Self = Self(47244641798);
    pub const DOUBLECLICK7_SCROLLBAR_UP: Self = Self(47244642054);
    pub const DOUBLECLICK8_SCROLLBAR_UP: Self = Self(47244642310);
    pub const DOUBLECLICK9_SCROLLBAR_UP: Self = Self(47244642566);
    pub const DOUBLECLICK10_SCROLLBAR_UP: Self = Self(47244642822);
    pub const DOUBLECLICK11_SCROLLBAR_UP: Self = Self(47244643078);
    pub const DOUBLECLICK_SCROLLBAR_SLIDER: Self = Self(47244640263);
    pub const DOUBLECLICK1_SCROLLBAR_SLIDER: Self = Self(47244640519);
    pub const DOUBLECLICK2_SCROLLBAR_SLIDER: Self = Self(47244640775);
    pub const DOUBLECLICK3_SCROLLBAR_SLIDER: Self = Self(47244641031);
    pub const DOUBLECLICK6_SCROLLBAR_SLIDER: Self = Self(47244641799);
    pub const DOUBLECLICK7_SCROLLBAR_SLIDER: Self = Self(47244642055);
    pub const DOUBLECLICK8_SCROLLBAR_SLIDER: Self = Self(47244642311);
    pub const DOUBLECLICK9_SCROLLBAR_SLIDER: Self = Self(47244642567);
    pub const DOUBLECLICK10_SCROLLBAR_SLIDER: Self = Self(47244642823);
    pub const DOUBLECLICK11_SCROLLBAR_SLIDER: Self = Self(47244643079);
    pub const DOUBLECLICK_SCROLLBAR_DOWN: Self = Self(47244640264);
    pub const DOUBLECLICK1_SCROLLBAR_DOWN: Self = Self(47244640520);
    pub const DOUBLECLICK2_SCROLLBAR_DOWN: Self = Self(47244640776);
    pub const DOUBLECLICK3_SCROLLBAR_DOWN: Self = Self(47244641032);
    pub const DOUBLECLICK6_SCROLLBAR_DOWN: Self = Self(47244641800);
    pub const DOUBLECLICK7_SCROLLBAR_DOWN: Self = Self(47244642056);
    pub const DOUBLECLICK8_SCROLLBAR_DOWN: Self = Self(47244642312);
    pub const DOUBLECLICK9_SCROLLBAR_DOWN: Self = Self(47244642568);
    pub const DOUBLECLICK10_SCROLLBAR_DOWN: Self = Self(47244642824);
    pub const DOUBLECLICK11_SCROLLBAR_DOWN: Self = Self(47244643080);
    pub const DOUBLECLICK_EMPTY: Self = Self(47244640265);
    pub const DOUBLECLICK1_EMPTY: Self = Self(47244640521);
    pub const DOUBLECLICK2_EMPTY: Self = Self(47244640777);
    pub const DOUBLECLICK3_EMPTY: Self = Self(47244641033);
    pub const DOUBLECLICK6_EMPTY: Self = Self(47244641801);
    pub const DOUBLECLICK7_EMPTY: Self = Self(47244642057);
    pub const DOUBLECLICK8_EMPTY: Self = Self(47244642313);
    pub const DOUBLECLICK9_EMPTY: Self = Self(47244642569);
    pub const DOUBLECLICK10_EMPTY: Self = Self(47244642825);
    pub const DOUBLECLICK11_EMPTY: Self = Self(47244643081);
    pub const DOUBLECLICK_CONTROL0: Self = Self(47244640266);
    pub const DOUBLECLICK1_CONTROL0: Self = Self(47244640522);
    pub const DOUBLECLICK2_CONTROL0: Self = Self(47244640778);
    pub const DOUBLECLICK3_CONTROL0: Self = Self(47244641034);
    pub const DOUBLECLICK6_CONTROL0: Self = Self(47244641802);
    pub const DOUBLECLICK7_CONTROL0: Self = Self(47244642058);
    pub const DOUBLECLICK8_CONTROL0: Self = Self(47244642314);
    pub const DOUBLECLICK9_CONTROL0: Self = Self(47244642570);
    pub const DOUBLECLICK10_CONTROL0: Self = Self(47244642826);
    pub const DOUBLECLICK11_CONTROL0: Self = Self(47244643082);
    pub const DOUBLECLICK_CONTROL1: Self = Self(47244640267);
    pub const DOUBLECLICK1_CONTROL1: Self = Self(47244640523);
    pub const DOUBLECLICK2_CONTROL1: Self = Self(47244640779);
    pub const DOUBLECLICK3_CONTROL1: Self = Self(47244641035);
    pub const DOUBLECLICK6_CONTROL1: Self = Self(47244641803);
    pub const DOUBLECLICK7_CONTROL1: Self = Self(47244642059);
    pub const DOUBLECLICK8_CONTROL1: Self = Self(47244642315);
    pub const DOUBLECLICK9_CONTROL1: Self = Self(47244642571);
    pub const DOUBLECLICK10_CONTROL1: Self = Self(47244642827);
    pub const DOUBLECLICK11_CONTROL1: Self = Self(47244643083);
    pub const DOUBLECLICK_CONTROL2: Self = Self(47244640268);
    pub const DOUBLECLICK1_CONTROL2: Self = Self(47244640524);
    pub const DOUBLECLICK2_CONTROL2: Self = Self(47244640780);
    pub const DOUBLECLICK3_CONTROL2: Self = Self(47244641036);
    pub const DOUBLECLICK6_CONTROL2: Self = Self(47244641804);
    pub const DOUBLECLICK7_CONTROL2: Self = Self(47244642060);
    pub const DOUBLECLICK8_CONTROL2: Self = Self(47244642316);
    pub const DOUBLECLICK9_CONTROL2: Self = Self(47244642572);
    pub const DOUBLECLICK10_CONTROL2: Self = Self(47244642828);
    pub const DOUBLECLICK11_CONTROL2: Self = Self(47244643084);
    pub const DOUBLECLICK_CONTROL3: Self = Self(47244640269);
    pub const DOUBLECLICK1_CONTROL3: Self = Self(47244640525);
    pub const DOUBLECLICK2_CONTROL3: Self = Self(47244640781);
    pub const DOUBLECLICK3_CONTROL3: Self = Self(47244641037);
    pub const DOUBLECLICK6_CONTROL3: Self = Self(47244641805);
    pub const DOUBLECLICK7_CONTROL3: Self = Self(47244642061);
    pub const DOUBLECLICK8_CONTROL3: Self = Self(47244642317);
    pub const DOUBLECLICK9_CONTROL3: Self = Self(47244642573);
    pub const DOUBLECLICK10_CONTROL3: Self = Self(47244642829);
    pub const DOUBLECLICK11_CONTROL3: Self = Self(47244643085);
    pub const DOUBLECLICK_CONTROL4: Self = Self(47244640270);
    pub const DOUBLECLICK1_CONTROL4: Self = Self(47244640526);
    pub const DOUBLECLICK2_CONTROL4: Self = Self(47244640782);
    pub const DOUBLECLICK3_CONTROL4: Self = Self(47244641038);
    pub const DOUBLECLICK6_CONTROL4: Self = Self(47244641806);
    pub const DOUBLECLICK7_CONTROL4: Self = Self(47244642062);
    pub const DOUBLECLICK8_CONTROL4: Self = Self(47244642318);
    pub const DOUBLECLICK9_CONTROL4: Self = Self(47244642574);
    pub const DOUBLECLICK10_CONTROL4: Self = Self(47244642830);
    pub const DOUBLECLICK11_CONTROL4: Self = Self(47244643086);
    pub const DOUBLECLICK_CONTROL5: Self = Self(47244640271);
    pub const DOUBLECLICK1_CONTROL5: Self = Self(47244640527);
    pub const DOUBLECLICK2_CONTROL5: Self = Self(47244640783);
    pub const DOUBLECLICK3_CONTROL5: Self = Self(47244641039);
    pub const DOUBLECLICK6_CONTROL5: Self = Self(47244641807);
    pub const DOUBLECLICK7_CONTROL5: Self = Self(47244642063);
    pub const DOUBLECLICK8_CONTROL5: Self = Self(47244642319);
    pub const DOUBLECLICK9_CONTROL5: Self = Self(47244642575);
    pub const DOUBLECLICK10_CONTROL5: Self = Self(47244642831);
    pub const DOUBLECLICK11_CONTROL5: Self = Self(47244643087);
    pub const DOUBLECLICK_CONTROL6: Self = Self(47244640272);
    pub const DOUBLECLICK1_CONTROL6: Self = Self(47244640528);
    pub const DOUBLECLICK2_CONTROL6: Self = Self(47244640784);
    pub const DOUBLECLICK3_CONTROL6: Self = Self(47244641040);
    pub const DOUBLECLICK6_CONTROL6: Self = Self(47244641808);
    pub const DOUBLECLICK7_CONTROL6: Self = Self(47244642064);
    pub const DOUBLECLICK8_CONTROL6: Self = Self(47244642320);
    pub const DOUBLECLICK9_CONTROL6: Self = Self(47244642576);
    pub const DOUBLECLICK10_CONTROL6: Self = Self(47244642832);
    pub const DOUBLECLICK11_CONTROL6: Self = Self(47244643088);
    pub const DOUBLECLICK_CONTROL7: Self = Self(47244640273);
    pub const DOUBLECLICK1_CONTROL7: Self = Self(47244640529);
    pub const DOUBLECLICK2_CONTROL7: Self = Self(47244640785);
    pub const DOUBLECLICK3_CONTROL7: Self = Self(47244641041);
    pub const DOUBLECLICK6_CONTROL7: Self = Self(47244641809);
    pub const DOUBLECLICK7_CONTROL7: Self = Self(47244642065);
    pub const DOUBLECLICK8_CONTROL7: Self = Self(47244642321);
    pub const DOUBLECLICK9_CONTROL7: Self = Self(47244642577);
    pub const DOUBLECLICK10_CONTROL7: Self = Self(47244642833);
    pub const DOUBLECLICK11_CONTROL7: Self = Self(47244643089);
    pub const DOUBLECLICK_CONTROL8: Self = Self(47244640274);
    pub const DOUBLECLICK1_CONTROL8: Self = Self(47244640530);
    pub const DOUBLECLICK2_CONTROL8: Self = Self(47244640786);
    pub const DOUBLECLICK3_CONTROL8: Self = Self(47244641042);
    pub const DOUBLECLICK6_CONTROL8: Self = Self(47244641810);
    pub const DOUBLECLICK7_CONTROL8: Self = Self(47244642066);
    pub const DOUBLECLICK8_CONTROL8: Self = Self(47244642322);
    pub const DOUBLECLICK9_CONTROL8: Self = Self(47244642578);
    pub const DOUBLECLICK10_CONTROL8: Self = Self(47244642834);
    pub const DOUBLECLICK11_CONTROL8: Self = Self(47244643090);
    pub const DOUBLECLICK_CONTROL9: Self = Self(47244640275);
    pub const DOUBLECLICK1_CONTROL9: Self = Self(47244640531);
    pub const DOUBLECLICK2_CONTROL9: Self = Self(47244640787);
    pub const DOUBLECLICK3_CONTROL9: Self = Self(47244641043);
    pub const DOUBLECLICK6_CONTROL9: Self = Self(47244641811);
    pub const DOUBLECLICK7_CONTROL9: Self = Self(47244642067);
    pub const DOUBLECLICK8_CONTROL9: Self = Self(47244642323);
    pub const DOUBLECLICK9_CONTROL9: Self = Self(47244642579);
    pub const DOUBLECLICK10_CONTROL9: Self = Self(47244642835);
    pub const DOUBLECLICK11_CONTROL9: Self = Self(47244643091);
    pub const TRIPLECLICK_PANE: Self = Self(51539607552);
    pub const TRIPLECLICK1_PANE: Self = Self(51539607808);
    pub const TRIPLECLICK2_PANE: Self = Self(51539608064);
    pub const TRIPLECLICK3_PANE: Self = Self(51539608320);
    pub const TRIPLECLICK6_PANE: Self = Self(51539609088);
    pub const TRIPLECLICK7_PANE: Self = Self(51539609344);
    pub const TRIPLECLICK8_PANE: Self = Self(51539609600);
    pub const TRIPLECLICK9_PANE: Self = Self(51539609856);
    pub const TRIPLECLICK10_PANE: Self = Self(51539610112);
    pub const TRIPLECLICK11_PANE: Self = Self(51539610368);
    pub const TRIPLECLICK_STATUS: Self = Self(51539607553);
    pub const TRIPLECLICK1_STATUS: Self = Self(51539607809);
    pub const TRIPLECLICK2_STATUS: Self = Self(51539608065);
    pub const TRIPLECLICK3_STATUS: Self = Self(51539608321);
    pub const TRIPLECLICK6_STATUS: Self = Self(51539609089);
    pub const TRIPLECLICK7_STATUS: Self = Self(51539609345);
    pub const TRIPLECLICK8_STATUS: Self = Self(51539609601);
    pub const TRIPLECLICK9_STATUS: Self = Self(51539609857);
    pub const TRIPLECLICK10_STATUS: Self = Self(51539610113);
    pub const TRIPLECLICK11_STATUS: Self = Self(51539610369);
    pub const TRIPLECLICK_STATUS_LEFT: Self = Self(51539607554);
    pub const TRIPLECLICK1_STATUS_LEFT: Self = Self(51539607810);
    pub const TRIPLECLICK2_STATUS_LEFT: Self = Self(51539608066);
    pub const TRIPLECLICK3_STATUS_LEFT: Self = Self(51539608322);
    pub const TRIPLECLICK6_STATUS_LEFT: Self = Self(51539609090);
    pub const TRIPLECLICK7_STATUS_LEFT: Self = Self(51539609346);
    pub const TRIPLECLICK8_STATUS_LEFT: Self = Self(51539609602);
    pub const TRIPLECLICK9_STATUS_LEFT: Self = Self(51539609858);
    pub const TRIPLECLICK10_STATUS_LEFT: Self = Self(51539610114);
    pub const TRIPLECLICK11_STATUS_LEFT: Self = Self(51539610370);
    pub const TRIPLECLICK_STATUS_RIGHT: Self = Self(51539607555);
    pub const TRIPLECLICK1_STATUS_RIGHT: Self = Self(51539607811);
    pub const TRIPLECLICK2_STATUS_RIGHT: Self = Self(51539608067);
    pub const TRIPLECLICK3_STATUS_RIGHT: Self = Self(51539608323);
    pub const TRIPLECLICK6_STATUS_RIGHT: Self = Self(51539609091);
    pub const TRIPLECLICK7_STATUS_RIGHT: Self = Self(51539609347);
    pub const TRIPLECLICK8_STATUS_RIGHT: Self = Self(51539609603);
    pub const TRIPLECLICK9_STATUS_RIGHT: Self = Self(51539609859);
    pub const TRIPLECLICK10_STATUS_RIGHT: Self = Self(51539610115);
    pub const TRIPLECLICK11_STATUS_RIGHT: Self = Self(51539610371);
    pub const TRIPLECLICK_STATUS_DEFAULT: Self = Self(51539607556);
    pub const TRIPLECLICK1_STATUS_DEFAULT: Self = Self(51539607812);
    pub const TRIPLECLICK2_STATUS_DEFAULT: Self = Self(51539608068);
    pub const TRIPLECLICK3_STATUS_DEFAULT: Self = Self(51539608324);
    pub const TRIPLECLICK6_STATUS_DEFAULT: Self = Self(51539609092);
    pub const TRIPLECLICK7_STATUS_DEFAULT: Self = Self(51539609348);
    pub const TRIPLECLICK8_STATUS_DEFAULT: Self = Self(51539609604);
    pub const TRIPLECLICK9_STATUS_DEFAULT: Self = Self(51539609860);
    pub const TRIPLECLICK10_STATUS_DEFAULT: Self = Self(51539610116);
    pub const TRIPLECLICK11_STATUS_DEFAULT: Self = Self(51539610372);
    pub const TRIPLECLICK_BORDER: Self = Self(51539607557);
    pub const TRIPLECLICK1_BORDER: Self = Self(51539607813);
    pub const TRIPLECLICK2_BORDER: Self = Self(51539608069);
    pub const TRIPLECLICK3_BORDER: Self = Self(51539608325);
    pub const TRIPLECLICK6_BORDER: Self = Self(51539609093);
    pub const TRIPLECLICK7_BORDER: Self = Self(51539609349);
    pub const TRIPLECLICK8_BORDER: Self = Self(51539609605);
    pub const TRIPLECLICK9_BORDER: Self = Self(51539609861);
    pub const TRIPLECLICK10_BORDER: Self = Self(51539610117);
    pub const TRIPLECLICK11_BORDER: Self = Self(51539610373);
    pub const TRIPLECLICK_SCROLLBAR_UP: Self = Self(51539607558);
    pub const TRIPLECLICK1_SCROLLBAR_UP: Self = Self(51539607814);
    pub const TRIPLECLICK2_SCROLLBAR_UP: Self = Self(51539608070);
    pub const TRIPLECLICK3_SCROLLBAR_UP: Self = Self(51539608326);
    pub const TRIPLECLICK6_SCROLLBAR_UP: Self = Self(51539609094);
    pub const TRIPLECLICK7_SCROLLBAR_UP: Self = Self(51539609350);
    pub const TRIPLECLICK8_SCROLLBAR_UP: Self = Self(51539609606);
    pub const TRIPLECLICK9_SCROLLBAR_UP: Self = Self(51539609862);
    pub const TRIPLECLICK10_SCROLLBAR_UP: Self = Self(51539610118);
    pub const TRIPLECLICK11_SCROLLBAR_UP: Self = Self(51539610374);
    pub const TRIPLECLICK_SCROLLBAR_SLIDER: Self = Self(51539607559);
    pub const TRIPLECLICK1_SCROLLBAR_SLIDER: Self = Self(51539607815);
    pub const TRIPLECLICK2_SCROLLBAR_SLIDER: Self = Self(51539608071);
    pub const TRIPLECLICK3_SCROLLBAR_SLIDER: Self = Self(51539608327);
    pub const TRIPLECLICK6_SCROLLBAR_SLIDER: Self = Self(51539609095);
    pub const TRIPLECLICK7_SCROLLBAR_SLIDER: Self = Self(51539609351);
    pub const TRIPLECLICK8_SCROLLBAR_SLIDER: Self = Self(51539609607);
    pub const TRIPLECLICK9_SCROLLBAR_SLIDER: Self = Self(51539609863);
    pub const TRIPLECLICK10_SCROLLBAR_SLIDER: Self = Self(51539610119);
    pub const TRIPLECLICK11_SCROLLBAR_SLIDER: Self = Self(51539610375);
    pub const TRIPLECLICK_SCROLLBAR_DOWN: Self = Self(51539607560);
    pub const TRIPLECLICK1_SCROLLBAR_DOWN: Self = Self(51539607816);
    pub const TRIPLECLICK2_SCROLLBAR_DOWN: Self = Self(51539608072);
    pub const TRIPLECLICK3_SCROLLBAR_DOWN: Self = Self(51539608328);
    pub const TRIPLECLICK6_SCROLLBAR_DOWN: Self = Self(51539609096);
    pub const TRIPLECLICK7_SCROLLBAR_DOWN: Self = Self(51539609352);
    pub const TRIPLECLICK8_SCROLLBAR_DOWN: Self = Self(51539609608);
    pub const TRIPLECLICK9_SCROLLBAR_DOWN: Self = Self(51539609864);
    pub const TRIPLECLICK10_SCROLLBAR_DOWN: Self = Self(51539610120);
    pub const TRIPLECLICK11_SCROLLBAR_DOWN: Self = Self(51539610376);
    pub const TRIPLECLICK_EMPTY: Self = Self(51539607561);
    pub const TRIPLECLICK1_EMPTY: Self = Self(51539607817);
    pub const TRIPLECLICK2_EMPTY: Self = Self(51539608073);
    pub const TRIPLECLICK3_EMPTY: Self = Self(51539608329);
    pub const TRIPLECLICK6_EMPTY: Self = Self(51539609097);
    pub const TRIPLECLICK7_EMPTY: Self = Self(51539609353);
    pub const TRIPLECLICK8_EMPTY: Self = Self(51539609609);
    pub const TRIPLECLICK9_EMPTY: Self = Self(51539609865);
    pub const TRIPLECLICK10_EMPTY: Self = Self(51539610121);
    pub const TRIPLECLICK11_EMPTY: Self = Self(51539610377);
    pub const TRIPLECLICK_CONTROL0: Self = Self(51539607562);
    pub const TRIPLECLICK1_CONTROL0: Self = Self(51539607818);
    pub const TRIPLECLICK2_CONTROL0: Self = Self(51539608074);
    pub const TRIPLECLICK3_CONTROL0: Self = Self(51539608330);
    pub const TRIPLECLICK6_CONTROL0: Self = Self(51539609098);
    pub const TRIPLECLICK7_CONTROL0: Self = Self(51539609354);
    pub const TRIPLECLICK8_CONTROL0: Self = Self(51539609610);
    pub const TRIPLECLICK9_CONTROL0: Self = Self(51539609866);
    pub const TRIPLECLICK10_CONTROL0: Self = Self(51539610122);
    pub const TRIPLECLICK11_CONTROL0: Self = Self(51539610378);
    pub const TRIPLECLICK_CONTROL1: Self = Self(51539607563);
    pub const TRIPLECLICK1_CONTROL1: Self = Self(51539607819);
    pub const TRIPLECLICK2_CONTROL1: Self = Self(51539608075);
    pub const TRIPLECLICK3_CONTROL1: Self = Self(51539608331);
    pub const TRIPLECLICK6_CONTROL1: Self = Self(51539609099);
    pub const TRIPLECLICK7_CONTROL1: Self = Self(51539609355);
    pub const TRIPLECLICK8_CONTROL1: Self = Self(51539609611);
    pub const TRIPLECLICK9_CONTROL1: Self = Self(51539609867);
    pub const TRIPLECLICK10_CONTROL1: Self = Self(51539610123);
    pub const TRIPLECLICK11_CONTROL1: Self = Self(51539610379);
    pub const TRIPLECLICK_CONTROL2: Self = Self(51539607564);
    pub const TRIPLECLICK1_CONTROL2: Self = Self(51539607820);
    pub const TRIPLECLICK2_CONTROL2: Self = Self(51539608076);
    pub const TRIPLECLICK3_CONTROL2: Self = Self(51539608332);
    pub const TRIPLECLICK6_CONTROL2: Self = Self(51539609100);
    pub const TRIPLECLICK7_CONTROL2: Self = Self(51539609356);
    pub const TRIPLECLICK8_CONTROL2: Self = Self(51539609612);
    pub const TRIPLECLICK9_CONTROL2: Self = Self(51539609868);
    pub const TRIPLECLICK10_CONTROL2: Self = Self(51539610124);
    pub const TRIPLECLICK11_CONTROL2: Self = Self(51539610380);
    pub const TRIPLECLICK_CONTROL3: Self = Self(51539607565);
    pub const TRIPLECLICK1_CONTROL3: Self = Self(51539607821);
    pub const TRIPLECLICK2_CONTROL3: Self = Self(51539608077);
    pub const TRIPLECLICK3_CONTROL3: Self = Self(51539608333);
    pub const TRIPLECLICK6_CONTROL3: Self = Self(51539609101);
    pub const TRIPLECLICK7_CONTROL3: Self = Self(51539609357);
    pub const TRIPLECLICK8_CONTROL3: Self = Self(51539609613);
    pub const TRIPLECLICK9_CONTROL3: Self = Self(51539609869);
    pub const TRIPLECLICK10_CONTROL3: Self = Self(51539610125);
    pub const TRIPLECLICK11_CONTROL3: Self = Self(51539610381);
    pub const TRIPLECLICK_CONTROL4: Self = Self(51539607566);
    pub const TRIPLECLICK1_CONTROL4: Self = Self(51539607822);
    pub const TRIPLECLICK2_CONTROL4: Self = Self(51539608078);
    pub const TRIPLECLICK3_CONTROL4: Self = Self(51539608334);
    pub const TRIPLECLICK6_CONTROL4: Self = Self(51539609102);
    pub const TRIPLECLICK7_CONTROL4: Self = Self(51539609358);
    pub const TRIPLECLICK8_CONTROL4: Self = Self(51539609614);
    pub const TRIPLECLICK9_CONTROL4: Self = Self(51539609870);
    pub const TRIPLECLICK10_CONTROL4: Self = Self(51539610126);
    pub const TRIPLECLICK11_CONTROL4: Self = Self(51539610382);
    pub const TRIPLECLICK_CONTROL5: Self = Self(51539607567);
    pub const TRIPLECLICK1_CONTROL5: Self = Self(51539607823);
    pub const TRIPLECLICK2_CONTROL5: Self = Self(51539608079);
    pub const TRIPLECLICK3_CONTROL5: Self = Self(51539608335);
    pub const TRIPLECLICK6_CONTROL5: Self = Self(51539609103);
    pub const TRIPLECLICK7_CONTROL5: Self = Self(51539609359);
    pub const TRIPLECLICK8_CONTROL5: Self = Self(51539609615);
    pub const TRIPLECLICK9_CONTROL5: Self = Self(51539609871);
    pub const TRIPLECLICK10_CONTROL5: Self = Self(51539610127);
    pub const TRIPLECLICK11_CONTROL5: Self = Self(51539610383);
    pub const TRIPLECLICK_CONTROL6: Self = Self(51539607568);
    pub const TRIPLECLICK1_CONTROL6: Self = Self(51539607824);
    pub const TRIPLECLICK2_CONTROL6: Self = Self(51539608080);
    pub const TRIPLECLICK3_CONTROL6: Self = Self(51539608336);
    pub const TRIPLECLICK6_CONTROL6: Self = Self(51539609104);
    pub const TRIPLECLICK7_CONTROL6: Self = Self(51539609360);
    pub const TRIPLECLICK8_CONTROL6: Self = Self(51539609616);
    pub const TRIPLECLICK9_CONTROL6: Self = Self(51539609872);
    pub const TRIPLECLICK10_CONTROL6: Self = Self(51539610128);
    pub const TRIPLECLICK11_CONTROL6: Self = Self(51539610384);
    pub const TRIPLECLICK_CONTROL7: Self = Self(51539607569);
    pub const TRIPLECLICK1_CONTROL7: Self = Self(51539607825);
    pub const TRIPLECLICK2_CONTROL7: Self = Self(51539608081);
    pub const TRIPLECLICK3_CONTROL7: Self = Self(51539608337);
    pub const TRIPLECLICK6_CONTROL7: Self = Self(51539609105);
    pub const TRIPLECLICK7_CONTROL7: Self = Self(51539609361);
    pub const TRIPLECLICK8_CONTROL7: Self = Self(51539609617);
    pub const TRIPLECLICK9_CONTROL7: Self = Self(51539609873);
    pub const TRIPLECLICK10_CONTROL7: Self = Self(51539610129);
    pub const TRIPLECLICK11_CONTROL7: Self = Self(51539610385);
    pub const TRIPLECLICK_CONTROL8: Self = Self(51539607570);
    pub const TRIPLECLICK1_CONTROL8: Self = Self(51539607826);
    pub const TRIPLECLICK2_CONTROL8: Self = Self(51539608082);
    pub const TRIPLECLICK3_CONTROL8: Self = Self(51539608338);
    pub const TRIPLECLICK6_CONTROL8: Self = Self(51539609106);
    pub const TRIPLECLICK7_CONTROL8: Self = Self(51539609362);
    pub const TRIPLECLICK8_CONTROL8: Self = Self(51539609618);
    pub const TRIPLECLICK9_CONTROL8: Self = Self(51539609874);
    pub const TRIPLECLICK10_CONTROL8: Self = Self(51539610130);
    pub const TRIPLECLICK11_CONTROL8: Self = Self(51539610386);
    pub const TRIPLECLICK_CONTROL9: Self = Self(51539607571);
    pub const TRIPLECLICK1_CONTROL9: Self = Self(51539607827);
    pub const TRIPLECLICK2_CONTROL9: Self = Self(51539608083);
    pub const TRIPLECLICK3_CONTROL9: Self = Self(51539608339);
    pub const TRIPLECLICK6_CONTROL9: Self = Self(51539609107);
    pub const TRIPLECLICK7_CONTROL9: Self = Self(51539609363);
    pub const TRIPLECLICK8_CONTROL9: Self = Self(51539609619);
    pub const TRIPLECLICK9_CONTROL9: Self = Self(51539609875);
    pub const TRIPLECLICK10_CONTROL9: Self = Self(51539610131);
    pub const TRIPLECLICK11_CONTROL9: Self = Self(51539610387);
}
/// The largest `N` a `UserN` key name accepts (upstream `KEYC_NUSER`).
pub const KEYC_NUSER: u32 = 1000;

/// Key names and their keys, in upstream order.
///
/// The order matters: parsing takes the first case-insensitive match and printing
/// the first entry for a key, so an earlier name wins (`IC` prints, `Insert`
/// only parses). The flags on an entry are part of what a name means (`Up` is a
/// cursor key); printing compares only the key without modifiers or flags.
static KEY_NAMES: [(&[u8], Key); 1379] = [
    (b"F1", Key::F1.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F2", Key::F2.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F3", Key::F3.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F4", Key::F4.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F5", Key::F5.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F6", Key::F6.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F7", Key::F7.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F8", Key::F8.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F9", Key::F9.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F10", Key::F10.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F11", Key::F11.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"F12", Key::F12.with_modifiers(KeyModifiers::IMPLIED_META)),
    (b"IC", Key::IC.with_modifiers(KeyModifiers::IMPLIED_META)),
    (
        b"Insert",
        Key::IC.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (b"DC", Key::DC.with_modifiers(KeyModifiers::IMPLIED_META)),
    (
        b"Delete",
        Key::DC.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (
        b"Home",
        Key::HOME.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (b"End", Key::END.with_modifiers(KeyModifiers::IMPLIED_META)),
    (
        b"NPage",
        Key::NPAGE.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (
        b"PageDown",
        Key::NPAGE.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (
        b"PgDn",
        Key::NPAGE.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (
        b"PPage",
        Key::PPAGE.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (
        b"PageUp",
        Key::PPAGE.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (
        b"PgUp",
        Key::PPAGE.with_modifiers(KeyModifiers::IMPLIED_META),
    ),
    (b"BTab", Key::BTAB),
    (b"Space", Key::from_char(' ')),
    (b"BSpace", Key::BSPACE),
    (b"[NUL]", c0_control::C0_NUL.key()),
    (b"[SOH]", c0_control::C0_SOH.key()),
    (b"[STX]", c0_control::C0_STX.key()),
    (b"[ETX]", c0_control::C0_ETX.key()),
    (b"[EOT]", c0_control::C0_EOT.key()),
    (b"[ENQ]", c0_control::C0_ENQ.key()),
    (b"[ASC]", c0_control::C0_ASC.key()),
    (b"[BEL]", c0_control::C0_BEL.key()),
    (b"[BS]", c0_control::C0_BS.key()),
    (b"Tab", c0_control::C0_HT.key()),
    (b"[LF]", c0_control::C0_LF.key()),
    (b"[VT]", c0_control::C0_VT.key()),
    (b"[FF]", c0_control::C0_FF.key()),
    (b"Enter", c0_control::C0_CR.key()),
    (b"[SO]", c0_control::C0_SO.key()),
    (b"[SI]", c0_control::C0_SI.key()),
    (b"[DLE]", c0_control::C0_DLE.key()),
    (b"[DC1]", c0_control::C0_DC1.key()),
    (b"[DC2]", c0_control::C0_DC2.key()),
    (b"[DC3]", c0_control::C0_DC3.key()),
    (b"[DC4]", c0_control::C0_DC4.key()),
    (b"[NAK]", c0_control::C0_NAK.key()),
    (b"[SYN]", c0_control::C0_SYN.key()),
    (b"[ETB]", c0_control::C0_ETB.key()),
    (b"[CAN]", c0_control::C0_CAN.key()),
    (b"[EM]", c0_control::C0_EM.key()),
    (b"[SUB]", c0_control::C0_SUB.key()),
    (b"Escape", c0_control::C0_ESC.key()),
    (b"[FS]", c0_control::C0_FS.key()),
    (b"[GS]", c0_control::C0_GS.key()),
    (b"[RS]", c0_control::C0_RS.key()),
    (b"[US]", c0_control::C0_US.key()),
    (
        b"Up",
        Key::UP.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::IMPLIED_META)),
    ),
    (
        b"Down",
        Key::DOWN.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::IMPLIED_META)),
    ),
    (
        b"Left",
        Key::LEFT.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::IMPLIED_META)),
    ),
    (
        b"Right",
        Key::RIGHT.with_modifiers(KeyModifiers::CURSOR.union(KeyModifiers::IMPLIED_META)),
    ),
    (b"KP/", Key::KP_SLASH.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP*", Key::KP_STAR.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP-", Key::KP_MINUS.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP7", Key::KP_SEVEN.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP8", Key::KP_EIGHT.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP9", Key::KP_NINE.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP+", Key::KP_PLUS.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP4", Key::KP_FOUR.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP5", Key::KP_FIVE.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP6", Key::KP_SIX.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP1", Key::KP_ONE.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP2", Key::KP_TWO.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP3", Key::KP_THREE.with_modifiers(KeyModifiers::KEYPAD)),
    (
        b"KPEnter",
        Key::KP_ENTER.with_modifiers(KeyModifiers::KEYPAD),
    ),
    (b"KP0", Key::KP_ZERO.with_modifiers(KeyModifiers::KEYPAD)),
    (b"KP.", Key::KP_PERIOD.with_modifiers(KeyModifiers::KEYPAD)),
    (b"MouseDown1Pane", Key::MOUSEDOWN1_PANE),
    (b"MouseDown1Status", Key::MOUSEDOWN1_STATUS),
    (b"MouseDown1StatusLeft", Key::MOUSEDOWN1_STATUS_LEFT),
    (b"MouseDown1StatusRight", Key::MOUSEDOWN1_STATUS_RIGHT),
    (b"MouseDown1StatusDefault", Key::MOUSEDOWN1_STATUS_DEFAULT),
    (b"MouseDown1ScrollbarUp", Key::MOUSEDOWN1_SCROLLBAR_UP),
    (
        b"MouseDown1ScrollbarSlider",
        Key::MOUSEDOWN1_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown1ScrollbarDown", Key::MOUSEDOWN1_SCROLLBAR_DOWN),
    (b"MouseDown1Empty", Key::MOUSEDOWN1_EMPTY),
    (b"MouseDown1Border", Key::MOUSEDOWN1_BORDER),
    (b"MouseDown1Control0", Key::MOUSEDOWN1_CONTROL0),
    (b"MouseDown1Control1", Key::MOUSEDOWN1_CONTROL1),
    (b"MouseDown1Control2", Key::MOUSEDOWN1_CONTROL2),
    (b"MouseDown1Control3", Key::MOUSEDOWN1_CONTROL3),
    (b"MouseDown1Control4", Key::MOUSEDOWN1_CONTROL4),
    (b"MouseDown1Control5", Key::MOUSEDOWN1_CONTROL5),
    (b"MouseDown1Control6", Key::MOUSEDOWN1_CONTROL6),
    (b"MouseDown1Control7", Key::MOUSEDOWN1_CONTROL7),
    (b"MouseDown1Control8", Key::MOUSEDOWN1_CONTROL8),
    (b"MouseDown1Control9", Key::MOUSEDOWN1_CONTROL9),
    (b"MouseDown2Pane", Key::MOUSEDOWN2_PANE),
    (b"MouseDown2Status", Key::MOUSEDOWN2_STATUS),
    (b"MouseDown2StatusLeft", Key::MOUSEDOWN2_STATUS_LEFT),
    (b"MouseDown2StatusRight", Key::MOUSEDOWN2_STATUS_RIGHT),
    (b"MouseDown2StatusDefault", Key::MOUSEDOWN2_STATUS_DEFAULT),
    (b"MouseDown2ScrollbarUp", Key::MOUSEDOWN2_SCROLLBAR_UP),
    (
        b"MouseDown2ScrollbarSlider",
        Key::MOUSEDOWN2_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown2ScrollbarDown", Key::MOUSEDOWN2_SCROLLBAR_DOWN),
    (b"MouseDown2Empty", Key::MOUSEDOWN2_EMPTY),
    (b"MouseDown2Border", Key::MOUSEDOWN2_BORDER),
    (b"MouseDown2Control0", Key::MOUSEDOWN2_CONTROL0),
    (b"MouseDown2Control1", Key::MOUSEDOWN2_CONTROL1),
    (b"MouseDown2Control2", Key::MOUSEDOWN2_CONTROL2),
    (b"MouseDown2Control3", Key::MOUSEDOWN2_CONTROL3),
    (b"MouseDown2Control4", Key::MOUSEDOWN2_CONTROL4),
    (b"MouseDown2Control5", Key::MOUSEDOWN2_CONTROL5),
    (b"MouseDown2Control6", Key::MOUSEDOWN2_CONTROL6),
    (b"MouseDown2Control7", Key::MOUSEDOWN2_CONTROL7),
    (b"MouseDown2Control8", Key::MOUSEDOWN2_CONTROL8),
    (b"MouseDown2Control9", Key::MOUSEDOWN2_CONTROL9),
    (b"MouseDown3Pane", Key::MOUSEDOWN3_PANE),
    (b"MouseDown3Status", Key::MOUSEDOWN3_STATUS),
    (b"MouseDown3StatusLeft", Key::MOUSEDOWN3_STATUS_LEFT),
    (b"MouseDown3StatusRight", Key::MOUSEDOWN3_STATUS_RIGHT),
    (b"MouseDown3StatusDefault", Key::MOUSEDOWN3_STATUS_DEFAULT),
    (b"MouseDown3ScrollbarUp", Key::MOUSEDOWN3_SCROLLBAR_UP),
    (
        b"MouseDown3ScrollbarSlider",
        Key::MOUSEDOWN3_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown3ScrollbarDown", Key::MOUSEDOWN3_SCROLLBAR_DOWN),
    (b"MouseDown3Empty", Key::MOUSEDOWN3_EMPTY),
    (b"MouseDown3Border", Key::MOUSEDOWN3_BORDER),
    (b"MouseDown3Control0", Key::MOUSEDOWN3_CONTROL0),
    (b"MouseDown3Control1", Key::MOUSEDOWN3_CONTROL1),
    (b"MouseDown3Control2", Key::MOUSEDOWN3_CONTROL2),
    (b"MouseDown3Control3", Key::MOUSEDOWN3_CONTROL3),
    (b"MouseDown3Control4", Key::MOUSEDOWN3_CONTROL4),
    (b"MouseDown3Control5", Key::MOUSEDOWN3_CONTROL5),
    (b"MouseDown3Control6", Key::MOUSEDOWN3_CONTROL6),
    (b"MouseDown3Control7", Key::MOUSEDOWN3_CONTROL7),
    (b"MouseDown3Control8", Key::MOUSEDOWN3_CONTROL8),
    (b"MouseDown3Control9", Key::MOUSEDOWN3_CONTROL9),
    (b"MouseDown6Pane", Key::MOUSEDOWN6_PANE),
    (b"MouseDown6Status", Key::MOUSEDOWN6_STATUS),
    (b"MouseDown6StatusLeft", Key::MOUSEDOWN6_STATUS_LEFT),
    (b"MouseDown6StatusRight", Key::MOUSEDOWN6_STATUS_RIGHT),
    (b"MouseDown6StatusDefault", Key::MOUSEDOWN6_STATUS_DEFAULT),
    (b"MouseDown6ScrollbarUp", Key::MOUSEDOWN6_SCROLLBAR_UP),
    (
        b"MouseDown6ScrollbarSlider",
        Key::MOUSEDOWN6_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown6ScrollbarDown", Key::MOUSEDOWN6_SCROLLBAR_DOWN),
    (b"MouseDown6Empty", Key::MOUSEDOWN6_EMPTY),
    (b"MouseDown6Border", Key::MOUSEDOWN6_BORDER),
    (b"MouseDown6Control0", Key::MOUSEDOWN6_CONTROL0),
    (b"MouseDown6Control1", Key::MOUSEDOWN6_CONTROL1),
    (b"MouseDown6Control2", Key::MOUSEDOWN6_CONTROL2),
    (b"MouseDown6Control3", Key::MOUSEDOWN6_CONTROL3),
    (b"MouseDown6Control4", Key::MOUSEDOWN6_CONTROL4),
    (b"MouseDown6Control5", Key::MOUSEDOWN6_CONTROL5),
    (b"MouseDown6Control6", Key::MOUSEDOWN6_CONTROL6),
    (b"MouseDown6Control7", Key::MOUSEDOWN6_CONTROL7),
    (b"MouseDown6Control8", Key::MOUSEDOWN6_CONTROL8),
    (b"MouseDown6Control9", Key::MOUSEDOWN6_CONTROL9),
    (b"MouseDown7Pane", Key::MOUSEDOWN7_PANE),
    (b"MouseDown7Status", Key::MOUSEDOWN7_STATUS),
    (b"MouseDown7StatusLeft", Key::MOUSEDOWN7_STATUS_LEFT),
    (b"MouseDown7StatusRight", Key::MOUSEDOWN7_STATUS_RIGHT),
    (b"MouseDown7StatusDefault", Key::MOUSEDOWN7_STATUS_DEFAULT),
    (b"MouseDown7ScrollbarUp", Key::MOUSEDOWN7_SCROLLBAR_UP),
    (
        b"MouseDown7ScrollbarSlider",
        Key::MOUSEDOWN7_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown7ScrollbarDown", Key::MOUSEDOWN7_SCROLLBAR_DOWN),
    (b"MouseDown7Empty", Key::MOUSEDOWN7_EMPTY),
    (b"MouseDown7Border", Key::MOUSEDOWN7_BORDER),
    (b"MouseDown7Control0", Key::MOUSEDOWN7_CONTROL0),
    (b"MouseDown7Control1", Key::MOUSEDOWN7_CONTROL1),
    (b"MouseDown7Control2", Key::MOUSEDOWN7_CONTROL2),
    (b"MouseDown7Control3", Key::MOUSEDOWN7_CONTROL3),
    (b"MouseDown7Control4", Key::MOUSEDOWN7_CONTROL4),
    (b"MouseDown7Control5", Key::MOUSEDOWN7_CONTROL5),
    (b"MouseDown7Control6", Key::MOUSEDOWN7_CONTROL6),
    (b"MouseDown7Control7", Key::MOUSEDOWN7_CONTROL7),
    (b"MouseDown7Control8", Key::MOUSEDOWN7_CONTROL8),
    (b"MouseDown7Control9", Key::MOUSEDOWN7_CONTROL9),
    (b"MouseDown8Pane", Key::MOUSEDOWN8_PANE),
    (b"MouseDown8Status", Key::MOUSEDOWN8_STATUS),
    (b"MouseDown8StatusLeft", Key::MOUSEDOWN8_STATUS_LEFT),
    (b"MouseDown8StatusRight", Key::MOUSEDOWN8_STATUS_RIGHT),
    (b"MouseDown8StatusDefault", Key::MOUSEDOWN8_STATUS_DEFAULT),
    (b"MouseDown8ScrollbarUp", Key::MOUSEDOWN8_SCROLLBAR_UP),
    (
        b"MouseDown8ScrollbarSlider",
        Key::MOUSEDOWN8_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown8ScrollbarDown", Key::MOUSEDOWN8_SCROLLBAR_DOWN),
    (b"MouseDown8Empty", Key::MOUSEDOWN8_EMPTY),
    (b"MouseDown8Border", Key::MOUSEDOWN8_BORDER),
    (b"MouseDown8Control0", Key::MOUSEDOWN8_CONTROL0),
    (b"MouseDown8Control1", Key::MOUSEDOWN8_CONTROL1),
    (b"MouseDown8Control2", Key::MOUSEDOWN8_CONTROL2),
    (b"MouseDown8Control3", Key::MOUSEDOWN8_CONTROL3),
    (b"MouseDown8Control4", Key::MOUSEDOWN8_CONTROL4),
    (b"MouseDown8Control5", Key::MOUSEDOWN8_CONTROL5),
    (b"MouseDown8Control6", Key::MOUSEDOWN8_CONTROL6),
    (b"MouseDown8Control7", Key::MOUSEDOWN8_CONTROL7),
    (b"MouseDown8Control8", Key::MOUSEDOWN8_CONTROL8),
    (b"MouseDown8Control9", Key::MOUSEDOWN8_CONTROL9),
    (b"MouseDown9Pane", Key::MOUSEDOWN9_PANE),
    (b"MouseDown9Status", Key::MOUSEDOWN9_STATUS),
    (b"MouseDown9StatusLeft", Key::MOUSEDOWN9_STATUS_LEFT),
    (b"MouseDown9StatusRight", Key::MOUSEDOWN9_STATUS_RIGHT),
    (b"MouseDown9StatusDefault", Key::MOUSEDOWN9_STATUS_DEFAULT),
    (b"MouseDown9ScrollbarUp", Key::MOUSEDOWN9_SCROLLBAR_UP),
    (
        b"MouseDown9ScrollbarSlider",
        Key::MOUSEDOWN9_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown9ScrollbarDown", Key::MOUSEDOWN9_SCROLLBAR_DOWN),
    (b"MouseDown9Empty", Key::MOUSEDOWN9_EMPTY),
    (b"MouseDown9Border", Key::MOUSEDOWN9_BORDER),
    (b"MouseDown9Control0", Key::MOUSEDOWN9_CONTROL0),
    (b"MouseDown9Control1", Key::MOUSEDOWN9_CONTROL1),
    (b"MouseDown9Control2", Key::MOUSEDOWN9_CONTROL2),
    (b"MouseDown9Control3", Key::MOUSEDOWN9_CONTROL3),
    (b"MouseDown9Control4", Key::MOUSEDOWN9_CONTROL4),
    (b"MouseDown9Control5", Key::MOUSEDOWN9_CONTROL5),
    (b"MouseDown9Control6", Key::MOUSEDOWN9_CONTROL6),
    (b"MouseDown9Control7", Key::MOUSEDOWN9_CONTROL7),
    (b"MouseDown9Control8", Key::MOUSEDOWN9_CONTROL8),
    (b"MouseDown9Control9", Key::MOUSEDOWN9_CONTROL9),
    (b"MouseDown10Pane", Key::MOUSEDOWN10_PANE),
    (b"MouseDown10Status", Key::MOUSEDOWN10_STATUS),
    (b"MouseDown10StatusLeft", Key::MOUSEDOWN10_STATUS_LEFT),
    (b"MouseDown10StatusRight", Key::MOUSEDOWN10_STATUS_RIGHT),
    (b"MouseDown10StatusDefault", Key::MOUSEDOWN10_STATUS_DEFAULT),
    (b"MouseDown10ScrollbarUp", Key::MOUSEDOWN10_SCROLLBAR_UP),
    (
        b"MouseDown10ScrollbarSlider",
        Key::MOUSEDOWN10_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown10ScrollbarDown", Key::MOUSEDOWN10_SCROLLBAR_DOWN),
    (b"MouseDown10Empty", Key::MOUSEDOWN10_EMPTY),
    (b"MouseDown10Border", Key::MOUSEDOWN10_BORDER),
    (b"MouseDown10Control0", Key::MOUSEDOWN10_CONTROL0),
    (b"MouseDown10Control1", Key::MOUSEDOWN10_CONTROL1),
    (b"MouseDown10Control2", Key::MOUSEDOWN10_CONTROL2),
    (b"MouseDown10Control3", Key::MOUSEDOWN10_CONTROL3),
    (b"MouseDown10Control4", Key::MOUSEDOWN10_CONTROL4),
    (b"MouseDown10Control5", Key::MOUSEDOWN10_CONTROL5),
    (b"MouseDown10Control6", Key::MOUSEDOWN10_CONTROL6),
    (b"MouseDown10Control7", Key::MOUSEDOWN10_CONTROL7),
    (b"MouseDown10Control8", Key::MOUSEDOWN10_CONTROL8),
    (b"MouseDown10Control9", Key::MOUSEDOWN10_CONTROL9),
    (b"MouseDown11Pane", Key::MOUSEDOWN11_PANE),
    (b"MouseDown11Status", Key::MOUSEDOWN11_STATUS),
    (b"MouseDown11StatusLeft", Key::MOUSEDOWN11_STATUS_LEFT),
    (b"MouseDown11StatusRight", Key::MOUSEDOWN11_STATUS_RIGHT),
    (b"MouseDown11StatusDefault", Key::MOUSEDOWN11_STATUS_DEFAULT),
    (b"MouseDown11ScrollbarUp", Key::MOUSEDOWN11_SCROLLBAR_UP),
    (
        b"MouseDown11ScrollbarSlider",
        Key::MOUSEDOWN11_SCROLLBAR_SLIDER,
    ),
    (b"MouseDown11ScrollbarDown", Key::MOUSEDOWN11_SCROLLBAR_DOWN),
    (b"MouseDown11Empty", Key::MOUSEDOWN11_EMPTY),
    (b"MouseDown11Border", Key::MOUSEDOWN11_BORDER),
    (b"MouseDown11Control0", Key::MOUSEDOWN11_CONTROL0),
    (b"MouseDown11Control1", Key::MOUSEDOWN11_CONTROL1),
    (b"MouseDown11Control2", Key::MOUSEDOWN11_CONTROL2),
    (b"MouseDown11Control3", Key::MOUSEDOWN11_CONTROL3),
    (b"MouseDown11Control4", Key::MOUSEDOWN11_CONTROL4),
    (b"MouseDown11Control5", Key::MOUSEDOWN11_CONTROL5),
    (b"MouseDown11Control6", Key::MOUSEDOWN11_CONTROL6),
    (b"MouseDown11Control7", Key::MOUSEDOWN11_CONTROL7),
    (b"MouseDown11Control8", Key::MOUSEDOWN11_CONTROL8),
    (b"MouseDown11Control9", Key::MOUSEDOWN11_CONTROL9),
    (b"MouseUp1Pane", Key::MOUSEUP1_PANE),
    (b"MouseUp1Status", Key::MOUSEUP1_STATUS),
    (b"MouseUp1StatusLeft", Key::MOUSEUP1_STATUS_LEFT),
    (b"MouseUp1StatusRight", Key::MOUSEUP1_STATUS_RIGHT),
    (b"MouseUp1StatusDefault", Key::MOUSEUP1_STATUS_DEFAULT),
    (b"MouseUp1ScrollbarUp", Key::MOUSEUP1_SCROLLBAR_UP),
    (b"MouseUp1ScrollbarSlider", Key::MOUSEUP1_SCROLLBAR_SLIDER),
    (b"MouseUp1ScrollbarDown", Key::MOUSEUP1_SCROLLBAR_DOWN),
    (b"MouseUp1Empty", Key::MOUSEUP1_EMPTY),
    (b"MouseUp1Border", Key::MOUSEUP1_BORDER),
    (b"MouseUp1Control0", Key::MOUSEUP1_CONTROL0),
    (b"MouseUp1Control1", Key::MOUSEUP1_CONTROL1),
    (b"MouseUp1Control2", Key::MOUSEUP1_CONTROL2),
    (b"MouseUp1Control3", Key::MOUSEUP1_CONTROL3),
    (b"MouseUp1Control4", Key::MOUSEUP1_CONTROL4),
    (b"MouseUp1Control5", Key::MOUSEUP1_CONTROL5),
    (b"MouseUp1Control6", Key::MOUSEUP1_CONTROL6),
    (b"MouseUp1Control7", Key::MOUSEUP1_CONTROL7),
    (b"MouseUp1Control8", Key::MOUSEUP1_CONTROL8),
    (b"MouseUp1Control9", Key::MOUSEUP1_CONTROL9),
    (b"MouseUp2Pane", Key::MOUSEUP2_PANE),
    (b"MouseUp2Status", Key::MOUSEUP2_STATUS),
    (b"MouseUp2StatusLeft", Key::MOUSEUP2_STATUS_LEFT),
    (b"MouseUp2StatusRight", Key::MOUSEUP2_STATUS_RIGHT),
    (b"MouseUp2StatusDefault", Key::MOUSEUP2_STATUS_DEFAULT),
    (b"MouseUp2ScrollbarUp", Key::MOUSEUP2_SCROLLBAR_UP),
    (b"MouseUp2ScrollbarSlider", Key::MOUSEUP2_SCROLLBAR_SLIDER),
    (b"MouseUp2ScrollbarDown", Key::MOUSEUP2_SCROLLBAR_DOWN),
    (b"MouseUp2Empty", Key::MOUSEUP2_EMPTY),
    (b"MouseUp2Border", Key::MOUSEUP2_BORDER),
    (b"MouseUp2Control0", Key::MOUSEUP2_CONTROL0),
    (b"MouseUp2Control1", Key::MOUSEUP2_CONTROL1),
    (b"MouseUp2Control2", Key::MOUSEUP2_CONTROL2),
    (b"MouseUp2Control3", Key::MOUSEUP2_CONTROL3),
    (b"MouseUp2Control4", Key::MOUSEUP2_CONTROL4),
    (b"MouseUp2Control5", Key::MOUSEUP2_CONTROL5),
    (b"MouseUp2Control6", Key::MOUSEUP2_CONTROL6),
    (b"MouseUp2Control7", Key::MOUSEUP2_CONTROL7),
    (b"MouseUp2Control8", Key::MOUSEUP2_CONTROL8),
    (b"MouseUp2Control9", Key::MOUSEUP2_CONTROL9),
    (b"MouseUp3Pane", Key::MOUSEUP3_PANE),
    (b"MouseUp3Status", Key::MOUSEUP3_STATUS),
    (b"MouseUp3StatusLeft", Key::MOUSEUP3_STATUS_LEFT),
    (b"MouseUp3StatusRight", Key::MOUSEUP3_STATUS_RIGHT),
    (b"MouseUp3StatusDefault", Key::MOUSEUP3_STATUS_DEFAULT),
    (b"MouseUp3ScrollbarUp", Key::MOUSEUP3_SCROLLBAR_UP),
    (b"MouseUp3ScrollbarSlider", Key::MOUSEUP3_SCROLLBAR_SLIDER),
    (b"MouseUp3ScrollbarDown", Key::MOUSEUP3_SCROLLBAR_DOWN),
    (b"MouseUp3Empty", Key::MOUSEUP3_EMPTY),
    (b"MouseUp3Border", Key::MOUSEUP3_BORDER),
    (b"MouseUp3Control0", Key::MOUSEUP3_CONTROL0),
    (b"MouseUp3Control1", Key::MOUSEUP3_CONTROL1),
    (b"MouseUp3Control2", Key::MOUSEUP3_CONTROL2),
    (b"MouseUp3Control3", Key::MOUSEUP3_CONTROL3),
    (b"MouseUp3Control4", Key::MOUSEUP3_CONTROL4),
    (b"MouseUp3Control5", Key::MOUSEUP3_CONTROL5),
    (b"MouseUp3Control6", Key::MOUSEUP3_CONTROL6),
    (b"MouseUp3Control7", Key::MOUSEUP3_CONTROL7),
    (b"MouseUp3Control8", Key::MOUSEUP3_CONTROL8),
    (b"MouseUp3Control9", Key::MOUSEUP3_CONTROL9),
    (b"MouseUp6Pane", Key::MOUSEUP6_PANE),
    (b"MouseUp6Status", Key::MOUSEUP6_STATUS),
    (b"MouseUp6StatusLeft", Key::MOUSEUP6_STATUS_LEFT),
    (b"MouseUp6StatusRight", Key::MOUSEUP6_STATUS_RIGHT),
    (b"MouseUp6StatusDefault", Key::MOUSEUP6_STATUS_DEFAULT),
    (b"MouseUp6ScrollbarUp", Key::MOUSEUP6_SCROLLBAR_UP),
    (b"MouseUp6ScrollbarSlider", Key::MOUSEUP6_SCROLLBAR_SLIDER),
    (b"MouseUp6ScrollbarDown", Key::MOUSEUP6_SCROLLBAR_DOWN),
    (b"MouseUp6Empty", Key::MOUSEUP6_EMPTY),
    (b"MouseUp6Border", Key::MOUSEUP6_BORDER),
    (b"MouseUp6Control0", Key::MOUSEUP6_CONTROL0),
    (b"MouseUp6Control1", Key::MOUSEUP6_CONTROL1),
    (b"MouseUp6Control2", Key::MOUSEUP6_CONTROL2),
    (b"MouseUp6Control3", Key::MOUSEUP6_CONTROL3),
    (b"MouseUp6Control4", Key::MOUSEUP6_CONTROL4),
    (b"MouseUp6Control5", Key::MOUSEUP6_CONTROL5),
    (b"MouseUp6Control6", Key::MOUSEUP6_CONTROL6),
    (b"MouseUp6Control7", Key::MOUSEUP6_CONTROL7),
    (b"MouseUp6Control8", Key::MOUSEUP6_CONTROL8),
    (b"MouseUp6Control9", Key::MOUSEUP6_CONTROL9),
    (b"MouseUp7Pane", Key::MOUSEUP7_PANE),
    (b"MouseUp7Status", Key::MOUSEUP7_STATUS),
    (b"MouseUp7StatusLeft", Key::MOUSEUP7_STATUS_LEFT),
    (b"MouseUp7StatusRight", Key::MOUSEUP7_STATUS_RIGHT),
    (b"MouseUp7StatusDefault", Key::MOUSEUP7_STATUS_DEFAULT),
    (b"MouseUp7ScrollbarUp", Key::MOUSEUP7_SCROLLBAR_UP),
    (b"MouseUp7ScrollbarSlider", Key::MOUSEUP7_SCROLLBAR_SLIDER),
    (b"MouseUp7ScrollbarDown", Key::MOUSEUP7_SCROLLBAR_DOWN),
    (b"MouseUp7Empty", Key::MOUSEUP7_EMPTY),
    (b"MouseUp7Border", Key::MOUSEUP7_BORDER),
    (b"MouseUp7Control0", Key::MOUSEUP7_CONTROL0),
    (b"MouseUp7Control1", Key::MOUSEUP7_CONTROL1),
    (b"MouseUp7Control2", Key::MOUSEUP7_CONTROL2),
    (b"MouseUp7Control3", Key::MOUSEUP7_CONTROL3),
    (b"MouseUp7Control4", Key::MOUSEUP7_CONTROL4),
    (b"MouseUp7Control5", Key::MOUSEUP7_CONTROL5),
    (b"MouseUp7Control6", Key::MOUSEUP7_CONTROL6),
    (b"MouseUp7Control7", Key::MOUSEUP7_CONTROL7),
    (b"MouseUp7Control8", Key::MOUSEUP7_CONTROL8),
    (b"MouseUp7Control9", Key::MOUSEUP7_CONTROL9),
    (b"MouseUp8Pane", Key::MOUSEUP8_PANE),
    (b"MouseUp8Status", Key::MOUSEUP8_STATUS),
    (b"MouseUp8StatusLeft", Key::MOUSEUP8_STATUS_LEFT),
    (b"MouseUp8StatusRight", Key::MOUSEUP8_STATUS_RIGHT),
    (b"MouseUp8StatusDefault", Key::MOUSEUP8_STATUS_DEFAULT),
    (b"MouseUp8ScrollbarUp", Key::MOUSEUP8_SCROLLBAR_UP),
    (b"MouseUp8ScrollbarSlider", Key::MOUSEUP8_SCROLLBAR_SLIDER),
    (b"MouseUp8ScrollbarDown", Key::MOUSEUP8_SCROLLBAR_DOWN),
    (b"MouseUp8Empty", Key::MOUSEUP8_EMPTY),
    (b"MouseUp8Border", Key::MOUSEUP8_BORDER),
    (b"MouseUp8Control0", Key::MOUSEUP8_CONTROL0),
    (b"MouseUp8Control1", Key::MOUSEUP8_CONTROL1),
    (b"MouseUp8Control2", Key::MOUSEUP8_CONTROL2),
    (b"MouseUp8Control3", Key::MOUSEUP8_CONTROL3),
    (b"MouseUp8Control4", Key::MOUSEUP8_CONTROL4),
    (b"MouseUp8Control5", Key::MOUSEUP8_CONTROL5),
    (b"MouseUp8Control6", Key::MOUSEUP8_CONTROL6),
    (b"MouseUp8Control7", Key::MOUSEUP8_CONTROL7),
    (b"MouseUp8Control8", Key::MOUSEUP8_CONTROL8),
    (b"MouseUp8Control9", Key::MOUSEUP8_CONTROL9),
    (b"MouseUp9Pane", Key::MOUSEUP9_PANE),
    (b"MouseUp9Status", Key::MOUSEUP9_STATUS),
    (b"MouseUp9StatusLeft", Key::MOUSEUP9_STATUS_LEFT),
    (b"MouseUp9StatusRight", Key::MOUSEUP9_STATUS_RIGHT),
    (b"MouseUp9StatusDefault", Key::MOUSEUP9_STATUS_DEFAULT),
    (b"MouseUp9ScrollbarUp", Key::MOUSEUP9_SCROLLBAR_UP),
    (b"MouseUp9ScrollbarSlider", Key::MOUSEUP9_SCROLLBAR_SLIDER),
    (b"MouseUp9ScrollbarDown", Key::MOUSEUP9_SCROLLBAR_DOWN),
    (b"MouseUp9Empty", Key::MOUSEUP9_EMPTY),
    (b"MouseUp9Border", Key::MOUSEUP9_BORDER),
    (b"MouseUp9Control0", Key::MOUSEUP9_CONTROL0),
    (b"MouseUp9Control1", Key::MOUSEUP9_CONTROL1),
    (b"MouseUp9Control2", Key::MOUSEUP9_CONTROL2),
    (b"MouseUp9Control3", Key::MOUSEUP9_CONTROL3),
    (b"MouseUp9Control4", Key::MOUSEUP9_CONTROL4),
    (b"MouseUp9Control5", Key::MOUSEUP9_CONTROL5),
    (b"MouseUp9Control6", Key::MOUSEUP9_CONTROL6),
    (b"MouseUp9Control7", Key::MOUSEUP9_CONTROL7),
    (b"MouseUp9Control8", Key::MOUSEUP9_CONTROL8),
    (b"MouseUp9Control9", Key::MOUSEUP9_CONTROL9),
    (b"MouseUp10Pane", Key::MOUSEUP10_PANE),
    (b"MouseUp10Status", Key::MOUSEUP10_STATUS),
    (b"MouseUp10StatusLeft", Key::MOUSEUP10_STATUS_LEFT),
    (b"MouseUp10StatusRight", Key::MOUSEUP10_STATUS_RIGHT),
    (b"MouseUp10StatusDefault", Key::MOUSEUP10_STATUS_DEFAULT),
    (b"MouseUp10ScrollbarUp", Key::MOUSEUP10_SCROLLBAR_UP),
    (b"MouseUp10ScrollbarSlider", Key::MOUSEUP10_SCROLLBAR_SLIDER),
    (b"MouseUp10ScrollbarDown", Key::MOUSEUP10_SCROLLBAR_DOWN),
    (b"MouseUp10Empty", Key::MOUSEUP10_EMPTY),
    (b"MouseUp10Border", Key::MOUSEUP10_BORDER),
    (b"MouseUp10Control0", Key::MOUSEUP10_CONTROL0),
    (b"MouseUp10Control1", Key::MOUSEUP10_CONTROL1),
    (b"MouseUp10Control2", Key::MOUSEUP10_CONTROL2),
    (b"MouseUp10Control3", Key::MOUSEUP10_CONTROL3),
    (b"MouseUp10Control4", Key::MOUSEUP10_CONTROL4),
    (b"MouseUp10Control5", Key::MOUSEUP10_CONTROL5),
    (b"MouseUp10Control6", Key::MOUSEUP10_CONTROL6),
    (b"MouseUp10Control7", Key::MOUSEUP10_CONTROL7),
    (b"MouseUp10Control8", Key::MOUSEUP10_CONTROL8),
    (b"MouseUp10Control9", Key::MOUSEUP10_CONTROL9),
    (b"MouseUp11Pane", Key::MOUSEUP11_PANE),
    (b"MouseUp11Status", Key::MOUSEUP11_STATUS),
    (b"MouseUp11StatusLeft", Key::MOUSEUP11_STATUS_LEFT),
    (b"MouseUp11StatusRight", Key::MOUSEUP11_STATUS_RIGHT),
    (b"MouseUp11StatusDefault", Key::MOUSEUP11_STATUS_DEFAULT),
    (b"MouseUp11ScrollbarUp", Key::MOUSEUP11_SCROLLBAR_UP),
    (b"MouseUp11ScrollbarSlider", Key::MOUSEUP11_SCROLLBAR_SLIDER),
    (b"MouseUp11ScrollbarDown", Key::MOUSEUP11_SCROLLBAR_DOWN),
    (b"MouseUp11Empty", Key::MOUSEUP11_EMPTY),
    (b"MouseUp11Border", Key::MOUSEUP11_BORDER),
    (b"MouseUp11Control0", Key::MOUSEUP11_CONTROL0),
    (b"MouseUp11Control1", Key::MOUSEUP11_CONTROL1),
    (b"MouseUp11Control2", Key::MOUSEUP11_CONTROL2),
    (b"MouseUp11Control3", Key::MOUSEUP11_CONTROL3),
    (b"MouseUp11Control4", Key::MOUSEUP11_CONTROL4),
    (b"MouseUp11Control5", Key::MOUSEUP11_CONTROL5),
    (b"MouseUp11Control6", Key::MOUSEUP11_CONTROL6),
    (b"MouseUp11Control7", Key::MOUSEUP11_CONTROL7),
    (b"MouseUp11Control8", Key::MOUSEUP11_CONTROL8),
    (b"MouseUp11Control9", Key::MOUSEUP11_CONTROL9),
    (b"MouseDrag1Pane", Key::MOUSEDRAG1_PANE),
    (b"MouseDrag1Status", Key::MOUSEDRAG1_STATUS),
    (b"MouseDrag1StatusLeft", Key::MOUSEDRAG1_STATUS_LEFT),
    (b"MouseDrag1StatusRight", Key::MOUSEDRAG1_STATUS_RIGHT),
    (b"MouseDrag1StatusDefault", Key::MOUSEDRAG1_STATUS_DEFAULT),
    (b"MouseDrag1ScrollbarUp", Key::MOUSEDRAG1_SCROLLBAR_UP),
    (
        b"MouseDrag1ScrollbarSlider",
        Key::MOUSEDRAG1_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag1ScrollbarDown", Key::MOUSEDRAG1_SCROLLBAR_DOWN),
    (b"MouseDrag1Empty", Key::MOUSEDRAG1_EMPTY),
    (b"MouseDrag1Border", Key::MOUSEDRAG1_BORDER),
    (b"MouseDrag1Control0", Key::MOUSEDRAG1_CONTROL0),
    (b"MouseDrag1Control1", Key::MOUSEDRAG1_CONTROL1),
    (b"MouseDrag1Control2", Key::MOUSEDRAG1_CONTROL2),
    (b"MouseDrag1Control3", Key::MOUSEDRAG1_CONTROL3),
    (b"MouseDrag1Control4", Key::MOUSEDRAG1_CONTROL4),
    (b"MouseDrag1Control5", Key::MOUSEDRAG1_CONTROL5),
    (b"MouseDrag1Control6", Key::MOUSEDRAG1_CONTROL6),
    (b"MouseDrag1Control7", Key::MOUSEDRAG1_CONTROL7),
    (b"MouseDrag1Control8", Key::MOUSEDRAG1_CONTROL8),
    (b"MouseDrag1Control9", Key::MOUSEDRAG1_CONTROL9),
    (b"MouseDrag2Pane", Key::MOUSEDRAG2_PANE),
    (b"MouseDrag2Status", Key::MOUSEDRAG2_STATUS),
    (b"MouseDrag2StatusLeft", Key::MOUSEDRAG2_STATUS_LEFT),
    (b"MouseDrag2StatusRight", Key::MOUSEDRAG2_STATUS_RIGHT),
    (b"MouseDrag2StatusDefault", Key::MOUSEDRAG2_STATUS_DEFAULT),
    (b"MouseDrag2ScrollbarUp", Key::MOUSEDRAG2_SCROLLBAR_UP),
    (
        b"MouseDrag2ScrollbarSlider",
        Key::MOUSEDRAG2_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag2ScrollbarDown", Key::MOUSEDRAG2_SCROLLBAR_DOWN),
    (b"MouseDrag2Empty", Key::MOUSEDRAG2_EMPTY),
    (b"MouseDrag2Border", Key::MOUSEDRAG2_BORDER),
    (b"MouseDrag2Control0", Key::MOUSEDRAG2_CONTROL0),
    (b"MouseDrag2Control1", Key::MOUSEDRAG2_CONTROL1),
    (b"MouseDrag2Control2", Key::MOUSEDRAG2_CONTROL2),
    (b"MouseDrag2Control3", Key::MOUSEDRAG2_CONTROL3),
    (b"MouseDrag2Control4", Key::MOUSEDRAG2_CONTROL4),
    (b"MouseDrag2Control5", Key::MOUSEDRAG2_CONTROL5),
    (b"MouseDrag2Control6", Key::MOUSEDRAG2_CONTROL6),
    (b"MouseDrag2Control7", Key::MOUSEDRAG2_CONTROL7),
    (b"MouseDrag2Control8", Key::MOUSEDRAG2_CONTROL8),
    (b"MouseDrag2Control9", Key::MOUSEDRAG2_CONTROL9),
    (b"MouseDrag3Pane", Key::MOUSEDRAG3_PANE),
    (b"MouseDrag3Status", Key::MOUSEDRAG3_STATUS),
    (b"MouseDrag3StatusLeft", Key::MOUSEDRAG3_STATUS_LEFT),
    (b"MouseDrag3StatusRight", Key::MOUSEDRAG3_STATUS_RIGHT),
    (b"MouseDrag3StatusDefault", Key::MOUSEDRAG3_STATUS_DEFAULT),
    (b"MouseDrag3ScrollbarUp", Key::MOUSEDRAG3_SCROLLBAR_UP),
    (
        b"MouseDrag3ScrollbarSlider",
        Key::MOUSEDRAG3_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag3ScrollbarDown", Key::MOUSEDRAG3_SCROLLBAR_DOWN),
    (b"MouseDrag3Empty", Key::MOUSEDRAG3_EMPTY),
    (b"MouseDrag3Border", Key::MOUSEDRAG3_BORDER),
    (b"MouseDrag3Control0", Key::MOUSEDRAG3_CONTROL0),
    (b"MouseDrag3Control1", Key::MOUSEDRAG3_CONTROL1),
    (b"MouseDrag3Control2", Key::MOUSEDRAG3_CONTROL2),
    (b"MouseDrag3Control3", Key::MOUSEDRAG3_CONTROL3),
    (b"MouseDrag3Control4", Key::MOUSEDRAG3_CONTROL4),
    (b"MouseDrag3Control5", Key::MOUSEDRAG3_CONTROL5),
    (b"MouseDrag3Control6", Key::MOUSEDRAG3_CONTROL6),
    (b"MouseDrag3Control7", Key::MOUSEDRAG3_CONTROL7),
    (b"MouseDrag3Control8", Key::MOUSEDRAG3_CONTROL8),
    (b"MouseDrag3Control9", Key::MOUSEDRAG3_CONTROL9),
    (b"MouseDrag6Pane", Key::MOUSEDRAG6_PANE),
    (b"MouseDrag6Status", Key::MOUSEDRAG6_STATUS),
    (b"MouseDrag6StatusLeft", Key::MOUSEDRAG6_STATUS_LEFT),
    (b"MouseDrag6StatusRight", Key::MOUSEDRAG6_STATUS_RIGHT),
    (b"MouseDrag6StatusDefault", Key::MOUSEDRAG6_STATUS_DEFAULT),
    (b"MouseDrag6ScrollbarUp", Key::MOUSEDRAG6_SCROLLBAR_UP),
    (
        b"MouseDrag6ScrollbarSlider",
        Key::MOUSEDRAG6_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag6ScrollbarDown", Key::MOUSEDRAG6_SCROLLBAR_DOWN),
    (b"MouseDrag6Empty", Key::MOUSEDRAG6_EMPTY),
    (b"MouseDrag6Border", Key::MOUSEDRAG6_BORDER),
    (b"MouseDrag6Control0", Key::MOUSEDRAG6_CONTROL0),
    (b"MouseDrag6Control1", Key::MOUSEDRAG6_CONTROL1),
    (b"MouseDrag6Control2", Key::MOUSEDRAG6_CONTROL2),
    (b"MouseDrag6Control3", Key::MOUSEDRAG6_CONTROL3),
    (b"MouseDrag6Control4", Key::MOUSEDRAG6_CONTROL4),
    (b"MouseDrag6Control5", Key::MOUSEDRAG6_CONTROL5),
    (b"MouseDrag6Control6", Key::MOUSEDRAG6_CONTROL6),
    (b"MouseDrag6Control7", Key::MOUSEDRAG6_CONTROL7),
    (b"MouseDrag6Control8", Key::MOUSEDRAG6_CONTROL8),
    (b"MouseDrag6Control9", Key::MOUSEDRAG6_CONTROL9),
    (b"MouseDrag7Pane", Key::MOUSEDRAG7_PANE),
    (b"MouseDrag7Status", Key::MOUSEDRAG7_STATUS),
    (b"MouseDrag7StatusLeft", Key::MOUSEDRAG7_STATUS_LEFT),
    (b"MouseDrag7StatusRight", Key::MOUSEDRAG7_STATUS_RIGHT),
    (b"MouseDrag7StatusDefault", Key::MOUSEDRAG7_STATUS_DEFAULT),
    (b"MouseDrag7ScrollbarUp", Key::MOUSEDRAG7_SCROLLBAR_UP),
    (
        b"MouseDrag7ScrollbarSlider",
        Key::MOUSEDRAG7_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag7ScrollbarDown", Key::MOUSEDRAG7_SCROLLBAR_DOWN),
    (b"MouseDrag7Empty", Key::MOUSEDRAG7_EMPTY),
    (b"MouseDrag7Border", Key::MOUSEDRAG7_BORDER),
    (b"MouseDrag7Control0", Key::MOUSEDRAG7_CONTROL0),
    (b"MouseDrag7Control1", Key::MOUSEDRAG7_CONTROL1),
    (b"MouseDrag7Control2", Key::MOUSEDRAG7_CONTROL2),
    (b"MouseDrag7Control3", Key::MOUSEDRAG7_CONTROL3),
    (b"MouseDrag7Control4", Key::MOUSEDRAG7_CONTROL4),
    (b"MouseDrag7Control5", Key::MOUSEDRAG7_CONTROL5),
    (b"MouseDrag7Control6", Key::MOUSEDRAG7_CONTROL6),
    (b"MouseDrag7Control7", Key::MOUSEDRAG7_CONTROL7),
    (b"MouseDrag7Control8", Key::MOUSEDRAG7_CONTROL8),
    (b"MouseDrag7Control9", Key::MOUSEDRAG7_CONTROL9),
    (b"MouseDrag8Pane", Key::MOUSEDRAG8_PANE),
    (b"MouseDrag8Status", Key::MOUSEDRAG8_STATUS),
    (b"MouseDrag8StatusLeft", Key::MOUSEDRAG8_STATUS_LEFT),
    (b"MouseDrag8StatusRight", Key::MOUSEDRAG8_STATUS_RIGHT),
    (b"MouseDrag8StatusDefault", Key::MOUSEDRAG8_STATUS_DEFAULT),
    (b"MouseDrag8ScrollbarUp", Key::MOUSEDRAG8_SCROLLBAR_UP),
    (
        b"MouseDrag8ScrollbarSlider",
        Key::MOUSEDRAG8_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag8ScrollbarDown", Key::MOUSEDRAG8_SCROLLBAR_DOWN),
    (b"MouseDrag8Empty", Key::MOUSEDRAG8_EMPTY),
    (b"MouseDrag8Border", Key::MOUSEDRAG8_BORDER),
    (b"MouseDrag8Control0", Key::MOUSEDRAG8_CONTROL0),
    (b"MouseDrag8Control1", Key::MOUSEDRAG8_CONTROL1),
    (b"MouseDrag8Control2", Key::MOUSEDRAG8_CONTROL2),
    (b"MouseDrag8Control3", Key::MOUSEDRAG8_CONTROL3),
    (b"MouseDrag8Control4", Key::MOUSEDRAG8_CONTROL4),
    (b"MouseDrag8Control5", Key::MOUSEDRAG8_CONTROL5),
    (b"MouseDrag8Control6", Key::MOUSEDRAG8_CONTROL6),
    (b"MouseDrag8Control7", Key::MOUSEDRAG8_CONTROL7),
    (b"MouseDrag8Control8", Key::MOUSEDRAG8_CONTROL8),
    (b"MouseDrag8Control9", Key::MOUSEDRAG8_CONTROL9),
    (b"MouseDrag9Pane", Key::MOUSEDRAG9_PANE),
    (b"MouseDrag9Status", Key::MOUSEDRAG9_STATUS),
    (b"MouseDrag9StatusLeft", Key::MOUSEDRAG9_STATUS_LEFT),
    (b"MouseDrag9StatusRight", Key::MOUSEDRAG9_STATUS_RIGHT),
    (b"MouseDrag9StatusDefault", Key::MOUSEDRAG9_STATUS_DEFAULT),
    (b"MouseDrag9ScrollbarUp", Key::MOUSEDRAG9_SCROLLBAR_UP),
    (
        b"MouseDrag9ScrollbarSlider",
        Key::MOUSEDRAG9_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag9ScrollbarDown", Key::MOUSEDRAG9_SCROLLBAR_DOWN),
    (b"MouseDrag9Empty", Key::MOUSEDRAG9_EMPTY),
    (b"MouseDrag9Border", Key::MOUSEDRAG9_BORDER),
    (b"MouseDrag9Control0", Key::MOUSEDRAG9_CONTROL0),
    (b"MouseDrag9Control1", Key::MOUSEDRAG9_CONTROL1),
    (b"MouseDrag9Control2", Key::MOUSEDRAG9_CONTROL2),
    (b"MouseDrag9Control3", Key::MOUSEDRAG9_CONTROL3),
    (b"MouseDrag9Control4", Key::MOUSEDRAG9_CONTROL4),
    (b"MouseDrag9Control5", Key::MOUSEDRAG9_CONTROL5),
    (b"MouseDrag9Control6", Key::MOUSEDRAG9_CONTROL6),
    (b"MouseDrag9Control7", Key::MOUSEDRAG9_CONTROL7),
    (b"MouseDrag9Control8", Key::MOUSEDRAG9_CONTROL8),
    (b"MouseDrag9Control9", Key::MOUSEDRAG9_CONTROL9),
    (b"MouseDrag10Pane", Key::MOUSEDRAG10_PANE),
    (b"MouseDrag10Status", Key::MOUSEDRAG10_STATUS),
    (b"MouseDrag10StatusLeft", Key::MOUSEDRAG10_STATUS_LEFT),
    (b"MouseDrag10StatusRight", Key::MOUSEDRAG10_STATUS_RIGHT),
    (b"MouseDrag10StatusDefault", Key::MOUSEDRAG10_STATUS_DEFAULT),
    (b"MouseDrag10ScrollbarUp", Key::MOUSEDRAG10_SCROLLBAR_UP),
    (
        b"MouseDrag10ScrollbarSlider",
        Key::MOUSEDRAG10_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag10ScrollbarDown", Key::MOUSEDRAG10_SCROLLBAR_DOWN),
    (b"MouseDrag10Empty", Key::MOUSEDRAG10_EMPTY),
    (b"MouseDrag10Border", Key::MOUSEDRAG10_BORDER),
    (b"MouseDrag10Control0", Key::MOUSEDRAG10_CONTROL0),
    (b"MouseDrag10Control1", Key::MOUSEDRAG10_CONTROL1),
    (b"MouseDrag10Control2", Key::MOUSEDRAG10_CONTROL2),
    (b"MouseDrag10Control3", Key::MOUSEDRAG10_CONTROL3),
    (b"MouseDrag10Control4", Key::MOUSEDRAG10_CONTROL4),
    (b"MouseDrag10Control5", Key::MOUSEDRAG10_CONTROL5),
    (b"MouseDrag10Control6", Key::MOUSEDRAG10_CONTROL6),
    (b"MouseDrag10Control7", Key::MOUSEDRAG10_CONTROL7),
    (b"MouseDrag10Control8", Key::MOUSEDRAG10_CONTROL8),
    (b"MouseDrag10Control9", Key::MOUSEDRAG10_CONTROL9),
    (b"MouseDrag11Pane", Key::MOUSEDRAG11_PANE),
    (b"MouseDrag11Status", Key::MOUSEDRAG11_STATUS),
    (b"MouseDrag11StatusLeft", Key::MOUSEDRAG11_STATUS_LEFT),
    (b"MouseDrag11StatusRight", Key::MOUSEDRAG11_STATUS_RIGHT),
    (b"MouseDrag11StatusDefault", Key::MOUSEDRAG11_STATUS_DEFAULT),
    (b"MouseDrag11ScrollbarUp", Key::MOUSEDRAG11_SCROLLBAR_UP),
    (
        b"MouseDrag11ScrollbarSlider",
        Key::MOUSEDRAG11_SCROLLBAR_SLIDER,
    ),
    (b"MouseDrag11ScrollbarDown", Key::MOUSEDRAG11_SCROLLBAR_DOWN),
    (b"MouseDrag11Empty", Key::MOUSEDRAG11_EMPTY),
    (b"MouseDrag11Border", Key::MOUSEDRAG11_BORDER),
    (b"MouseDrag11Control0", Key::MOUSEDRAG11_CONTROL0),
    (b"MouseDrag11Control1", Key::MOUSEDRAG11_CONTROL1),
    (b"MouseDrag11Control2", Key::MOUSEDRAG11_CONTROL2),
    (b"MouseDrag11Control3", Key::MOUSEDRAG11_CONTROL3),
    (b"MouseDrag11Control4", Key::MOUSEDRAG11_CONTROL4),
    (b"MouseDrag11Control5", Key::MOUSEDRAG11_CONTROL5),
    (b"MouseDrag11Control6", Key::MOUSEDRAG11_CONTROL6),
    (b"MouseDrag11Control7", Key::MOUSEDRAG11_CONTROL7),
    (b"MouseDrag11Control8", Key::MOUSEDRAG11_CONTROL8),
    (b"MouseDrag11Control9", Key::MOUSEDRAG11_CONTROL9),
    (b"MouseDragEnd1Pane", Key::MOUSEDRAGEND1_PANE),
    (b"MouseDragEnd1Status", Key::MOUSEDRAGEND1_STATUS),
    (b"MouseDragEnd1StatusLeft", Key::MOUSEDRAGEND1_STATUS_LEFT),
    (b"MouseDragEnd1StatusRight", Key::MOUSEDRAGEND1_STATUS_RIGHT),
    (
        b"MouseDragEnd1StatusDefault",
        Key::MOUSEDRAGEND1_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd1ScrollbarUp", Key::MOUSEDRAGEND1_SCROLLBAR_UP),
    (
        b"MouseDragEnd1ScrollbarSlider",
        Key::MOUSEDRAGEND1_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd1ScrollbarDown",
        Key::MOUSEDRAGEND1_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd1Empty", Key::MOUSEDRAGEND1_EMPTY),
    (b"MouseDragEnd1Border", Key::MOUSEDRAGEND1_BORDER),
    (b"MouseDragEnd1Control0", Key::MOUSEDRAGEND1_CONTROL0),
    (b"MouseDragEnd1Control1", Key::MOUSEDRAGEND1_CONTROL1),
    (b"MouseDragEnd1Control2", Key::MOUSEDRAGEND1_CONTROL2),
    (b"MouseDragEnd1Control3", Key::MOUSEDRAGEND1_CONTROL3),
    (b"MouseDragEnd1Control4", Key::MOUSEDRAGEND1_CONTROL4),
    (b"MouseDragEnd1Control5", Key::MOUSEDRAGEND1_CONTROL5),
    (b"MouseDragEnd1Control6", Key::MOUSEDRAGEND1_CONTROL6),
    (b"MouseDragEnd1Control7", Key::MOUSEDRAGEND1_CONTROL7),
    (b"MouseDragEnd1Control8", Key::MOUSEDRAGEND1_CONTROL8),
    (b"MouseDragEnd1Control9", Key::MOUSEDRAGEND1_CONTROL9),
    (b"MouseDragEnd2Pane", Key::MOUSEDRAGEND2_PANE),
    (b"MouseDragEnd2Status", Key::MOUSEDRAGEND2_STATUS),
    (b"MouseDragEnd2StatusLeft", Key::MOUSEDRAGEND2_STATUS_LEFT),
    (b"MouseDragEnd2StatusRight", Key::MOUSEDRAGEND2_STATUS_RIGHT),
    (
        b"MouseDragEnd2StatusDefault",
        Key::MOUSEDRAGEND2_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd2ScrollbarUp", Key::MOUSEDRAGEND2_SCROLLBAR_UP),
    (
        b"MouseDragEnd2ScrollbarSlider",
        Key::MOUSEDRAGEND2_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd2ScrollbarDown",
        Key::MOUSEDRAGEND2_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd2Empty", Key::MOUSEDRAGEND2_EMPTY),
    (b"MouseDragEnd2Border", Key::MOUSEDRAGEND2_BORDER),
    (b"MouseDragEnd2Control0", Key::MOUSEDRAGEND2_CONTROL0),
    (b"MouseDragEnd2Control1", Key::MOUSEDRAGEND2_CONTROL1),
    (b"MouseDragEnd2Control2", Key::MOUSEDRAGEND2_CONTROL2),
    (b"MouseDragEnd2Control3", Key::MOUSEDRAGEND2_CONTROL3),
    (b"MouseDragEnd2Control4", Key::MOUSEDRAGEND2_CONTROL4),
    (b"MouseDragEnd2Control5", Key::MOUSEDRAGEND2_CONTROL5),
    (b"MouseDragEnd2Control6", Key::MOUSEDRAGEND2_CONTROL6),
    (b"MouseDragEnd2Control7", Key::MOUSEDRAGEND2_CONTROL7),
    (b"MouseDragEnd2Control8", Key::MOUSEDRAGEND2_CONTROL8),
    (b"MouseDragEnd2Control9", Key::MOUSEDRAGEND2_CONTROL9),
    (b"MouseDragEnd3Pane", Key::MOUSEDRAGEND3_PANE),
    (b"MouseDragEnd3Status", Key::MOUSEDRAGEND3_STATUS),
    (b"MouseDragEnd3StatusLeft", Key::MOUSEDRAGEND3_STATUS_LEFT),
    (b"MouseDragEnd3StatusRight", Key::MOUSEDRAGEND3_STATUS_RIGHT),
    (
        b"MouseDragEnd3StatusDefault",
        Key::MOUSEDRAGEND3_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd3ScrollbarUp", Key::MOUSEDRAGEND3_SCROLLBAR_UP),
    (
        b"MouseDragEnd3ScrollbarSlider",
        Key::MOUSEDRAGEND3_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd3ScrollbarDown",
        Key::MOUSEDRAGEND3_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd3Empty", Key::MOUSEDRAGEND3_EMPTY),
    (b"MouseDragEnd3Border", Key::MOUSEDRAGEND3_BORDER),
    (b"MouseDragEnd3Control0", Key::MOUSEDRAGEND3_CONTROL0),
    (b"MouseDragEnd3Control1", Key::MOUSEDRAGEND3_CONTROL1),
    (b"MouseDragEnd3Control2", Key::MOUSEDRAGEND3_CONTROL2),
    (b"MouseDragEnd3Control3", Key::MOUSEDRAGEND3_CONTROL3),
    (b"MouseDragEnd3Control4", Key::MOUSEDRAGEND3_CONTROL4),
    (b"MouseDragEnd3Control5", Key::MOUSEDRAGEND3_CONTROL5),
    (b"MouseDragEnd3Control6", Key::MOUSEDRAGEND3_CONTROL6),
    (b"MouseDragEnd3Control7", Key::MOUSEDRAGEND3_CONTROL7),
    (b"MouseDragEnd3Control8", Key::MOUSEDRAGEND3_CONTROL8),
    (b"MouseDragEnd3Control9", Key::MOUSEDRAGEND3_CONTROL9),
    (b"MouseDragEnd6Pane", Key::MOUSEDRAGEND6_PANE),
    (b"MouseDragEnd6Status", Key::MOUSEDRAGEND6_STATUS),
    (b"MouseDragEnd6StatusLeft", Key::MOUSEDRAGEND6_STATUS_LEFT),
    (b"MouseDragEnd6StatusRight", Key::MOUSEDRAGEND6_STATUS_RIGHT),
    (
        b"MouseDragEnd6StatusDefault",
        Key::MOUSEDRAGEND6_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd6ScrollbarUp", Key::MOUSEDRAGEND6_SCROLLBAR_UP),
    (
        b"MouseDragEnd6ScrollbarSlider",
        Key::MOUSEDRAGEND6_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd6ScrollbarDown",
        Key::MOUSEDRAGEND6_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd6Empty", Key::MOUSEDRAGEND6_EMPTY),
    (b"MouseDragEnd6Border", Key::MOUSEDRAGEND6_BORDER),
    (b"MouseDragEnd6Control0", Key::MOUSEDRAGEND6_CONTROL0),
    (b"MouseDragEnd6Control1", Key::MOUSEDRAGEND6_CONTROL1),
    (b"MouseDragEnd6Control2", Key::MOUSEDRAGEND6_CONTROL2),
    (b"MouseDragEnd6Control3", Key::MOUSEDRAGEND6_CONTROL3),
    (b"MouseDragEnd6Control4", Key::MOUSEDRAGEND6_CONTROL4),
    (b"MouseDragEnd6Control5", Key::MOUSEDRAGEND6_CONTROL5),
    (b"MouseDragEnd6Control6", Key::MOUSEDRAGEND6_CONTROL6),
    (b"MouseDragEnd6Control7", Key::MOUSEDRAGEND6_CONTROL7),
    (b"MouseDragEnd6Control8", Key::MOUSEDRAGEND6_CONTROL8),
    (b"MouseDragEnd6Control9", Key::MOUSEDRAGEND6_CONTROL9),
    (b"MouseDragEnd7Pane", Key::MOUSEDRAGEND7_PANE),
    (b"MouseDragEnd7Status", Key::MOUSEDRAGEND7_STATUS),
    (b"MouseDragEnd7StatusLeft", Key::MOUSEDRAGEND7_STATUS_LEFT),
    (b"MouseDragEnd7StatusRight", Key::MOUSEDRAGEND7_STATUS_RIGHT),
    (
        b"MouseDragEnd7StatusDefault",
        Key::MOUSEDRAGEND7_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd7ScrollbarUp", Key::MOUSEDRAGEND7_SCROLLBAR_UP),
    (
        b"MouseDragEnd7ScrollbarSlider",
        Key::MOUSEDRAGEND7_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd7ScrollbarDown",
        Key::MOUSEDRAGEND7_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd7Empty", Key::MOUSEDRAGEND7_EMPTY),
    (b"MouseDragEnd7Border", Key::MOUSEDRAGEND7_BORDER),
    (b"MouseDragEnd7Control0", Key::MOUSEDRAGEND7_CONTROL0),
    (b"MouseDragEnd7Control1", Key::MOUSEDRAGEND7_CONTROL1),
    (b"MouseDragEnd7Control2", Key::MOUSEDRAGEND7_CONTROL2),
    (b"MouseDragEnd7Control3", Key::MOUSEDRAGEND7_CONTROL3),
    (b"MouseDragEnd7Control4", Key::MOUSEDRAGEND7_CONTROL4),
    (b"MouseDragEnd7Control5", Key::MOUSEDRAGEND7_CONTROL5),
    (b"MouseDragEnd7Control6", Key::MOUSEDRAGEND7_CONTROL6),
    (b"MouseDragEnd7Control7", Key::MOUSEDRAGEND7_CONTROL7),
    (b"MouseDragEnd7Control8", Key::MOUSEDRAGEND7_CONTROL8),
    (b"MouseDragEnd7Control9", Key::MOUSEDRAGEND7_CONTROL9),
    (b"MouseDragEnd8Pane", Key::MOUSEDRAGEND8_PANE),
    (b"MouseDragEnd8Status", Key::MOUSEDRAGEND8_STATUS),
    (b"MouseDragEnd8StatusLeft", Key::MOUSEDRAGEND8_STATUS_LEFT),
    (b"MouseDragEnd8StatusRight", Key::MOUSEDRAGEND8_STATUS_RIGHT),
    (
        b"MouseDragEnd8StatusDefault",
        Key::MOUSEDRAGEND8_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd8ScrollbarUp", Key::MOUSEDRAGEND8_SCROLLBAR_UP),
    (
        b"MouseDragEnd8ScrollbarSlider",
        Key::MOUSEDRAGEND8_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd8ScrollbarDown",
        Key::MOUSEDRAGEND8_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd8Empty", Key::MOUSEDRAGEND8_EMPTY),
    (b"MouseDragEnd8Border", Key::MOUSEDRAGEND8_BORDER),
    (b"MouseDragEnd8Control0", Key::MOUSEDRAGEND8_CONTROL0),
    (b"MouseDragEnd8Control1", Key::MOUSEDRAGEND8_CONTROL1),
    (b"MouseDragEnd8Control2", Key::MOUSEDRAGEND8_CONTROL2),
    (b"MouseDragEnd8Control3", Key::MOUSEDRAGEND8_CONTROL3),
    (b"MouseDragEnd8Control4", Key::MOUSEDRAGEND8_CONTROL4),
    (b"MouseDragEnd8Control5", Key::MOUSEDRAGEND8_CONTROL5),
    (b"MouseDragEnd8Control6", Key::MOUSEDRAGEND8_CONTROL6),
    (b"MouseDragEnd8Control7", Key::MOUSEDRAGEND8_CONTROL7),
    (b"MouseDragEnd8Control8", Key::MOUSEDRAGEND8_CONTROL8),
    (b"MouseDragEnd8Control9", Key::MOUSEDRAGEND8_CONTROL9),
    (b"MouseDragEnd9Pane", Key::MOUSEDRAGEND9_PANE),
    (b"MouseDragEnd9Status", Key::MOUSEDRAGEND9_STATUS),
    (b"MouseDragEnd9StatusLeft", Key::MOUSEDRAGEND9_STATUS_LEFT),
    (b"MouseDragEnd9StatusRight", Key::MOUSEDRAGEND9_STATUS_RIGHT),
    (
        b"MouseDragEnd9StatusDefault",
        Key::MOUSEDRAGEND9_STATUS_DEFAULT,
    ),
    (b"MouseDragEnd9ScrollbarUp", Key::MOUSEDRAGEND9_SCROLLBAR_UP),
    (
        b"MouseDragEnd9ScrollbarSlider",
        Key::MOUSEDRAGEND9_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd9ScrollbarDown",
        Key::MOUSEDRAGEND9_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd9Empty", Key::MOUSEDRAGEND9_EMPTY),
    (b"MouseDragEnd9Border", Key::MOUSEDRAGEND9_BORDER),
    (b"MouseDragEnd9Control0", Key::MOUSEDRAGEND9_CONTROL0),
    (b"MouseDragEnd9Control1", Key::MOUSEDRAGEND9_CONTROL1),
    (b"MouseDragEnd9Control2", Key::MOUSEDRAGEND9_CONTROL2),
    (b"MouseDragEnd9Control3", Key::MOUSEDRAGEND9_CONTROL3),
    (b"MouseDragEnd9Control4", Key::MOUSEDRAGEND9_CONTROL4),
    (b"MouseDragEnd9Control5", Key::MOUSEDRAGEND9_CONTROL5),
    (b"MouseDragEnd9Control6", Key::MOUSEDRAGEND9_CONTROL6),
    (b"MouseDragEnd9Control7", Key::MOUSEDRAGEND9_CONTROL7),
    (b"MouseDragEnd9Control8", Key::MOUSEDRAGEND9_CONTROL8),
    (b"MouseDragEnd9Control9", Key::MOUSEDRAGEND9_CONTROL9),
    (b"MouseDragEnd10Pane", Key::MOUSEDRAGEND10_PANE),
    (b"MouseDragEnd10Status", Key::MOUSEDRAGEND10_STATUS),
    (b"MouseDragEnd10StatusLeft", Key::MOUSEDRAGEND10_STATUS_LEFT),
    (
        b"MouseDragEnd10StatusRight",
        Key::MOUSEDRAGEND10_STATUS_RIGHT,
    ),
    (
        b"MouseDragEnd10StatusDefault",
        Key::MOUSEDRAGEND10_STATUS_DEFAULT,
    ),
    (
        b"MouseDragEnd10ScrollbarUp",
        Key::MOUSEDRAGEND10_SCROLLBAR_UP,
    ),
    (
        b"MouseDragEnd10ScrollbarSlider",
        Key::MOUSEDRAGEND10_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd10ScrollbarDown",
        Key::MOUSEDRAGEND10_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd10Empty", Key::MOUSEDRAGEND10_EMPTY),
    (b"MouseDragEnd10Border", Key::MOUSEDRAGEND10_BORDER),
    (b"MouseDragEnd10Control0", Key::MOUSEDRAGEND10_CONTROL0),
    (b"MouseDragEnd10Control1", Key::MOUSEDRAGEND10_CONTROL1),
    (b"MouseDragEnd10Control2", Key::MOUSEDRAGEND10_CONTROL2),
    (b"MouseDragEnd10Control3", Key::MOUSEDRAGEND10_CONTROL3),
    (b"MouseDragEnd10Control4", Key::MOUSEDRAGEND10_CONTROL4),
    (b"MouseDragEnd10Control5", Key::MOUSEDRAGEND10_CONTROL5),
    (b"MouseDragEnd10Control6", Key::MOUSEDRAGEND10_CONTROL6),
    (b"MouseDragEnd10Control7", Key::MOUSEDRAGEND10_CONTROL7),
    (b"MouseDragEnd10Control8", Key::MOUSEDRAGEND10_CONTROL8),
    (b"MouseDragEnd10Control9", Key::MOUSEDRAGEND10_CONTROL9),
    (b"MouseDragEnd11Pane", Key::MOUSEDRAGEND11_PANE),
    (b"MouseDragEnd11Status", Key::MOUSEDRAGEND11_STATUS),
    (b"MouseDragEnd11StatusLeft", Key::MOUSEDRAGEND11_STATUS_LEFT),
    (
        b"MouseDragEnd11StatusRight",
        Key::MOUSEDRAGEND11_STATUS_RIGHT,
    ),
    (
        b"MouseDragEnd11StatusDefault",
        Key::MOUSEDRAGEND11_STATUS_DEFAULT,
    ),
    (
        b"MouseDragEnd11ScrollbarUp",
        Key::MOUSEDRAGEND11_SCROLLBAR_UP,
    ),
    (
        b"MouseDragEnd11ScrollbarSlider",
        Key::MOUSEDRAGEND11_SCROLLBAR_SLIDER,
    ),
    (
        b"MouseDragEnd11ScrollbarDown",
        Key::MOUSEDRAGEND11_SCROLLBAR_DOWN,
    ),
    (b"MouseDragEnd11Empty", Key::MOUSEDRAGEND11_EMPTY),
    (b"MouseDragEnd11Border", Key::MOUSEDRAGEND11_BORDER),
    (b"MouseDragEnd11Control0", Key::MOUSEDRAGEND11_CONTROL0),
    (b"MouseDragEnd11Control1", Key::MOUSEDRAGEND11_CONTROL1),
    (b"MouseDragEnd11Control2", Key::MOUSEDRAGEND11_CONTROL2),
    (b"MouseDragEnd11Control3", Key::MOUSEDRAGEND11_CONTROL3),
    (b"MouseDragEnd11Control4", Key::MOUSEDRAGEND11_CONTROL4),
    (b"MouseDragEnd11Control5", Key::MOUSEDRAGEND11_CONTROL5),
    (b"MouseDragEnd11Control6", Key::MOUSEDRAGEND11_CONTROL6),
    (b"MouseDragEnd11Control7", Key::MOUSEDRAGEND11_CONTROL7),
    (b"MouseDragEnd11Control8", Key::MOUSEDRAGEND11_CONTROL8),
    (b"MouseDragEnd11Control9", Key::MOUSEDRAGEND11_CONTROL9),
    (b"WheelUpPane", Key::WHEELUP_PANE),
    (b"WheelUpStatus", Key::WHEELUP_STATUS),
    (b"WheelUpStatusLeft", Key::WHEELUP_STATUS_LEFT),
    (b"WheelUpStatusRight", Key::WHEELUP_STATUS_RIGHT),
    (b"WheelUpStatusDefault", Key::WHEELUP_STATUS_DEFAULT),
    (b"WheelUpScrollbarUp", Key::WHEELUP_SCROLLBAR_UP),
    (b"WheelUpScrollbarSlider", Key::WHEELUP_SCROLLBAR_SLIDER),
    (b"WheelUpScrollbarDown", Key::WHEELUP_SCROLLBAR_DOWN),
    (b"WheelUpEmpty", Key::WHEELUP_EMPTY),
    (b"WheelUpBorder", Key::WHEELUP_BORDER),
    (b"WheelUpControl0", Key::WHEELUP_CONTROL0),
    (b"WheelUpControl1", Key::WHEELUP_CONTROL1),
    (b"WheelUpControl2", Key::WHEELUP_CONTROL2),
    (b"WheelUpControl3", Key::WHEELUP_CONTROL3),
    (b"WheelUpControl4", Key::WHEELUP_CONTROL4),
    (b"WheelUpControl5", Key::WHEELUP_CONTROL5),
    (b"WheelUpControl6", Key::WHEELUP_CONTROL6),
    (b"WheelUpControl7", Key::WHEELUP_CONTROL7),
    (b"WheelUpControl8", Key::WHEELUP_CONTROL8),
    (b"WheelUpControl9", Key::WHEELUP_CONTROL9),
    (b"WheelDownPane", Key::WHEELDOWN_PANE),
    (b"WheelDownStatus", Key::WHEELDOWN_STATUS),
    (b"WheelDownStatusLeft", Key::WHEELDOWN_STATUS_LEFT),
    (b"WheelDownStatusRight", Key::WHEELDOWN_STATUS_RIGHT),
    (b"WheelDownStatusDefault", Key::WHEELDOWN_STATUS_DEFAULT),
    (b"WheelDownScrollbarUp", Key::WHEELDOWN_SCROLLBAR_UP),
    (b"WheelDownScrollbarSlider", Key::WHEELDOWN_SCROLLBAR_SLIDER),
    (b"WheelDownScrollbarDown", Key::WHEELDOWN_SCROLLBAR_DOWN),
    (b"WheelDownEmpty", Key::WHEELDOWN_EMPTY),
    (b"WheelDownBorder", Key::WHEELDOWN_BORDER),
    (b"WheelDownControl0", Key::WHEELDOWN_CONTROL0),
    (b"WheelDownControl1", Key::WHEELDOWN_CONTROL1),
    (b"WheelDownControl2", Key::WHEELDOWN_CONTROL2),
    (b"WheelDownControl3", Key::WHEELDOWN_CONTROL3),
    (b"WheelDownControl4", Key::WHEELDOWN_CONTROL4),
    (b"WheelDownControl5", Key::WHEELDOWN_CONTROL5),
    (b"WheelDownControl6", Key::WHEELDOWN_CONTROL6),
    (b"WheelDownControl7", Key::WHEELDOWN_CONTROL7),
    (b"WheelDownControl8", Key::WHEELDOWN_CONTROL8),
    (b"WheelDownControl9", Key::WHEELDOWN_CONTROL9),
    (b"SecondClick1Pane", Key::SECONDCLICK1_PANE),
    (b"SecondClick1Status", Key::SECONDCLICK1_STATUS),
    (b"SecondClick1StatusLeft", Key::SECONDCLICK1_STATUS_LEFT),
    (b"SecondClick1StatusRight", Key::SECONDCLICK1_STATUS_RIGHT),
    (
        b"SecondClick1StatusDefault",
        Key::SECONDCLICK1_STATUS_DEFAULT,
    ),
    (b"SecondClick1ScrollbarUp", Key::SECONDCLICK1_SCROLLBAR_UP),
    (
        b"SecondClick1ScrollbarSlider",
        Key::SECONDCLICK1_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick1ScrollbarDown",
        Key::SECONDCLICK1_SCROLLBAR_DOWN,
    ),
    (b"SecondClick1Empty", Key::SECONDCLICK1_EMPTY),
    (b"SecondClick1Border", Key::SECONDCLICK1_BORDER),
    (b"SecondClick1Control0", Key::SECONDCLICK1_CONTROL0),
    (b"SecondClick1Control1", Key::SECONDCLICK1_CONTROL1),
    (b"SecondClick1Control2", Key::SECONDCLICK1_CONTROL2),
    (b"SecondClick1Control3", Key::SECONDCLICK1_CONTROL3),
    (b"SecondClick1Control4", Key::SECONDCLICK1_CONTROL4),
    (b"SecondClick1Control5", Key::SECONDCLICK1_CONTROL5),
    (b"SecondClick1Control6", Key::SECONDCLICK1_CONTROL6),
    (b"SecondClick1Control7", Key::SECONDCLICK1_CONTROL7),
    (b"SecondClick1Control8", Key::SECONDCLICK1_CONTROL8),
    (b"SecondClick1Control9", Key::SECONDCLICK1_CONTROL9),
    (b"SecondClick2Pane", Key::SECONDCLICK2_PANE),
    (b"SecondClick2Status", Key::SECONDCLICK2_STATUS),
    (b"SecondClick2StatusLeft", Key::SECONDCLICK2_STATUS_LEFT),
    (b"SecondClick2StatusRight", Key::SECONDCLICK2_STATUS_RIGHT),
    (
        b"SecondClick2StatusDefault",
        Key::SECONDCLICK2_STATUS_DEFAULT,
    ),
    (b"SecondClick2ScrollbarUp", Key::SECONDCLICK2_SCROLLBAR_UP),
    (
        b"SecondClick2ScrollbarSlider",
        Key::SECONDCLICK2_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick2ScrollbarDown",
        Key::SECONDCLICK2_SCROLLBAR_DOWN,
    ),
    (b"SecondClick2Empty", Key::SECONDCLICK2_EMPTY),
    (b"SecondClick2Border", Key::SECONDCLICK2_BORDER),
    (b"SecondClick2Control0", Key::SECONDCLICK2_CONTROL0),
    (b"SecondClick2Control1", Key::SECONDCLICK2_CONTROL1),
    (b"SecondClick2Control2", Key::SECONDCLICK2_CONTROL2),
    (b"SecondClick2Control3", Key::SECONDCLICK2_CONTROL3),
    (b"SecondClick2Control4", Key::SECONDCLICK2_CONTROL4),
    (b"SecondClick2Control5", Key::SECONDCLICK2_CONTROL5),
    (b"SecondClick2Control6", Key::SECONDCLICK2_CONTROL6),
    (b"SecondClick2Control7", Key::SECONDCLICK2_CONTROL7),
    (b"SecondClick2Control8", Key::SECONDCLICK2_CONTROL8),
    (b"SecondClick2Control9", Key::SECONDCLICK2_CONTROL9),
    (b"SecondClick3Pane", Key::SECONDCLICK3_PANE),
    (b"SecondClick3Status", Key::SECONDCLICK3_STATUS),
    (b"SecondClick3StatusLeft", Key::SECONDCLICK3_STATUS_LEFT),
    (b"SecondClick3StatusRight", Key::SECONDCLICK3_STATUS_RIGHT),
    (
        b"SecondClick3StatusDefault",
        Key::SECONDCLICK3_STATUS_DEFAULT,
    ),
    (b"SecondClick3ScrollbarUp", Key::SECONDCLICK3_SCROLLBAR_UP),
    (
        b"SecondClick3ScrollbarSlider",
        Key::SECONDCLICK3_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick3ScrollbarDown",
        Key::SECONDCLICK3_SCROLLBAR_DOWN,
    ),
    (b"SecondClick3Empty", Key::SECONDCLICK3_EMPTY),
    (b"SecondClick3Border", Key::SECONDCLICK3_BORDER),
    (b"SecondClick3Control0", Key::SECONDCLICK3_CONTROL0),
    (b"SecondClick3Control1", Key::SECONDCLICK3_CONTROL1),
    (b"SecondClick3Control2", Key::SECONDCLICK3_CONTROL2),
    (b"SecondClick3Control3", Key::SECONDCLICK3_CONTROL3),
    (b"SecondClick3Control4", Key::SECONDCLICK3_CONTROL4),
    (b"SecondClick3Control5", Key::SECONDCLICK3_CONTROL5),
    (b"SecondClick3Control6", Key::SECONDCLICK3_CONTROL6),
    (b"SecondClick3Control7", Key::SECONDCLICK3_CONTROL7),
    (b"SecondClick3Control8", Key::SECONDCLICK3_CONTROL8),
    (b"SecondClick3Control9", Key::SECONDCLICK3_CONTROL9),
    (b"SecondClick6Pane", Key::SECONDCLICK6_PANE),
    (b"SecondClick6Status", Key::SECONDCLICK6_STATUS),
    (b"SecondClick6StatusLeft", Key::SECONDCLICK6_STATUS_LEFT),
    (b"SecondClick6StatusRight", Key::SECONDCLICK6_STATUS_RIGHT),
    (
        b"SecondClick6StatusDefault",
        Key::SECONDCLICK6_STATUS_DEFAULT,
    ),
    (b"SecondClick6ScrollbarUp", Key::SECONDCLICK6_SCROLLBAR_UP),
    (
        b"SecondClick6ScrollbarSlider",
        Key::SECONDCLICK6_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick6ScrollbarDown",
        Key::SECONDCLICK6_SCROLLBAR_DOWN,
    ),
    (b"SecondClick6Empty", Key::SECONDCLICK6_EMPTY),
    (b"SecondClick6Border", Key::SECONDCLICK6_BORDER),
    (b"SecondClick6Control0", Key::SECONDCLICK6_CONTROL0),
    (b"SecondClick6Control1", Key::SECONDCLICK6_CONTROL1),
    (b"SecondClick6Control2", Key::SECONDCLICK6_CONTROL2),
    (b"SecondClick6Control3", Key::SECONDCLICK6_CONTROL3),
    (b"SecondClick6Control4", Key::SECONDCLICK6_CONTROL4),
    (b"SecondClick6Control5", Key::SECONDCLICK6_CONTROL5),
    (b"SecondClick6Control6", Key::SECONDCLICK6_CONTROL6),
    (b"SecondClick6Control7", Key::SECONDCLICK6_CONTROL7),
    (b"SecondClick6Control8", Key::SECONDCLICK6_CONTROL8),
    (b"SecondClick6Control9", Key::SECONDCLICK6_CONTROL9),
    (b"SecondClick7Pane", Key::SECONDCLICK7_PANE),
    (b"SecondClick7Status", Key::SECONDCLICK7_STATUS),
    (b"SecondClick7StatusLeft", Key::SECONDCLICK7_STATUS_LEFT),
    (b"SecondClick7StatusRight", Key::SECONDCLICK7_STATUS_RIGHT),
    (
        b"SecondClick7StatusDefault",
        Key::SECONDCLICK7_STATUS_DEFAULT,
    ),
    (b"SecondClick7ScrollbarUp", Key::SECONDCLICK7_SCROLLBAR_UP),
    (
        b"SecondClick7ScrollbarSlider",
        Key::SECONDCLICK7_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick7ScrollbarDown",
        Key::SECONDCLICK7_SCROLLBAR_DOWN,
    ),
    (b"SecondClick7Empty", Key::SECONDCLICK7_EMPTY),
    (b"SecondClick7Border", Key::SECONDCLICK7_BORDER),
    (b"SecondClick7Control0", Key::SECONDCLICK7_CONTROL0),
    (b"SecondClick7Control1", Key::SECONDCLICK7_CONTROL1),
    (b"SecondClick7Control2", Key::SECONDCLICK7_CONTROL2),
    (b"SecondClick7Control3", Key::SECONDCLICK7_CONTROL3),
    (b"SecondClick7Control4", Key::SECONDCLICK7_CONTROL4),
    (b"SecondClick7Control5", Key::SECONDCLICK7_CONTROL5),
    (b"SecondClick7Control6", Key::SECONDCLICK7_CONTROL6),
    (b"SecondClick7Control7", Key::SECONDCLICK7_CONTROL7),
    (b"SecondClick7Control8", Key::SECONDCLICK7_CONTROL8),
    (b"SecondClick7Control9", Key::SECONDCLICK7_CONTROL9),
    (b"SecondClick8Pane", Key::SECONDCLICK8_PANE),
    (b"SecondClick8Status", Key::SECONDCLICK8_STATUS),
    (b"SecondClick8StatusLeft", Key::SECONDCLICK8_STATUS_LEFT),
    (b"SecondClick8StatusRight", Key::SECONDCLICK8_STATUS_RIGHT),
    (
        b"SecondClick8StatusDefault",
        Key::SECONDCLICK8_STATUS_DEFAULT,
    ),
    (b"SecondClick8ScrollbarUp", Key::SECONDCLICK8_SCROLLBAR_UP),
    (
        b"SecondClick8ScrollbarSlider",
        Key::SECONDCLICK8_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick8ScrollbarDown",
        Key::SECONDCLICK8_SCROLLBAR_DOWN,
    ),
    (b"SecondClick8Empty", Key::SECONDCLICK8_EMPTY),
    (b"SecondClick8Border", Key::SECONDCLICK8_BORDER),
    (b"SecondClick8Control0", Key::SECONDCLICK8_CONTROL0),
    (b"SecondClick8Control1", Key::SECONDCLICK8_CONTROL1),
    (b"SecondClick8Control2", Key::SECONDCLICK8_CONTROL2),
    (b"SecondClick8Control3", Key::SECONDCLICK8_CONTROL3),
    (b"SecondClick8Control4", Key::SECONDCLICK8_CONTROL4),
    (b"SecondClick8Control5", Key::SECONDCLICK8_CONTROL5),
    (b"SecondClick8Control6", Key::SECONDCLICK8_CONTROL6),
    (b"SecondClick8Control7", Key::SECONDCLICK8_CONTROL7),
    (b"SecondClick8Control8", Key::SECONDCLICK8_CONTROL8),
    (b"SecondClick8Control9", Key::SECONDCLICK8_CONTROL9),
    (b"SecondClick9Pane", Key::SECONDCLICK9_PANE),
    (b"SecondClick9Status", Key::SECONDCLICK9_STATUS),
    (b"SecondClick9StatusLeft", Key::SECONDCLICK9_STATUS_LEFT),
    (b"SecondClick9StatusRight", Key::SECONDCLICK9_STATUS_RIGHT),
    (
        b"SecondClick9StatusDefault",
        Key::SECONDCLICK9_STATUS_DEFAULT,
    ),
    (b"SecondClick9ScrollbarUp", Key::SECONDCLICK9_SCROLLBAR_UP),
    (
        b"SecondClick9ScrollbarSlider",
        Key::SECONDCLICK9_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick9ScrollbarDown",
        Key::SECONDCLICK9_SCROLLBAR_DOWN,
    ),
    (b"SecondClick9Empty", Key::SECONDCLICK9_EMPTY),
    (b"SecondClick9Border", Key::SECONDCLICK9_BORDER),
    (b"SecondClick9Control0", Key::SECONDCLICK9_CONTROL0),
    (b"SecondClick9Control1", Key::SECONDCLICK9_CONTROL1),
    (b"SecondClick9Control2", Key::SECONDCLICK9_CONTROL2),
    (b"SecondClick9Control3", Key::SECONDCLICK9_CONTROL3),
    (b"SecondClick9Control4", Key::SECONDCLICK9_CONTROL4),
    (b"SecondClick9Control5", Key::SECONDCLICK9_CONTROL5),
    (b"SecondClick9Control6", Key::SECONDCLICK9_CONTROL6),
    (b"SecondClick9Control7", Key::SECONDCLICK9_CONTROL7),
    (b"SecondClick9Control8", Key::SECONDCLICK9_CONTROL8),
    (b"SecondClick9Control9", Key::SECONDCLICK9_CONTROL9),
    (b"SecondClick10Pane", Key::SECONDCLICK10_PANE),
    (b"SecondClick10Status", Key::SECONDCLICK10_STATUS),
    (b"SecondClick10StatusLeft", Key::SECONDCLICK10_STATUS_LEFT),
    (b"SecondClick10StatusRight", Key::SECONDCLICK10_STATUS_RIGHT),
    (
        b"SecondClick10StatusDefault",
        Key::SECONDCLICK10_STATUS_DEFAULT,
    ),
    (b"SecondClick10ScrollbarUp", Key::SECONDCLICK10_SCROLLBAR_UP),
    (
        b"SecondClick10ScrollbarSlider",
        Key::SECONDCLICK10_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick10ScrollbarDown",
        Key::SECONDCLICK10_SCROLLBAR_DOWN,
    ),
    (b"SecondClick10Empty", Key::SECONDCLICK10_EMPTY),
    (b"SecondClick10Border", Key::SECONDCLICK10_BORDER),
    (b"SecondClick10Control0", Key::SECONDCLICK10_CONTROL0),
    (b"SecondClick10Control1", Key::SECONDCLICK10_CONTROL1),
    (b"SecondClick10Control2", Key::SECONDCLICK10_CONTROL2),
    (b"SecondClick10Control3", Key::SECONDCLICK10_CONTROL3),
    (b"SecondClick10Control4", Key::SECONDCLICK10_CONTROL4),
    (b"SecondClick10Control5", Key::SECONDCLICK10_CONTROL5),
    (b"SecondClick10Control6", Key::SECONDCLICK10_CONTROL6),
    (b"SecondClick10Control7", Key::SECONDCLICK10_CONTROL7),
    (b"SecondClick10Control8", Key::SECONDCLICK10_CONTROL8),
    (b"SecondClick10Control9", Key::SECONDCLICK10_CONTROL9),
    (b"SecondClick11Pane", Key::SECONDCLICK11_PANE),
    (b"SecondClick11Status", Key::SECONDCLICK11_STATUS),
    (b"SecondClick11StatusLeft", Key::SECONDCLICK11_STATUS_LEFT),
    (b"SecondClick11StatusRight", Key::SECONDCLICK11_STATUS_RIGHT),
    (
        b"SecondClick11StatusDefault",
        Key::SECONDCLICK11_STATUS_DEFAULT,
    ),
    (b"SecondClick11ScrollbarUp", Key::SECONDCLICK11_SCROLLBAR_UP),
    (
        b"SecondClick11ScrollbarSlider",
        Key::SECONDCLICK11_SCROLLBAR_SLIDER,
    ),
    (
        b"SecondClick11ScrollbarDown",
        Key::SECONDCLICK11_SCROLLBAR_DOWN,
    ),
    (b"SecondClick11Empty", Key::SECONDCLICK11_EMPTY),
    (b"SecondClick11Border", Key::SECONDCLICK11_BORDER),
    (b"SecondClick11Control0", Key::SECONDCLICK11_CONTROL0),
    (b"SecondClick11Control1", Key::SECONDCLICK11_CONTROL1),
    (b"SecondClick11Control2", Key::SECONDCLICK11_CONTROL2),
    (b"SecondClick11Control3", Key::SECONDCLICK11_CONTROL3),
    (b"SecondClick11Control4", Key::SECONDCLICK11_CONTROL4),
    (b"SecondClick11Control5", Key::SECONDCLICK11_CONTROL5),
    (b"SecondClick11Control6", Key::SECONDCLICK11_CONTROL6),
    (b"SecondClick11Control7", Key::SECONDCLICK11_CONTROL7),
    (b"SecondClick11Control8", Key::SECONDCLICK11_CONTROL8),
    (b"SecondClick11Control9", Key::SECONDCLICK11_CONTROL9),
    (b"DoubleClick1Pane", Key::DOUBLECLICK1_PANE),
    (b"DoubleClick1Status", Key::DOUBLECLICK1_STATUS),
    (b"DoubleClick1StatusLeft", Key::DOUBLECLICK1_STATUS_LEFT),
    (b"DoubleClick1StatusRight", Key::DOUBLECLICK1_STATUS_RIGHT),
    (
        b"DoubleClick1StatusDefault",
        Key::DOUBLECLICK1_STATUS_DEFAULT,
    ),
    (b"DoubleClick1ScrollbarUp", Key::DOUBLECLICK1_SCROLLBAR_UP),
    (
        b"DoubleClick1ScrollbarSlider",
        Key::DOUBLECLICK1_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick1ScrollbarDown",
        Key::DOUBLECLICK1_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick1Empty", Key::DOUBLECLICK1_EMPTY),
    (b"DoubleClick1Border", Key::DOUBLECLICK1_BORDER),
    (b"DoubleClick1Control0", Key::DOUBLECLICK1_CONTROL0),
    (b"DoubleClick1Control1", Key::DOUBLECLICK1_CONTROL1),
    (b"DoubleClick1Control2", Key::DOUBLECLICK1_CONTROL2),
    (b"DoubleClick1Control3", Key::DOUBLECLICK1_CONTROL3),
    (b"DoubleClick1Control4", Key::DOUBLECLICK1_CONTROL4),
    (b"DoubleClick1Control5", Key::DOUBLECLICK1_CONTROL5),
    (b"DoubleClick1Control6", Key::DOUBLECLICK1_CONTROL6),
    (b"DoubleClick1Control7", Key::DOUBLECLICK1_CONTROL7),
    (b"DoubleClick1Control8", Key::DOUBLECLICK1_CONTROL8),
    (b"DoubleClick1Control9", Key::DOUBLECLICK1_CONTROL9),
    (b"DoubleClick2Pane", Key::DOUBLECLICK2_PANE),
    (b"DoubleClick2Status", Key::DOUBLECLICK2_STATUS),
    (b"DoubleClick2StatusLeft", Key::DOUBLECLICK2_STATUS_LEFT),
    (b"DoubleClick2StatusRight", Key::DOUBLECLICK2_STATUS_RIGHT),
    (
        b"DoubleClick2StatusDefault",
        Key::DOUBLECLICK2_STATUS_DEFAULT,
    ),
    (b"DoubleClick2ScrollbarUp", Key::DOUBLECLICK2_SCROLLBAR_UP),
    (
        b"DoubleClick2ScrollbarSlider",
        Key::DOUBLECLICK2_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick2ScrollbarDown",
        Key::DOUBLECLICK2_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick2Empty", Key::DOUBLECLICK2_EMPTY),
    (b"DoubleClick2Border", Key::DOUBLECLICK2_BORDER),
    (b"DoubleClick2Control0", Key::DOUBLECLICK2_CONTROL0),
    (b"DoubleClick2Control1", Key::DOUBLECLICK2_CONTROL1),
    (b"DoubleClick2Control2", Key::DOUBLECLICK2_CONTROL2),
    (b"DoubleClick2Control3", Key::DOUBLECLICK2_CONTROL3),
    (b"DoubleClick2Control4", Key::DOUBLECLICK2_CONTROL4),
    (b"DoubleClick2Control5", Key::DOUBLECLICK2_CONTROL5),
    (b"DoubleClick2Control6", Key::DOUBLECLICK2_CONTROL6),
    (b"DoubleClick2Control7", Key::DOUBLECLICK2_CONTROL7),
    (b"DoubleClick2Control8", Key::DOUBLECLICK2_CONTROL8),
    (b"DoubleClick2Control9", Key::DOUBLECLICK2_CONTROL9),
    (b"DoubleClick3Pane", Key::DOUBLECLICK3_PANE),
    (b"DoubleClick3Status", Key::DOUBLECLICK3_STATUS),
    (b"DoubleClick3StatusLeft", Key::DOUBLECLICK3_STATUS_LEFT),
    (b"DoubleClick3StatusRight", Key::DOUBLECLICK3_STATUS_RIGHT),
    (
        b"DoubleClick3StatusDefault",
        Key::DOUBLECLICK3_STATUS_DEFAULT,
    ),
    (b"DoubleClick3ScrollbarUp", Key::DOUBLECLICK3_SCROLLBAR_UP),
    (
        b"DoubleClick3ScrollbarSlider",
        Key::DOUBLECLICK3_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick3ScrollbarDown",
        Key::DOUBLECLICK3_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick3Empty", Key::DOUBLECLICK3_EMPTY),
    (b"DoubleClick3Border", Key::DOUBLECLICK3_BORDER),
    (b"DoubleClick3Control0", Key::DOUBLECLICK3_CONTROL0),
    (b"DoubleClick3Control1", Key::DOUBLECLICK3_CONTROL1),
    (b"DoubleClick3Control2", Key::DOUBLECLICK3_CONTROL2),
    (b"DoubleClick3Control3", Key::DOUBLECLICK3_CONTROL3),
    (b"DoubleClick3Control4", Key::DOUBLECLICK3_CONTROL4),
    (b"DoubleClick3Control5", Key::DOUBLECLICK3_CONTROL5),
    (b"DoubleClick3Control6", Key::DOUBLECLICK3_CONTROL6),
    (b"DoubleClick3Control7", Key::DOUBLECLICK3_CONTROL7),
    (b"DoubleClick3Control8", Key::DOUBLECLICK3_CONTROL8),
    (b"DoubleClick3Control9", Key::DOUBLECLICK3_CONTROL9),
    (b"DoubleClick6Pane", Key::DOUBLECLICK6_PANE),
    (b"DoubleClick6Status", Key::DOUBLECLICK6_STATUS),
    (b"DoubleClick6StatusLeft", Key::DOUBLECLICK6_STATUS_LEFT),
    (b"DoubleClick6StatusRight", Key::DOUBLECLICK6_STATUS_RIGHT),
    (
        b"DoubleClick6StatusDefault",
        Key::DOUBLECLICK6_STATUS_DEFAULT,
    ),
    (b"DoubleClick6ScrollbarUp", Key::DOUBLECLICK6_SCROLLBAR_UP),
    (
        b"DoubleClick6ScrollbarSlider",
        Key::DOUBLECLICK6_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick6ScrollbarDown",
        Key::DOUBLECLICK6_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick6Empty", Key::DOUBLECLICK6_EMPTY),
    (b"DoubleClick6Border", Key::DOUBLECLICK6_BORDER),
    (b"DoubleClick6Control0", Key::DOUBLECLICK6_CONTROL0),
    (b"DoubleClick6Control1", Key::DOUBLECLICK6_CONTROL1),
    (b"DoubleClick6Control2", Key::DOUBLECLICK6_CONTROL2),
    (b"DoubleClick6Control3", Key::DOUBLECLICK6_CONTROL3),
    (b"DoubleClick6Control4", Key::DOUBLECLICK6_CONTROL4),
    (b"DoubleClick6Control5", Key::DOUBLECLICK6_CONTROL5),
    (b"DoubleClick6Control6", Key::DOUBLECLICK6_CONTROL6),
    (b"DoubleClick6Control7", Key::DOUBLECLICK6_CONTROL7),
    (b"DoubleClick6Control8", Key::DOUBLECLICK6_CONTROL8),
    (b"DoubleClick6Control9", Key::DOUBLECLICK6_CONTROL9),
    (b"DoubleClick7Pane", Key::DOUBLECLICK7_PANE),
    (b"DoubleClick7Status", Key::DOUBLECLICK7_STATUS),
    (b"DoubleClick7StatusLeft", Key::DOUBLECLICK7_STATUS_LEFT),
    (b"DoubleClick7StatusRight", Key::DOUBLECLICK7_STATUS_RIGHT),
    (
        b"DoubleClick7StatusDefault",
        Key::DOUBLECLICK7_STATUS_DEFAULT,
    ),
    (b"DoubleClick7ScrollbarUp", Key::DOUBLECLICK7_SCROLLBAR_UP),
    (
        b"DoubleClick7ScrollbarSlider",
        Key::DOUBLECLICK7_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick7ScrollbarDown",
        Key::DOUBLECLICK7_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick7Empty", Key::DOUBLECLICK7_EMPTY),
    (b"DoubleClick7Border", Key::DOUBLECLICK7_BORDER),
    (b"DoubleClick7Control0", Key::DOUBLECLICK7_CONTROL0),
    (b"DoubleClick7Control1", Key::DOUBLECLICK7_CONTROL1),
    (b"DoubleClick7Control2", Key::DOUBLECLICK7_CONTROL2),
    (b"DoubleClick7Control3", Key::DOUBLECLICK7_CONTROL3),
    (b"DoubleClick7Control4", Key::DOUBLECLICK7_CONTROL4),
    (b"DoubleClick7Control5", Key::DOUBLECLICK7_CONTROL5),
    (b"DoubleClick7Control6", Key::DOUBLECLICK7_CONTROL6),
    (b"DoubleClick7Control7", Key::DOUBLECLICK7_CONTROL7),
    (b"DoubleClick7Control8", Key::DOUBLECLICK7_CONTROL8),
    (b"DoubleClick7Control9", Key::DOUBLECLICK7_CONTROL9),
    (b"DoubleClick8Pane", Key::DOUBLECLICK8_PANE),
    (b"DoubleClick8Status", Key::DOUBLECLICK8_STATUS),
    (b"DoubleClick8StatusLeft", Key::DOUBLECLICK8_STATUS_LEFT),
    (b"DoubleClick8StatusRight", Key::DOUBLECLICK8_STATUS_RIGHT),
    (
        b"DoubleClick8StatusDefault",
        Key::DOUBLECLICK8_STATUS_DEFAULT,
    ),
    (b"DoubleClick8ScrollbarUp", Key::DOUBLECLICK8_SCROLLBAR_UP),
    (
        b"DoubleClick8ScrollbarSlider",
        Key::DOUBLECLICK8_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick8ScrollbarDown",
        Key::DOUBLECLICK8_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick8Empty", Key::DOUBLECLICK8_EMPTY),
    (b"DoubleClick8Border", Key::DOUBLECLICK8_BORDER),
    (b"DoubleClick8Control0", Key::DOUBLECLICK8_CONTROL0),
    (b"DoubleClick8Control1", Key::DOUBLECLICK8_CONTROL1),
    (b"DoubleClick8Control2", Key::DOUBLECLICK8_CONTROL2),
    (b"DoubleClick8Control3", Key::DOUBLECLICK8_CONTROL3),
    (b"DoubleClick8Control4", Key::DOUBLECLICK8_CONTROL4),
    (b"DoubleClick8Control5", Key::DOUBLECLICK8_CONTROL5),
    (b"DoubleClick8Control6", Key::DOUBLECLICK8_CONTROL6),
    (b"DoubleClick8Control7", Key::DOUBLECLICK8_CONTROL7),
    (b"DoubleClick8Control8", Key::DOUBLECLICK8_CONTROL8),
    (b"DoubleClick8Control9", Key::DOUBLECLICK8_CONTROL9),
    (b"DoubleClick9Pane", Key::DOUBLECLICK9_PANE),
    (b"DoubleClick9Status", Key::DOUBLECLICK9_STATUS),
    (b"DoubleClick9StatusLeft", Key::DOUBLECLICK9_STATUS_LEFT),
    (b"DoubleClick9StatusRight", Key::DOUBLECLICK9_STATUS_RIGHT),
    (
        b"DoubleClick9StatusDefault",
        Key::DOUBLECLICK9_STATUS_DEFAULT,
    ),
    (b"DoubleClick9ScrollbarUp", Key::DOUBLECLICK9_SCROLLBAR_UP),
    (
        b"DoubleClick9ScrollbarSlider",
        Key::DOUBLECLICK9_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick9ScrollbarDown",
        Key::DOUBLECLICK9_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick9Empty", Key::DOUBLECLICK9_EMPTY),
    (b"DoubleClick9Border", Key::DOUBLECLICK9_BORDER),
    (b"DoubleClick9Control0", Key::DOUBLECLICK9_CONTROL0),
    (b"DoubleClick9Control1", Key::DOUBLECLICK9_CONTROL1),
    (b"DoubleClick9Control2", Key::DOUBLECLICK9_CONTROL2),
    (b"DoubleClick9Control3", Key::DOUBLECLICK9_CONTROL3),
    (b"DoubleClick9Control4", Key::DOUBLECLICK9_CONTROL4),
    (b"DoubleClick9Control5", Key::DOUBLECLICK9_CONTROL5),
    (b"DoubleClick9Control6", Key::DOUBLECLICK9_CONTROL6),
    (b"DoubleClick9Control7", Key::DOUBLECLICK9_CONTROL7),
    (b"DoubleClick9Control8", Key::DOUBLECLICK9_CONTROL8),
    (b"DoubleClick9Control9", Key::DOUBLECLICK9_CONTROL9),
    (b"DoubleClick10Pane", Key::DOUBLECLICK10_PANE),
    (b"DoubleClick10Status", Key::DOUBLECLICK10_STATUS),
    (b"DoubleClick10StatusLeft", Key::DOUBLECLICK10_STATUS_LEFT),
    (b"DoubleClick10StatusRight", Key::DOUBLECLICK10_STATUS_RIGHT),
    (
        b"DoubleClick10StatusDefault",
        Key::DOUBLECLICK10_STATUS_DEFAULT,
    ),
    (b"DoubleClick10ScrollbarUp", Key::DOUBLECLICK10_SCROLLBAR_UP),
    (
        b"DoubleClick10ScrollbarSlider",
        Key::DOUBLECLICK10_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick10ScrollbarDown",
        Key::DOUBLECLICK10_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick10Empty", Key::DOUBLECLICK10_EMPTY),
    (b"DoubleClick10Border", Key::DOUBLECLICK10_BORDER),
    (b"DoubleClick10Control0", Key::DOUBLECLICK10_CONTROL0),
    (b"DoubleClick10Control1", Key::DOUBLECLICK10_CONTROL1),
    (b"DoubleClick10Control2", Key::DOUBLECLICK10_CONTROL2),
    (b"DoubleClick10Control3", Key::DOUBLECLICK10_CONTROL3),
    (b"DoubleClick10Control4", Key::DOUBLECLICK10_CONTROL4),
    (b"DoubleClick10Control5", Key::DOUBLECLICK10_CONTROL5),
    (b"DoubleClick10Control6", Key::DOUBLECLICK10_CONTROL6),
    (b"DoubleClick10Control7", Key::DOUBLECLICK10_CONTROL7),
    (b"DoubleClick10Control8", Key::DOUBLECLICK10_CONTROL8),
    (b"DoubleClick10Control9", Key::DOUBLECLICK10_CONTROL9),
    (b"DoubleClick11Pane", Key::DOUBLECLICK11_PANE),
    (b"DoubleClick11Status", Key::DOUBLECLICK11_STATUS),
    (b"DoubleClick11StatusLeft", Key::DOUBLECLICK11_STATUS_LEFT),
    (b"DoubleClick11StatusRight", Key::DOUBLECLICK11_STATUS_RIGHT),
    (
        b"DoubleClick11StatusDefault",
        Key::DOUBLECLICK11_STATUS_DEFAULT,
    ),
    (b"DoubleClick11ScrollbarUp", Key::DOUBLECLICK11_SCROLLBAR_UP),
    (
        b"DoubleClick11ScrollbarSlider",
        Key::DOUBLECLICK11_SCROLLBAR_SLIDER,
    ),
    (
        b"DoubleClick11ScrollbarDown",
        Key::DOUBLECLICK11_SCROLLBAR_DOWN,
    ),
    (b"DoubleClick11Empty", Key::DOUBLECLICK11_EMPTY),
    (b"DoubleClick11Border", Key::DOUBLECLICK11_BORDER),
    (b"DoubleClick11Control0", Key::DOUBLECLICK11_CONTROL0),
    (b"DoubleClick11Control1", Key::DOUBLECLICK11_CONTROL1),
    (b"DoubleClick11Control2", Key::DOUBLECLICK11_CONTROL2),
    (b"DoubleClick11Control3", Key::DOUBLECLICK11_CONTROL3),
    (b"DoubleClick11Control4", Key::DOUBLECLICK11_CONTROL4),
    (b"DoubleClick11Control5", Key::DOUBLECLICK11_CONTROL5),
    (b"DoubleClick11Control6", Key::DOUBLECLICK11_CONTROL6),
    (b"DoubleClick11Control7", Key::DOUBLECLICK11_CONTROL7),
    (b"DoubleClick11Control8", Key::DOUBLECLICK11_CONTROL8),
    (b"DoubleClick11Control9", Key::DOUBLECLICK11_CONTROL9),
    (b"TripleClick1Pane", Key::TRIPLECLICK1_PANE),
    (b"TripleClick1Status", Key::TRIPLECLICK1_STATUS),
    (b"TripleClick1StatusLeft", Key::TRIPLECLICK1_STATUS_LEFT),
    (b"TripleClick1StatusRight", Key::TRIPLECLICK1_STATUS_RIGHT),
    (
        b"TripleClick1StatusDefault",
        Key::TRIPLECLICK1_STATUS_DEFAULT,
    ),
    (b"TripleClick1ScrollbarUp", Key::TRIPLECLICK1_SCROLLBAR_UP),
    (
        b"TripleClick1ScrollbarSlider",
        Key::TRIPLECLICK1_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick1ScrollbarDown",
        Key::TRIPLECLICK1_SCROLLBAR_DOWN,
    ),
    (b"TripleClick1Empty", Key::TRIPLECLICK1_EMPTY),
    (b"TripleClick1Border", Key::TRIPLECLICK1_BORDER),
    (b"TripleClick1Control0", Key::TRIPLECLICK1_CONTROL0),
    (b"TripleClick1Control1", Key::TRIPLECLICK1_CONTROL1),
    (b"TripleClick1Control2", Key::TRIPLECLICK1_CONTROL2),
    (b"TripleClick1Control3", Key::TRIPLECLICK1_CONTROL3),
    (b"TripleClick1Control4", Key::TRIPLECLICK1_CONTROL4),
    (b"TripleClick1Control5", Key::TRIPLECLICK1_CONTROL5),
    (b"TripleClick1Control6", Key::TRIPLECLICK1_CONTROL6),
    (b"TripleClick1Control7", Key::TRIPLECLICK1_CONTROL7),
    (b"TripleClick1Control8", Key::TRIPLECLICK1_CONTROL8),
    (b"TripleClick1Control9", Key::TRIPLECLICK1_CONTROL9),
    (b"TripleClick2Pane", Key::TRIPLECLICK2_PANE),
    (b"TripleClick2Status", Key::TRIPLECLICK2_STATUS),
    (b"TripleClick2StatusLeft", Key::TRIPLECLICK2_STATUS_LEFT),
    (b"TripleClick2StatusRight", Key::TRIPLECLICK2_STATUS_RIGHT),
    (
        b"TripleClick2StatusDefault",
        Key::TRIPLECLICK2_STATUS_DEFAULT,
    ),
    (b"TripleClick2ScrollbarUp", Key::TRIPLECLICK2_SCROLLBAR_UP),
    (
        b"TripleClick2ScrollbarSlider",
        Key::TRIPLECLICK2_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick2ScrollbarDown",
        Key::TRIPLECLICK2_SCROLLBAR_DOWN,
    ),
    (b"TripleClick2Empty", Key::TRIPLECLICK2_EMPTY),
    (b"TripleClick2Border", Key::TRIPLECLICK2_BORDER),
    (b"TripleClick2Control0", Key::TRIPLECLICK2_CONTROL0),
    (b"TripleClick2Control1", Key::TRIPLECLICK2_CONTROL1),
    (b"TripleClick2Control2", Key::TRIPLECLICK2_CONTROL2),
    (b"TripleClick2Control3", Key::TRIPLECLICK2_CONTROL3),
    (b"TripleClick2Control4", Key::TRIPLECLICK2_CONTROL4),
    (b"TripleClick2Control5", Key::TRIPLECLICK2_CONTROL5),
    (b"TripleClick2Control6", Key::TRIPLECLICK2_CONTROL6),
    (b"TripleClick2Control7", Key::TRIPLECLICK2_CONTROL7),
    (b"TripleClick2Control8", Key::TRIPLECLICK2_CONTROL8),
    (b"TripleClick2Control9", Key::TRIPLECLICK2_CONTROL9),
    (b"TripleClick3Pane", Key::TRIPLECLICK3_PANE),
    (b"TripleClick3Status", Key::TRIPLECLICK3_STATUS),
    (b"TripleClick3StatusLeft", Key::TRIPLECLICK3_STATUS_LEFT),
    (b"TripleClick3StatusRight", Key::TRIPLECLICK3_STATUS_RIGHT),
    (
        b"TripleClick3StatusDefault",
        Key::TRIPLECLICK3_STATUS_DEFAULT,
    ),
    (b"TripleClick3ScrollbarUp", Key::TRIPLECLICK3_SCROLLBAR_UP),
    (
        b"TripleClick3ScrollbarSlider",
        Key::TRIPLECLICK3_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick3ScrollbarDown",
        Key::TRIPLECLICK3_SCROLLBAR_DOWN,
    ),
    (b"TripleClick3Empty", Key::TRIPLECLICK3_EMPTY),
    (b"TripleClick3Border", Key::TRIPLECLICK3_BORDER),
    (b"TripleClick3Control0", Key::TRIPLECLICK3_CONTROL0),
    (b"TripleClick3Control1", Key::TRIPLECLICK3_CONTROL1),
    (b"TripleClick3Control2", Key::TRIPLECLICK3_CONTROL2),
    (b"TripleClick3Control3", Key::TRIPLECLICK3_CONTROL3),
    (b"TripleClick3Control4", Key::TRIPLECLICK3_CONTROL4),
    (b"TripleClick3Control5", Key::TRIPLECLICK3_CONTROL5),
    (b"TripleClick3Control6", Key::TRIPLECLICK3_CONTROL6),
    (b"TripleClick3Control7", Key::TRIPLECLICK3_CONTROL7),
    (b"TripleClick3Control8", Key::TRIPLECLICK3_CONTROL8),
    (b"TripleClick3Control9", Key::TRIPLECLICK3_CONTROL9),
    (b"TripleClick6Pane", Key::TRIPLECLICK6_PANE),
    (b"TripleClick6Status", Key::TRIPLECLICK6_STATUS),
    (b"TripleClick6StatusLeft", Key::TRIPLECLICK6_STATUS_LEFT),
    (b"TripleClick6StatusRight", Key::TRIPLECLICK6_STATUS_RIGHT),
    (
        b"TripleClick6StatusDefault",
        Key::TRIPLECLICK6_STATUS_DEFAULT,
    ),
    (b"TripleClick6ScrollbarUp", Key::TRIPLECLICK6_SCROLLBAR_UP),
    (
        b"TripleClick6ScrollbarSlider",
        Key::TRIPLECLICK6_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick6ScrollbarDown",
        Key::TRIPLECLICK6_SCROLLBAR_DOWN,
    ),
    (b"TripleClick6Empty", Key::TRIPLECLICK6_EMPTY),
    (b"TripleClick6Border", Key::TRIPLECLICK6_BORDER),
    (b"TripleClick6Control0", Key::TRIPLECLICK6_CONTROL0),
    (b"TripleClick6Control1", Key::TRIPLECLICK6_CONTROL1),
    (b"TripleClick6Control2", Key::TRIPLECLICK6_CONTROL2),
    (b"TripleClick6Control3", Key::TRIPLECLICK6_CONTROL3),
    (b"TripleClick6Control4", Key::TRIPLECLICK6_CONTROL4),
    (b"TripleClick6Control5", Key::TRIPLECLICK6_CONTROL5),
    (b"TripleClick6Control6", Key::TRIPLECLICK6_CONTROL6),
    (b"TripleClick6Control7", Key::TRIPLECLICK6_CONTROL7),
    (b"TripleClick6Control8", Key::TRIPLECLICK6_CONTROL8),
    (b"TripleClick6Control9", Key::TRIPLECLICK6_CONTROL9),
    (b"TripleClick7Pane", Key::TRIPLECLICK7_PANE),
    (b"TripleClick7Status", Key::TRIPLECLICK7_STATUS),
    (b"TripleClick7StatusLeft", Key::TRIPLECLICK7_STATUS_LEFT),
    (b"TripleClick7StatusRight", Key::TRIPLECLICK7_STATUS_RIGHT),
    (
        b"TripleClick7StatusDefault",
        Key::TRIPLECLICK7_STATUS_DEFAULT,
    ),
    (b"TripleClick7ScrollbarUp", Key::TRIPLECLICK7_SCROLLBAR_UP),
    (
        b"TripleClick7ScrollbarSlider",
        Key::TRIPLECLICK7_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick7ScrollbarDown",
        Key::TRIPLECLICK7_SCROLLBAR_DOWN,
    ),
    (b"TripleClick7Empty", Key::TRIPLECLICK7_EMPTY),
    (b"TripleClick7Border", Key::TRIPLECLICK7_BORDER),
    (b"TripleClick7Control0", Key::TRIPLECLICK7_CONTROL0),
    (b"TripleClick7Control1", Key::TRIPLECLICK7_CONTROL1),
    (b"TripleClick7Control2", Key::TRIPLECLICK7_CONTROL2),
    (b"TripleClick7Control3", Key::TRIPLECLICK7_CONTROL3),
    (b"TripleClick7Control4", Key::TRIPLECLICK7_CONTROL4),
    (b"TripleClick7Control5", Key::TRIPLECLICK7_CONTROL5),
    (b"TripleClick7Control6", Key::TRIPLECLICK7_CONTROL6),
    (b"TripleClick7Control7", Key::TRIPLECLICK7_CONTROL7),
    (b"TripleClick7Control8", Key::TRIPLECLICK7_CONTROL8),
    (b"TripleClick7Control9", Key::TRIPLECLICK7_CONTROL9),
    (b"TripleClick8Pane", Key::TRIPLECLICK8_PANE),
    (b"TripleClick8Status", Key::TRIPLECLICK8_STATUS),
    (b"TripleClick8StatusLeft", Key::TRIPLECLICK8_STATUS_LEFT),
    (b"TripleClick8StatusRight", Key::TRIPLECLICK8_STATUS_RIGHT),
    (
        b"TripleClick8StatusDefault",
        Key::TRIPLECLICK8_STATUS_DEFAULT,
    ),
    (b"TripleClick8ScrollbarUp", Key::TRIPLECLICK8_SCROLLBAR_UP),
    (
        b"TripleClick8ScrollbarSlider",
        Key::TRIPLECLICK8_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick8ScrollbarDown",
        Key::TRIPLECLICK8_SCROLLBAR_DOWN,
    ),
    (b"TripleClick8Empty", Key::TRIPLECLICK8_EMPTY),
    (b"TripleClick8Border", Key::TRIPLECLICK8_BORDER),
    (b"TripleClick8Control0", Key::TRIPLECLICK8_CONTROL0),
    (b"TripleClick8Control1", Key::TRIPLECLICK8_CONTROL1),
    (b"TripleClick8Control2", Key::TRIPLECLICK8_CONTROL2),
    (b"TripleClick8Control3", Key::TRIPLECLICK8_CONTROL3),
    (b"TripleClick8Control4", Key::TRIPLECLICK8_CONTROL4),
    (b"TripleClick8Control5", Key::TRIPLECLICK8_CONTROL5),
    (b"TripleClick8Control6", Key::TRIPLECLICK8_CONTROL6),
    (b"TripleClick8Control7", Key::TRIPLECLICK8_CONTROL7),
    (b"TripleClick8Control8", Key::TRIPLECLICK8_CONTROL8),
    (b"TripleClick8Control9", Key::TRIPLECLICK8_CONTROL9),
    (b"TripleClick9Pane", Key::TRIPLECLICK9_PANE),
    (b"TripleClick9Status", Key::TRIPLECLICK9_STATUS),
    (b"TripleClick9StatusLeft", Key::TRIPLECLICK9_STATUS_LEFT),
    (b"TripleClick9StatusRight", Key::TRIPLECLICK9_STATUS_RIGHT),
    (
        b"TripleClick9StatusDefault",
        Key::TRIPLECLICK9_STATUS_DEFAULT,
    ),
    (b"TripleClick9ScrollbarUp", Key::TRIPLECLICK9_SCROLLBAR_UP),
    (
        b"TripleClick9ScrollbarSlider",
        Key::TRIPLECLICK9_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick9ScrollbarDown",
        Key::TRIPLECLICK9_SCROLLBAR_DOWN,
    ),
    (b"TripleClick9Empty", Key::TRIPLECLICK9_EMPTY),
    (b"TripleClick9Border", Key::TRIPLECLICK9_BORDER),
    (b"TripleClick9Control0", Key::TRIPLECLICK9_CONTROL0),
    (b"TripleClick9Control1", Key::TRIPLECLICK9_CONTROL1),
    (b"TripleClick9Control2", Key::TRIPLECLICK9_CONTROL2),
    (b"TripleClick9Control3", Key::TRIPLECLICK9_CONTROL3),
    (b"TripleClick9Control4", Key::TRIPLECLICK9_CONTROL4),
    (b"TripleClick9Control5", Key::TRIPLECLICK9_CONTROL5),
    (b"TripleClick9Control6", Key::TRIPLECLICK9_CONTROL6),
    (b"TripleClick9Control7", Key::TRIPLECLICK9_CONTROL7),
    (b"TripleClick9Control8", Key::TRIPLECLICK9_CONTROL8),
    (b"TripleClick9Control9", Key::TRIPLECLICK9_CONTROL9),
    (b"TripleClick10Pane", Key::TRIPLECLICK10_PANE),
    (b"TripleClick10Status", Key::TRIPLECLICK10_STATUS),
    (b"TripleClick10StatusLeft", Key::TRIPLECLICK10_STATUS_LEFT),
    (b"TripleClick10StatusRight", Key::TRIPLECLICK10_STATUS_RIGHT),
    (
        b"TripleClick10StatusDefault",
        Key::TRIPLECLICK10_STATUS_DEFAULT,
    ),
    (b"TripleClick10ScrollbarUp", Key::TRIPLECLICK10_SCROLLBAR_UP),
    (
        b"TripleClick10ScrollbarSlider",
        Key::TRIPLECLICK10_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick10ScrollbarDown",
        Key::TRIPLECLICK10_SCROLLBAR_DOWN,
    ),
    (b"TripleClick10Empty", Key::TRIPLECLICK10_EMPTY),
    (b"TripleClick10Border", Key::TRIPLECLICK10_BORDER),
    (b"TripleClick10Control0", Key::TRIPLECLICK10_CONTROL0),
    (b"TripleClick10Control1", Key::TRIPLECLICK10_CONTROL1),
    (b"TripleClick10Control2", Key::TRIPLECLICK10_CONTROL2),
    (b"TripleClick10Control3", Key::TRIPLECLICK10_CONTROL3),
    (b"TripleClick10Control4", Key::TRIPLECLICK10_CONTROL4),
    (b"TripleClick10Control5", Key::TRIPLECLICK10_CONTROL5),
    (b"TripleClick10Control6", Key::TRIPLECLICK10_CONTROL6),
    (b"TripleClick10Control7", Key::TRIPLECLICK10_CONTROL7),
    (b"TripleClick10Control8", Key::TRIPLECLICK10_CONTROL8),
    (b"TripleClick10Control9", Key::TRIPLECLICK10_CONTROL9),
    (b"TripleClick11Pane", Key::TRIPLECLICK11_PANE),
    (b"TripleClick11Status", Key::TRIPLECLICK11_STATUS),
    (b"TripleClick11StatusLeft", Key::TRIPLECLICK11_STATUS_LEFT),
    (b"TripleClick11StatusRight", Key::TRIPLECLICK11_STATUS_RIGHT),
    (
        b"TripleClick11StatusDefault",
        Key::TRIPLECLICK11_STATUS_DEFAULT,
    ),
    (b"TripleClick11ScrollbarUp", Key::TRIPLECLICK11_SCROLLBAR_UP),
    (
        b"TripleClick11ScrollbarSlider",
        Key::TRIPLECLICK11_SCROLLBAR_SLIDER,
    ),
    (
        b"TripleClick11ScrollbarDown",
        Key::TRIPLECLICK11_SCROLLBAR_DOWN,
    ),
    (b"TripleClick11Empty", Key::TRIPLECLICK11_EMPTY),
    (b"TripleClick11Border", Key::TRIPLECLICK11_BORDER),
    (b"TripleClick11Control0", Key::TRIPLECLICK11_CONTROL0),
    (b"TripleClick11Control1", Key::TRIPLECLICK11_CONTROL1),
    (b"TripleClick11Control2", Key::TRIPLECLICK11_CONTROL2),
    (b"TripleClick11Control3", Key::TRIPLECLICK11_CONTROL3),
    (b"TripleClick11Control4", Key::TRIPLECLICK11_CONTROL4),
    (b"TripleClick11Control5", Key::TRIPLECLICK11_CONTROL5),
    (b"TripleClick11Control6", Key::TRIPLECLICK11_CONTROL6),
    (b"TripleClick11Control7", Key::TRIPLECLICK11_CONTROL7),
    (b"TripleClick11Control8", Key::TRIPLECLICK11_CONTROL8),
    (b"TripleClick11Control9", Key::TRIPLECLICK11_CONTROL9),
];

/// Keys printed by a fixed name before [`KEY_NAMES`] is searched. Apart from
/// `None` and `Any`, [`parse_key`] does not accept these names.
static SPECIAL_KEY_NAMES: [(&[u8], Key); 16] = [
    (b"None", Key::NONE),
    (b"Unknown", Key::UNKNOWN),
    (b"Any", Key::ANY),
    (b"FocusIn", Key::FOCUS_IN),
    (b"FocusOut", Key::FOCUS_OUT),
    (b"PasteStart", Key::PASTE_START),
    (b"PasteEnd", Key::PASTE_END),
    (b"ReportDarkTheme", Key::REPORT_DARK_THEME),
    (b"ReportLightTheme", Key::REPORT_LIGHT_THEME),
    (b"Mouse", Key::MOUSE),
    (b"Dragging", Key::DRAGGING),
    (b"MouseMovePane", Key::MOUSEMOVE_PANE),
    (b"MouseMoveStatus", Key::MOUSEMOVE_STATUS),
    (b"MouseMoveStatusLeft", Key::MOUSEMOVE_STATUS_LEFT),
    (b"MouseMoveStatusRight", Key::MOUSEMOVE_STATUS_RIGHT),
    (b"MouseMoveBorder", Key::MOUSEMOVE_BORDER),
];

/// Modifier prefix letters (`C-`, `M-`, `S-`), in the order they print.
const MODIFIER_PREFIXES: [(u8, KeyModifiers); 3] = [
    (b'C', KeyModifiers::CTRL),
    (b'M', KeyModifiers::META),
    (b'S', KeyModifiers::SHIFT),
];

/// Letters for the flags shown in brackets after a key name, in print order.
/// `VI` has no letter but still makes the brackets appear.
const FLAG_LETTERS: [(KeyModifiers, u8); 6] = [
    (KeyModifiers::LITERAL, b'L'),
    (KeyModifiers::KEYPAD, b'K'),
    (KeyModifiers::CURSOR, b'C'),
    (KeyModifiers::IMPLIED_META, b'I'),
    (KeyModifiers::BUILD_MODIFIERS, b'B'),
    (KeyModifiers::SENT, b'S'),
];

/// Parses a key name as `bind-key`, `send-keys` and key options read it
/// (upstream `key_string_lookup_string`); `None` if `name` is not a key.
///
/// Callers take names from C strings, so `name` holds no NUL.
#[must_use]
pub fn parse_key(name: &[u8]) -> Option<Key> {
    // Whole-name forms come before any modifier prefix.
    if name.eq_ignore_ascii_case(b"None") {
        return Some(Key::NONE);
    }
    if name.eq_ignore_ascii_case(b"Any") {
        return Some(Key::ANY);
    }
    if let Some(digits) = name.strip_prefix(b"0x") {
        return parse_code_point(digits);
    }

    // `^x` is `C-x`; in a longer name the caret is one more Ctrl prefix.
    let mut modifiers = KeyModifiers::empty();
    let mut rest = name;
    if let [b'^', character, tail @ ..] = name {
        if tail.is_empty() {
            let lowered = character.to_ascii_lowercase();
            return Some(Key::from(u64::from(lowered)) | KeyModifiers::CTRL);
        }
        modifiers |= KeyModifiers::CTRL;
        rest = &name[1..];
    }
    let (prefix_modifiers, base_name) = split_modifier_prefixes(rest)?;
    modifiers |= prefix_modifiers;

    let &first = base_name.first()?;
    if base_name.len() == 1 && first.is_ascii() {
        // A printable ASCII character is itself; control characters need a name.
        return (first >= 32).then(|| Key::from(u64::from(first)) | modifiers);
    }
    if let Some(character) = open_character(first) {
        let code = finish_character(character, base_name)?;
        return Some(Key::from(u64::from(code)) | modifiers);
    }
    let mut key = find_named_key(base_name)?;
    // A name's implied Meta only survives when Meta is also typed.
    if !modifiers.contains(KeyModifiers::META) {
        key = key.without_modifiers(KeyModifiers::IMPLIED_META);
    }
    Some(key | modifiers)
}

/// Strips `C-`, `M-` and `S-` prefixes in any case, order or number; `None`
/// when a letter before a `-` is not a modifier.
fn split_modifier_prefixes(mut name: &[u8]) -> Option<(KeyModifiers, &[u8])> {
    let mut modifiers = KeyModifiers::empty();
    while let [letter, b'-', rest @ ..] = name {
        let (_, modifier) = MODIFIER_PREFIXES
            .iter()
            .find(|(prefix, _)| prefix.eq_ignore_ascii_case(letter))?;
        modifiers |= *modifier;
        name = rest;
    }
    Some((modifiers, name))
}

/// Looks `name` up in [`KEY_NAMES`], ignoring case, then as `UserN`.
fn find_named_key(name: &[u8]) -> Option<Key> {
    if let Some(&(_, key)) = KEY_NAMES
        .iter()
        .find(|(entry, _)| entry.eq_ignore_ascii_case(name))
    {
        return Some(key);
    }
    let user = scan_c_unsigned(name.strip_prefix(b"User")?, 10)?;
    (user <= KEYC_NUSER).then(|| Key::from(Key::USER.bits() + u64::from(user)))
}

/// The `0x` form: a Unicode code point, or below 32 a control key as it is.
fn parse_code_point(digits: &[u8]) -> Option<Key> {
    let code_point = scan_c_unsigned(digits, 16)?;
    if code_point < 32 {
        return Some(Key::from(u64::from(code_point)));
    }
    let encoded = encode_like_wctomb(code_point)?;
    let code = match *encoded {
        // Unlike a typed ASCII name, the numeric form packs ASCII as a
        // one-column character.
        [byte] => pack_character(&Utf8Char::from_byte(byte))?,
        _ => finish_character(open_character(encoded[0])?, &encoded)?,
    };
    Some(Key::from(u64::from(code)))
}

/// UTF-8 as glibc `wctomb` writes it in tmux's UTF-8 locale, which C used for
/// the `0x` form: surrogates are refused, but unlike `char` values past
/// U+10FFFF still encode (and `f4 90 80 80` then decodes). Forms longer than
/// four bytes are left out: their first byte starts no character here.
fn encode_like_wctomb(code_point: u32) -> Option<Vec<u8>> {
    let continuation = |shift: u32| 0x80 | (code_point >> shift & 0x3f) as u8;
    match code_point {
        0xd800..=0xdfff => None,
        0..=0x7f => Some(vec![code_point as u8]),
        0x80..=0x7ff => Some(vec![0xc0 | (code_point >> 6) as u8, continuation(0)]),
        0x800..=0xffff => Some(vec![
            0xe0 | (code_point >> 12) as u8,
            continuation(6),
            continuation(0),
        ]),
        0x1_0000..=0x1f_ffff => Some(vec![
            0xf0 | (code_point >> 18) as u8,
            continuation(12),
            continuation(6),
            continuation(0),
        ]),
        _ => None,
    }
}

/// Reads a number as C `sscanf` `%u` (`radix` 10) or `%x` (16) did: optional
/// white space and sign, for hex an optional `0x`, then digits up to the first
/// non-digit. As in `strtoul` a `-` negates modulo 2^64 and overflow saturates;
/// the conversion then kept the low 32 bits.
fn scan_c_unsigned(text: &[u8], radix: u32) -> Option<u32> {
    // C `isspace`: space, `\t`, `\n`, `\v`, `\f` and `\r`.
    let start = text
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'..=b'\r'))
        .unwrap_or(text.len());
    let (negative, text) = match &text[start..] {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        text => (false, text),
    };
    // A hex `0x` needs a digit after it: glibc (checked on 2.43) fails `0x` and
    // `0xg` rather than reading the `0`.
    let text = match text {
        [b'0', b'x' | b'X', rest @ ..] if radix == 16 => rest,
        text => text,
    };
    let digit_count = text
        .iter()
        .take_while(|byte| char::from(**byte).is_digit(radix))
        .count();
    if digit_count == 0 {
        return None;
    }
    let magnitude = text[..digit_count].iter().try_fold(0u64, |value, byte| {
        let digit = char::from(*byte).to_digit(radix)?;
        value
            .checked_mul(u64::from(radix))?
            .checked_add(u64::from(digit))
    });
    let value = match magnitude {
        None => u64::MAX,
        Some(magnitude) if negative => magnitude.wrapping_neg(),
        Some(magnitude) => magnitude,
    };
    // Deliberate truncation: C stored the `unsigned long` in an `unsigned int`.
    Some(value as u32)
}

/// Starts a multi-byte UTF-8 character at `first`; `None` if `first` cannot
/// start one.
fn open_character(first: u8) -> Option<Utf8Char> {
    let mut character = Utf8Char::EMPTY;
    // SAFETY: `character` is a live local that the call only writes.
    let state = unsafe { utf8_open(&mut character, first) };
    (state == utf8_state::UTF8_MORE).then_some(character)
}

/// Completes `character`, opened on `bytes[0]`, with the rest of `bytes`, which
/// must be exactly one character, and packs it.
fn finish_character(mut character: Utf8Char, bytes: &[u8]) -> Option<utf8_char> {
    if bytes.len() != character.len() {
        return None;
    }
    let mut state = utf8_state::UTF8_MORE;
    for &byte in &bytes[1..] {
        // SAFETY: `character` is a live local opened by `utf8_open`, and it
        // receives exactly the bytes it expects, so it cannot overflow.
        state = unsafe { utf8_append(&mut character, byte) };
    }
    if state != utf8_state::UTF8_DONE {
        return None;
    }
    pack_character(&character)
}

/// The packed `utf8_char` a Unicode key holds.
fn pack_character(character: &Utf8Char) -> Option<utf8_char> {
    let mut code = 0;
    // SAFETY: both pointers are to live locals.
    let state = unsafe { utf8_from_data(character, &mut code) };
    (state == utf8_state::UTF8_DONE).then_some(code)
}

/// Prints `key` as tmux shows keys (upstream `key_string_lookup_key`); with
/// `with_flags`, any flags follow in brackets.
///
/// The name is bytes because a literal key prints its raw byte. Like the C
/// string it replaces, it never contains NUL.
#[must_use]
pub fn key_to_string(key: Key, with_flags: bool) -> Vec<u8> {
    let mut name = if key.has(KeyModifiers::LITERAL) {
        // A literal key is its low byte; C printed it into a C string, so NUL
        // printed nothing.
        c_string_bytes(&[key.bits().to_le_bytes()[0]]).to_vec()
    } else {
        modified_key_name(key)
    };
    if with_flags && !key.flags().is_empty() {
        name.push(b'[');
        let letters = FLAG_LETTERS.iter().filter(|(flag, _)| key.has(*flag));
        name.extend(letters.map(|&(_, letter)| letter));
        name.push(b']');
    }
    name
}

/// [`key_to_string`] as a C string, for callers that still hand names to C
/// string APIs.
#[must_use]
pub fn key_to_cstring(key: Key, with_flags: bool) -> CString {
    CString::new(key_to_string(key, with_flags)).expect("key names contain no NUL")
}

/// A non-literal key's modifier prefixes and name.
fn modified_key_name(key: Key) -> Vec<u8> {
    let mut name = Vec::new();
    for (letter, modifier) in MODIFIER_PREFIXES {
        if key.has(modifier) {
            name.extend_from_slice(&[letter, b'-']);
        }
    }

    let base = key.base();
    if let Some(&(special, _)) = SPECIAL_KEY_NAMES.iter().find(|&&(_, entry)| entry == base) {
        name.extend_from_slice(special);
    } else if base.is_user() {
        // C printed this into an 8-byte buffer: `User1000` shows as `User100`.
        let user = format!("User{}", base.bits() - Key::USER.bits());
        name.extend(user.bytes().take(7));
    } else if let Some(&(table_name, _)) = KEY_NAMES.iter().find(|(_, entry)| entry.base() == base)
    {
        name.extend_from_slice(table_name);
    } else if base.is_unicode() {
        name.extend_from_slice(c_string_bytes(unicode_character(base).as_bytes()));
    } else if base.bits() > 255 {
        // An invalid key drops the prefixes and shows every bit, flags included.
        return format!("Invalid#{:x}", key.bits()).into_bytes();
    } else {
        match base.bits() {
            33..=126 => name.push(base.bits() as u8),
            127 => name.extend_from_slice(b"C-?"),
            128.. => name.extend(format!("\\{:o}", base.bits()).bytes()),
            // 0 to 32 all have names in `KEY_NAMES`.
            _ => {}
        }
    }
    name
}

/// The character a Unicode key packs.
fn unicode_character(key: Key) -> Utf8Char {
    let mut character = Utf8Char::EMPTY;
    // A Unicode key's type bits are zero, so its value fits the packed form.
    let code = key.bits() as utf8_char;
    // SAFETY: `character` is a live local that the call only writes.
    unsafe { utf8_to_data(code, &mut character) };
    character
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server::tests::message::global_options_guard;
    use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
    use std::sync::MutexGuard;

    /// Takes the process-wide test lock (Unicode keys go through the shared
    /// UTF-8 tables) and selects a UTF-8 `LC_CTYPE`, since Unicode key names
    /// decode through `mbtowc`/`wcwidth`.
    fn key_name_guard() -> MutexGuard<'static, ()> {
        let guard = global_options_guard();
        let chosen = unsafe { setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr()) };
        if chosen.is_null() {
            assert!(
                !unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) }.is_null(),
                "no UTF-8 LC_CTYPE is available, so Unicode keys cannot be decoded",
            );
        }
        guard
    }

    fn parse(name: &str) -> Key {
        parse_key(name.as_bytes()).unwrap_or(Key::UNKNOWN)
    }

    fn print(key: Key, with_flags: bool) -> String {
        String::from_utf8(key_to_string(key, with_flags)).expect("key names are UTF-8")
    }

    #[test]
    fn layout_matches_upstream_tmux_h() {
        assert_eq!(KeyModifiers::META.bits(), 0x00100000000000);
        assert_eq!(KeyModifiers::CTRL.bits(), 0x00200000000000);
        assert_eq!(KeyModifiers::SHIFT.bits(), 0x00400000000000);
        assert_eq!(KeyModifiers::LITERAL.bits(), 0x01000000000000);
        assert_eq!(KeyModifiers::KEYPAD.bits(), 0x02000000000000);
        assert_eq!(KeyModifiers::CURSOR.bits(), 0x04000000000000);
        assert_eq!(KeyModifiers::IMPLIED_META.bits(), 0x08000000000000);
        assert_eq!(KeyModifiers::BUILD_MODIFIERS.bits(), 0x10000000000000);
        assert_eq!(KeyModifiers::VI.bits(), 0x20000000000000);
        assert_eq!(KeyModifiers::SENT.bits(), 0x40000000000000);

        assert_eq!(Key::TYPE_MASK, 0x0000ff00000000);
        assert_eq!(Key::MODIFIERS_MASK, 0x00ff0000000000);
        assert_eq!(Key::FLAGS_MASK, 0xff000000000000);
        assert_eq!(Key::KEY_MASK, 0x0000ffffffffff);

        // KEYC_USER and KEYC_NONE start the user and function ranges; the rest of
        // the function keys follow in enum order.
        assert_eq!(u64::from(Key::USER), 1 << 32);
        assert_eq!(u64::from(Key::NONE), 2 << 32);
        assert_eq!(u64::from(Key::UNKNOWN), (2 << 32) + 1);
        assert_eq!(u64::from(Key::F1), (2 << 32) + 8);
        assert_eq!(u64::from(Key::DOUBLECLICK), (2 << 32) + 51);
        // KEYC_MAKE_MOUSE_KEY(type, button, location).
        let mousedown = (KeyType::MouseDown as u64) << 32;
        assert_eq!(u64::from(Key::MOUSEDOWN1_PANE), mousedown | 1 << 8);
        assert_eq!(u64::from(Key::MOUSEDOWN3_BORDER), mousedown | 3 << 8 | 5);
        assert_eq!(Key::default(), Key::from(0));
    }

    #[test]
    fn modifiers_and_flags_split_and_recombine() {
        let modifiers = KeyModifiers::META | KeyModifiers::CTRL;
        let flags = KeyModifiers::KEYPAD | KeyModifiers::SENT;
        let key = Key::from_char('a') | modifiers | flags;

        assert_eq!(key.base(), Key::from_char('a'));
        assert_eq!(key.modifiers(), modifiers);
        assert_eq!(key.flags(), flags);
        assert_eq!(key.without_flags(), Key::from_char('a') | modifiers);
        assert_eq!(key.base_with_modifiers(), key.without_flags());
        assert_eq!(key.base() | key.modifiers() | key.flags(), key);
        assert_eq!(key.with_base(Key::BTAB).base(), Key::BTAB);
        assert_eq!(key.with_base(Key::BTAB).modifiers(), modifiers);
        assert!(key.has(KeyModifiers::CTRL) && !key.has(KeyModifiers::SHIFT));
        assert_eq!(
            key.without_modifiers(KeyModifiers::META).modifiers(),
            KeyModifiers::CTRL
        );
        assert_eq!(Key::from(u64::from(key)), key);
    }

    #[test]
    fn classifies_like_the_upstream_macros() {
        assert!(Key::MOUSE.is_mouse());
        assert!((Key::MOUSEDOWN1_PANE | KeyModifiers::META).is_mouse());
        assert!(Key::TRIPLECLICK11_CONTROL9.is_mouse());
        assert!(!Key::DRAGGING.is_mouse() && !Key::F1.is_mouse());
        assert!(Key::PASTE_START.is_paste() && (Key::PASTE_END | KeyModifiers::META).is_paste());
        assert!(!Key::F1.is_paste());
        assert!(Key::F1.is_special() && !Key::F1.is_user());
        assert!(Key::USER.is_user());
        assert!(Key::from(0x80).is_unicode() && !Key::from_char('a').is_unicode());
    }

    #[test]
    fn names_round_trip_through_the_key_table() {
        let _guard = key_name_guard();
        let cases: &[(&str, Key, &str, &str)] = &[
            (
                "M-C-a",
                Key::from_char('a') | KeyModifiers::META | KeyModifiers::CTRL,
                "C-M-a",
                "C-M-a",
            ),
            (
                "S-Up",
                Key::UP | KeyModifiers::SHIFT | KeyModifiers::CURSOR,
                "S-Up",
                "S-Up[C]",
            ),
            (
                "MouseDown1Pane",
                Key::MOUSEDOWN1_PANE,
                "MouseDown1Pane",
                "MouseDown1Pane",
            ),
            ("F12", Key::F12, "F12", "F12"),
            (
                "M-F12",
                Key::F12 | KeyModifiers::META | KeyModifiers::IMPLIED_META,
                "M-F12",
                "M-F12[I]",
            ),
            ("KP5", Key::KP_FIVE | KeyModifiers::KEYPAD, "KP5", "KP5[K]"),
            (
                "User7",
                Key::from(u64::from(Key::USER) + 7),
                "User7",
                "User7",
            ),
            ("None", Key::NONE, "None", "None"),
            ("^b", Key::from_char('b') | KeyModifiers::CTRL, "C-b", "C-b"),
        ];
        for &(name, key, printed, printed_with_flags) in cases {
            assert_eq!(parse(name), key, "{name}");
            assert_eq!(print(key, false), printed, "{name}");
            assert_eq!(print(key, true), printed_with_flags, "{name}");
            assert_eq!(
                parse(&print(key, false)).without_flags(),
                key.without_flags(),
                "{name}"
            );
        }
    }

    #[test]
    fn unicode_key_round_trips() {
        let _guard = key_name_guard();
        let key = parse("M-é");
        assert!(key.is_unicode());
        assert_eq!(key.modifiers(), KeyModifiers::META);
        assert_eq!(print(key, false), "M-é");
        assert_eq!(parse(&print(key, false)), key);
    }

    /// Parser cases pinned from the differential run against the C-shaped
    /// implementation, including its `sscanf` and `wctomb` quirks.
    #[test]
    fn parses_like_the_c_implementation() {
        let _guard = key_name_guard();
        let user = |n: u64| Some(Key::from(Key::USER.bits() + n));
        let cases: &[(&[u8], Option<Key>)] = &[
            (b"none", Some(Key::NONE)),
            (b"ANY", Some(Key::ANY)),
            (b"F1", Some(Key::F1)),
            (
                b"m-f1",
                Some(Key::F1 | KeyModifiers::META | KeyModifiers::IMPLIED_META),
            ),
            (b"Up", Some(Key::UP | KeyModifiers::CURSOR)),
            (
                b"s-M-c-a",
                Some(
                    Key::from_char('a')
                        | KeyModifiers::CTRL
                        | KeyModifiers::META
                        | KeyModifiers::SHIFT,
                ),
            ),
            (b"^A", Some(Key::from_char('a') | KeyModifiers::CTRL)),
            (b"^\xff", Some(Key::from(0xff) | KeyModifiers::CTRL)),
            (
                b"^M-x",
                Some(Key::from_char('x') | KeyModifiers::CTRL | KeyModifiers::META),
            ),
            (b"^", Some(Key::from_char('^'))),
            (b"-", Some(Key::from_char('-'))),
            (b"", None),
            (b"C-", None),
            (b"X-a", None),
            (b"--", None),
            (b"\x01", None),
            (b"\xc3", None),
            (b"\x80", None),
            (b"\xed\xa0\x80", None),
            (b"a\xc3\xa9", None),
            (b"Unknown", None),
            (b"0x1b", Some(Key::from(0x1b))),
            // The numeric form packs ASCII as a one-column character.
            (b"0x41", Some(Key::from(0x4100_0041))),
            (b"0x-5", None),
            (b"0x", None),
            (b"0xg", None),
            (b"0x0x41", Some(Key::from(0x4100_0041))),
            (b"0x \t41zz", Some(Key::from(0x4100_0041))),
            (b"0x100000001b", Some(Key::from(0x1b))),
            (b"0xd800", None),
            (b"0x140000", None),
            (b"C-0x41", None),
            (b"User0", user(0)),
            (b"User1000", user(1000)),
            (b"User1001", None),
            (b"user5", None),
            (b"User 5", user(5)),
            (b"User+5x", user(5)),
            (b"User-0", user(0)),
            (b"User-1", None),
            (b"User4294967301", user(5)),
            (b"User-4294967291", user(5)),
            (b"User99999999999999999999", None),
            (b"User0x5", user(0)),
            (b"User", None),
        ];
        for &(name, expected) in cases {
            assert_eq!(parse_key(name), expected, "{:?}", bstr::BStr::new(name));
        }

        let beyond_unicode = parse_key(b"0x110000").expect("glibc encodes past U+10FFFF");
        assert!(beyond_unicode.is_unicode());
        assert_eq!(key_to_string(beyond_unicode, false), b"\xf4\x90\x80\x80");
    }

    /// Printer cases pinned from the differential run, including the C buffer
    /// quirks.
    #[test]
    fn prints_like_the_c_implementation() {
        let _guard = key_name_guard();
        let user = |n: u64| Key::from(Key::USER.bits() + n);
        let cases: &[(Key, &[u8], &[u8])] = &[
            (Key::from(0), b"[NUL]", b"[NUL]"),
            (Key::from_char(' '), b"Space", b"Space"),
            (Key::from(127), b"C-?", b"C-?"),
            (Key::IC | KeyModifiers::IMPLIED_META, b"IC", b"IC[I]"),
            (Key::KP_FIVE | KeyModifiers::KEYPAD, b"KP5", b"KP5[K]"),
            (
                Key::UP
                    | KeyModifiers::CTRL
                    | KeyModifiers::META
                    | KeyModifiers::SHIFT
                    | KeyModifiers::CURSOR,
                b"C-M-S-Up",
                b"C-M-S-Up[C]",
            ),
            (Key::F1 | KeyModifiers::VI, b"F1", b"F1[]"),
            (Key::MOUSEMOVE_PANE, b"MouseMovePane", b"MouseMovePane"),
            (Key::WHEELUP_STATUS, b"WheelUpStatus", b"WheelUpStatus"),
            (
                Key::UNKNOWN | KeyModifiers::META,
                b"M-Unknown",
                b"M-Unknown",
            ),
            (user(7), b"User7", b"User7"),
            // C printed `User%u` into an 8-byte buffer.
            (user(1000), b"User100", b"User100"),
            (
                Key::from_char('a') | KeyModifiers::LITERAL | KeyModifiers::CTRL,
                b"a",
                b"a[L]",
            ),
            (Key::from(0xff) | KeyModifiers::LITERAL, b"\xff", b"\xff[L]"),
            (KeyModifiers::LITERAL.bits().into(), b"", b"[L]"),
            (
                Key::from((2 << 32) + 0x999) | KeyModifiers::CTRL | KeyModifiers::SENT,
                b"Invalid#40200200000999",
                b"Invalid#40200200000999[S]",
            ),
            (Key::from(0x0100_0080), b"\x80", b"\x80"),
            (Key::from(0x0200_0080), b"\x80", b"\x80"),
        ];
        for &(key, printed, printed_with_flags) in cases {
            assert_eq!(
                bstr::BStr::new(&key_to_string(key, false)),
                bstr::BStr::new(printed)
            );
            assert_eq!(
                bstr::BStr::new(&key_to_string(key, true)),
                bstr::BStr::new(printed_with_flags)
            );
        }
    }

    #[test]
    fn mouse_locations_convert_from_their_discriminant() {
        for (index, location) in MouseLocation::ALL.into_iter().enumerate() {
            assert_eq!(location as usize, index);
            assert_eq!(MouseLocation::try_from(index as u32), Ok(location));
        }
        assert_eq!(MouseLocation::try_from(21), Err(21));
        assert_eq!(
            MouseLocation::Control0 as u32 + 9,
            MouseLocation::Control9 as u32
        );
        assert_eq!(KeyType::NoType as u32, 13);
    }

    /// Every table name parses to its entry (implied Meta dropped) and prints
    /// back to a name of the same key, under each modifier prefix.
    #[test]
    fn every_table_name_round_trips() {
        let _guard = key_name_guard();
        for &(name, entry) in &KEY_NAMES {
            for (prefix, modifiers) in [
                (&b""[..], KeyModifiers::empty()),
                (b"c-", KeyModifiers::CTRL),
                (b"M-", KeyModifiers::META),
                (
                    b"C-M-S-",
                    KeyModifiers::CTRL | KeyModifiers::META | KeyModifiers::SHIFT,
                ),
            ] {
                let mut expected = entry | modifiers;
                if !modifiers.contains(KeyModifiers::META) {
                    expected = expected.without_modifiers(KeyModifiers::IMPLIED_META);
                }
                let full = [prefix, name].concat();
                let shown = bstr::BStr::new(&full);
                assert_eq!(parse_key(&full), Some(expected), "{shown:?}");
                assert_eq!(
                    parse_key(&key_to_string(expected, false)),
                    Some(expected),
                    "{shown:?}"
                );
            }
        }
    }
}
