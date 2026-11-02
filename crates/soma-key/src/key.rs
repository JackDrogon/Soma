//! Shared key values, bit layout and ordered name tables from upstream `tmux.h` and `key-string.c`.
use core::ops;

use bstr::BString;
use soma_char::packed_char::CharacterTable;
use soma_char::utf8::diagnostics::TextDiagnostics;
use soma_text::c_string::c_string_bytes;
use soma_text::width::width_table::WidthTable;

use crate::key_names::{modified_key_name, parse_key};

/// The largest `N` a `UserN` key name accepts (upstream `KEYC_NUSER`).
pub const KEYC_NUSER: u32 = 1000;

/// What kind of key a [`Key`] is: bits 32-39 of the encoding (upstream
/// `enum key_code_type`).
///
/// The discriminants are upstream's; the mouse kinds run from `MouseMove` to
/// `TripleClick`, which [`Key::is_mouse`] relies on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum KeyType {
    /// The value identifies a character, rather than a function key or mouse action.
    Unicode = 0,
    /// The value indexes a user-defined terminal key sequence.
    User,
    /// The value identifies a special key or internal input marker.
    Function,
    /// The pointer moved without a button held.
    MouseMove,
    /// A button was pressed, starting a possible click sequence.
    MouseDown,
    /// A previously pressed button was released.
    MouseUp,
    /// The pointer moved while a button was held.
    MouseDrag,
    /// An active drag ended and its release action must be dispatched.
    MouseDragEnd,
    /// The terminal reported a downward wheel step.
    WheelDown,
    /// The terminal reported an upward wheel step.
    WheelUp,
    /// A second press arrived within the click interval, before triple-click classification.
    SecondClick,
    /// The click timeout confirmed two clicks without a third press.
    DoubleClick,
    /// A third press arrived within the click interval.
    TripleClick,
    /// No mouse event recognised yet; never part of a key.
    NoType,
}

bitflags::bitflags! {
    /// Modifier and flag bits carried above the key.
    ///
    /// Upstream calls bits 40-47 modifiers (`META`, `CTRL`, `SHIFT`) and bits
    /// 48-55 flags (the rest). Both are OR-ed into the same key and are often
    /// combined (`META | IMPLIED_META`), so one type holds both;
    /// [`Key::modifiers`] and [`Key::flags`] select each range.
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct KeyModifiers: u64 {
        /// Adds the Meta modifier printed as `M-` (C `KEYC_META`).
        const META = 0x0000_1000_0000_0000;
        /// Adds the Control modifier printed as `C-` (C `KEYC_CTRL`).
        const CTRL = 0x0000_2000_0000_0000;
        /// Adds the Shift modifier printed as `S-` (C `KEYC_SHIFT`).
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

/// Where a mouse event happened: bits 0-7 of a mouse [`Key`] (upstream
/// `enum key_code_mouse_location`), with upstream's discriminants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum MouseLocation {
    /// The pointer hits the content area of a pane.
    Pane = 0,
    /// The pointer hits a target-bearing or user-tagged status range.
    Status,
    /// The pointer hits a status range marked as the left status segment.
    StatusLeft,
    /// The pointer hits a status range marked as the right status segment.
    StatusRight,
    /// The pointer hits a status cell without an explicit range.
    StatusDefault,
    /// The pointer hits a pane border rather than pane content.
    Border,
    /// The pointer hits the scrollbar track above its slider.
    ScrollbarUp,
    /// The pointer hits or is dragging the scrollbar slider.
    ScrollbarSlider,
    /// The pointer hits the scrollbar track below its slider.
    ScrollbarDown,
    /// The pointer hits window space not occupied by a pane.
    Empty,
    /// `Control0` to `Control9` follow the index of a `range=control|N` style.
    Control0,
    /// The pointer hits a styled `range=control|1` region.
    Control1,
    /// The pointer hits a styled `range=control|2` region.
    Control2,
    /// The pointer hits a styled `range=control|3` region.
    Control3,
    /// The pointer hits a styled `range=control|4` region.
    Control4,
    /// The pointer hits a styled `range=control|5` region.
    Control5,
    /// The pointer hits a styled `range=control|6` region.
    Control6,
    /// The pointer hits a styled `range=control|7` region.
    Control7,
    /// The pointer hits a styled `range=control|8` region.
    Control8,
    /// The pointer hits a styled `range=control|9` region.
    Control9,
    /// No status range, pane or border has been hit.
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
        Self::ALL
            .get(value as usize)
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
pub struct C0Control(u32);
impl C0Control {
    /// C `C0_NUL` encodes the null character (0x00).
    pub const C0_NUL: Self = Self(0);
    /// C `C0_SOH` marks the start of a heading (0x01).
    pub const C0_SOH: Self = Self(1);
    /// C `C0_STX` marks the start of text (0x02).
    pub const C0_STX: Self = Self(2);
    /// C `C0_ETX` marks the end of text (0x03).
    pub const C0_ETX: Self = Self(3);
    /// C `C0_EOT` marks the end of transmission (0x04).
    pub const C0_EOT: Self = Self(4);
    /// C `C0_ENQ` encodes an enquiry (0x05).
    pub const C0_ENQ: Self = Self(5);
    /// C `C0_ASC` encodes acknowledgement (ACK, 0x06), retaining upstream's spelling.
    pub const C0_ASC: Self = Self(6);
    /// C `C0_BEL` encodes the bell control character (0x07).
    pub const C0_BEL: Self = Self(7);
    /// C `C0_BS` encodes backspace (0x08), distinct from the special Backspace key.
    pub const C0_BS: Self = Self(8);
    /// C `C0_HT` encodes horizontal tab (0x09), named `Tab` in key bindings.
    pub const C0_HT: Self = Self(9);
    /// C `C0_LF` encodes line feed (0x0a), distinct from the carriage-return Enter key.
    pub const C0_LF: Self = Self(10);
    /// C `C0_VT` encodes vertical tab (0x0b).
    pub const C0_VT: Self = Self(11);
    /// C `C0_FF` encodes form feed (0x0c).
    pub const C0_FF: Self = Self(12);
    /// C `C0_CR` encodes carriage return (0x0d), named `Enter` in key bindings.
    pub const C0_CR: Self = Self(13);
    /// C `C0_SO` encodes shift out to an alternate character set (0x0e).
    pub const C0_SO: Self = Self(14);
    /// C `C0_SI` encodes shift in to the standard character set (0x0f).
    pub const C0_SI: Self = Self(15);
    /// C `C0_DLE` encodes data link escape (0x10).
    pub const C0_DLE: Self = Self(16);
    /// C `C0_DC1` encodes device control one (0x11), conventionally XON.
    pub const C0_DC1: Self = Self(17);
    /// C `C0_DC2` encodes device control two (0x12).
    pub const C0_DC2: Self = Self(18);
    /// C `C0_DC3` encodes device control three (0x13), conventionally XOFF.
    pub const C0_DC3: Self = Self(19);
    /// C `C0_DC4` encodes device control four (0x14).
    pub const C0_DC4: Self = Self(20);
    /// C `C0_NAK` encodes negative acknowledgement (0x15).
    pub const C0_NAK: Self = Self(21);
    /// C `C0_SYN` encodes synchronous idle (0x16).
    pub const C0_SYN: Self = Self(22);
    /// C `C0_ETB` marks the end of a transmission block (0x17).
    pub const C0_ETB: Self = Self(23);
    /// C `C0_CAN` encodes cancellation (0x18).
    pub const C0_CAN: Self = Self(24);
    /// C `C0_EM` marks the end of medium (0x19).
    pub const C0_EM: Self = Self(25);
    /// C `C0_SUB` encodes the substitute control character (0x1a).
    pub const C0_SUB: Self = Self(26);
    /// C `C0_ESC` encodes escape (0x1b), named `Escape` in key bindings.
    pub const C0_ESC: Self = Self(27);
    /// C `C0_FS` encodes the file separator (0x1c).
    pub const C0_FS: Self = Self(28);
    /// C `C0_GS` encodes the group separator (0x1d).
    pub const C0_GS: Self = Self(29);
    /// C `C0_RS` encodes the record separator (0x1e).
    pub const C0_RS: Self = Self(30);
    /// C `C0_US` encodes the unit separator (0x1f).
    pub const C0_US: Self = Self(31);

    /// The key this control character is typed as.
    #[inline]
    #[must_use]
    pub const fn key(self) -> Key {
        Key::from_char(self.0 as u8 as char)
    }
}

/// A key as tmux encodes it: the key itself in the low 40 bits (a value in bits
/// 0-31 and its [`KeyType`] in bits 32-39), modifiers in bits 40-47 and
/// flags in bits 48-55.
///
/// The encoding is upstream's `key_code` bit for bit: key tables are ordered by
/// it, and `0x` key names and `Invalid#` output print it. Every `u64` is a key
/// (unknown bits are carried, as C did), so conversion from `u64` cannot fail.
/// The default is key 0 (`C-@`), which zero-initialised C structures held.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Key(u64);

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

    /// Adds the supplied modifier or flag bits without changing any other key bits.
    #[inline]
    #[must_use]
    pub const fn with_modifiers(self, bits: KeyModifiers) -> Key {
        Key(self.0 | bits.bits())
    }

    /// Clears only the supplied modifier or flag bits, retaining the encoded key identity.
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
            || (key_type >= (KeyType::MouseMove as u64) << 32 && key_type <= (KeyType::TripleClick as u64) << 32)
    }

    /// Upstream `KEYC_IS_PASTE`.
    #[must_use]
    pub const fn is_paste(self) -> bool {
        let base = self.0 & Self::KEY_MASK;
        self.is_special() && (base == Key::PASTE_START.0 || base == Key::PASTE_END.0)
    }

    /// Parses bytes up to their first NUL. Port of `key_string_lookup_string()`.
    ///
    /// Returns `None` for an empty, unrecognised or malformed name, an unsupported numeric
    /// code point, or an exhausted character registry. Unicode decoding uses `widths` and
    /// may log diagnostics and intern a long character in `characters`; keep that table alive
    /// for later printing of the resulting key.
    #[must_use]
    pub fn from_name<D: TextDiagnostics>(
        widths: &WidthTable,
        characters: &CharacterTable<D>,
        name: &[u8],
    ) -> Option<Key> {
        parse_key(widths, characters, c_string_bytes(name))
    }

    /// Prints tmux's byte name with optional flag letters. Port of `key_string_lookup_key()`.
    ///
    /// `characters` must be the table that packed a Unicode key; unpacking emits diagnostics.
    /// Literal keys print only their low byte (nothing for NUL), ignoring modifiers. Other keys
    /// use ordered aliases and `C-`, `M-`, `S-` prefixes; invalid keys instead show all saved bits.
    /// Nonempty flags append brackets even when no flag has a printable letter.
    #[must_use]
    pub fn name<D: TextDiagnostics>(self, characters: &CharacterTable<D>, with_flags: bool) -> BString {
        let mut name = if self.has(KeyModifiers::LITERAL) {
            // C printed the low byte as a C string, so a literal NUL printed nothing.
            BString::from(c_string_bytes(&[self.bits() as u8]))
        } else {
            modified_key_name(characters, self)
        };
        let flags = self.flags();
        if with_flags && !flags.is_empty() {
            name.push(b'[');
            let letters = FLAG_LETTERS
                .iter()
                .filter(|(flag, _)| self.has(*flag));
            name.extend(letters.map(|&(_, letter)| letter));
            name.push(b']');
        }
        name
    }
}

/// Special keys: the keys that are not plain Unicode.
///
/// Mirrors the anonymous "Special key codes" enum in upstream `tmux.h` (without the `KEYC_` prefix) and is the single
/// owner of those values for the whole crate. The values are upstream's, in the same order, because key tables sort
/// by them.
#[allow(
    missing_docs,
    reason = "each constant is the upstream KEYC_* code of the same name; a per-constant comment would repeat it"
)]
impl Key {
    pub const USER: Self = Self(4294967296);
    pub const NONE: Self = Self(8589934592);
    pub const UNKNOWN: Self = Self(8589934593);
    pub const FOCUS_IN: Self = Self(8589934594);
    pub const FOCUS_OUT: Self = Self(8589934595);
    pub const ANY: Self = Self(8589934596);
    pub const PASTE_START: Self = Self(8589934597);
    pub const PASTE_END: Self = Self(8589934598);
    /// Backspace, distinct from the C0 backspace byte.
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
    /// Insert character (the Insert key).
    pub const IC: Self = Self(8589934612);
    /// Delete character (the Delete key).
    pub const DC: Self = Self(8589934613);
    pub const HOME: Self = Self(8589934614);
    pub const END: Self = Self(8589934615);
    /// Next page (PageDown).
    pub const NPAGE: Self = Self(8589934616);
    /// Previous page (PageUp).
    pub const PPAGE: Self = Self(8589934617);
    /// Back tab (Shift-Tab).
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

impl ops::BitOr<KeyModifiers> for Key {
    type Output = Key;

    #[inline]
    fn bitor(self, bits: KeyModifiers) -> Key {
        self.with_modifiers(bits)
    }
}

impl ops::BitOrAssign<KeyModifiers> for Key {
    #[inline]
    fn bitor_assign(&mut self, bits: KeyModifiers) {
        *self = self.with_modifiers(bits);
    }
}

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

#[cfg(test)]
mod tests {
    use bstr::{BStr, BString};
    use soma_char::packed_char::PackedUtf8Char;

    use super::{C0Control, Key, KeyModifiers, KeyType, MouseLocation, TextDiagnostics, WidthTable};
    use crate::key_names::KEY_NAMES;

    type CharacterTable = super::CharacterTable<RejectDiagnostics>;
    struct RejectDiagnostics;
    impl TextDiagnostics for RejectDiagnostics {
        fn log_registry(_: &[u8], _: u32, _: bool) {}
        fn log_packed(_: &[u8], _: u8, _: PackedUtf8Char) {}
        fn log_unpacked(_: PackedUtf8Char, _: &[u8], _: u8) {}
        fn reject_width(_: u8) -> ! {
            panic!("unexpected width rejection")
        }
        fn log_character(_: &[u8], _: u32) {}
        fn log_cached_width(_: u32, _: u8) {}
        fn character_overflow() -> ! {
            panic!("unexpected character overflow")
        }
        fn zero_size() -> ! {
            panic!("key names must not sanitize text")
        }
    }

    /// Given C0 characters, when turned into keys, then every control byte keeps its key code.
    #[test]
    fn control_characters_map_to_their_terminal_bytes() {
        let controls = [
            C0Control::C0_NUL,
            C0Control::C0_SOH,
            C0Control::C0_STX,
            C0Control::C0_ETX,
            C0Control::C0_EOT,
            C0Control::C0_ENQ,
            C0Control::C0_ASC,
            C0Control::C0_BEL,
            C0Control::C0_BS,
            C0Control::C0_HT,
            C0Control::C0_LF,
            C0Control::C0_VT,
            C0Control::C0_FF,
            C0Control::C0_CR,
            C0Control::C0_SO,
            C0Control::C0_SI,
            C0Control::C0_DLE,
            C0Control::C0_DC1,
            C0Control::C0_DC2,
            C0Control::C0_DC3,
            C0Control::C0_DC4,
            C0Control::C0_NAK,
            C0Control::C0_SYN,
            C0Control::C0_ETB,
            C0Control::C0_CAN,
            C0Control::C0_EM,
            C0Control::C0_SUB,
            C0Control::C0_ESC,
            C0Control::C0_FS,
            C0Control::C0_GS,
            C0Control::C0_RS,
            C0Control::C0_US,
        ];
        for (byte, control) in controls
            .into_iter()
            .enumerate()
        {
            assert_eq!(u64::from(control.key()), byte as u64);
        }
    }

    #[test]
    fn mouse_locations_convert_from_their_discriminant() {
        for (index, location) in MouseLocation::ALL
            .into_iter()
            .enumerate()
        {
            assert_eq!(location as usize, index);
            assert_eq!(MouseLocation::try_from(index as u32), Ok(location));
        }
        assert_eq!(MouseLocation::try_from(21), Err(21));
        assert_eq!(MouseLocation::Control0 as u32 + 9, MouseLocation::Control9 as u32);
        assert_eq!(KeyType::NoType as u32, 13);
    }

    #[derive(Default)]
    struct KeyNameFixture {
        widths: WidthTable,
        characters: CharacterTable,
    }

    /// Owns independent UTF-8 state for Unicode key names.
    fn key_name_guard() -> KeyNameFixture {
        KeyNameFixture::default()
    }

    impl KeyNameFixture {
        fn parse(&self, name: &str) -> Key {
            Key::from_name(&self.widths, &self.characters, name.as_bytes()).unwrap_or(Key::UNKNOWN)
        }
    }

    fn print(characters: &CharacterTable, key: Key, with_flags: bool) -> String {
        String::from_utf8(Vec::from(key.name(characters, with_flags))).expect("key names are UTF-8")
    }

    #[test]
    fn names_round_trip_through_the_key_table() {
        let fixture = key_name_guard();
        let cases: &[(&str, Key, &str, &str)] = &[
            ("M-C-a", Key::from_char('a') | KeyModifiers::META | KeyModifiers::CTRL, "C-M-a", "C-M-a"),
            ("S-Up", Key::UP | KeyModifiers::SHIFT | KeyModifiers::CURSOR, "S-Up", "S-Up[C]"),
            ("MouseDown1Pane", Key::MOUSEDOWN1_PANE, "MouseDown1Pane", "MouseDown1Pane"),
            ("F12", Key::F12, "F12", "F12"),
            ("M-F12", Key::F12 | KeyModifiers::META | KeyModifiers::IMPLIED_META, "M-F12", "M-F12[I]"),
            ("KP5", Key::KP_FIVE | KeyModifiers::KEYPAD, "KP5", "KP5[K]"),
            ("User7", Key::from(u64::from(Key::USER) + 7), "User7", "User7"),
            ("None", Key::NONE, "None", "None"),
            ("^b", Key::from_char('b') | KeyModifiers::CTRL, "C-b", "C-b"),
        ];
        for &(name, key, printed, printed_with_flags) in cases {
            assert_eq!(fixture.parse(name), key, "{name}");
            assert_eq!(print(&fixture.characters, key, false), printed, "{name}");
            assert_eq!(print(&fixture.characters, key, true), printed_with_flags, "{name}");
            assert_eq!(
                fixture
                    .parse(&print(&fixture.characters, key, false))
                    .without_flags(),
                key.without_flags(),
                "{name}"
            );
        }
    }

    #[test]
    fn unicode_key_round_trips() {
        let fixture = key_name_guard();
        let key = fixture.parse("M-é");
        assert!(key.is_unicode());
        assert_eq!(key.modifiers(), KeyModifiers::META);
        assert_eq!(print(&fixture.characters, key, false), "M-é");
        assert_eq!(fixture.parse(&print(&fixture.characters, key, false)), key);
    }

    #[test]
    fn four_byte_unicode_key_round_trips() {
        let fixture = key_name_guard();
        let key = fixture.parse("M-😀");
        assert!(key.is_unicode());
        assert_eq!(key.modifiers(), KeyModifiers::META);
        assert_eq!(print(&fixture.characters, key, false), "M-😀");
        assert_eq!(fixture.parse(&print(&fixture.characters, key, false)), key);
    }

    /// Parser cases pinned from the differential run against the C-shaped
    /// implementation, including its `sscanf` and `wctomb` quirks.
    #[test]
    fn parses_like_the_c_implementation() {
        let fixture = key_name_guard();
        let user = |n: u64| Some(Key::from(Key::USER.bits() + n));
        let cases: &[(&[u8], Option<Key>)] = &[
            (b"none", Some(Key::NONE)),
            (b"ANY", Some(Key::ANY)),
            (b"F1", Some(Key::F1)),
            (b"m-f1", Some(Key::F1 | KeyModifiers::META | KeyModifiers::IMPLIED_META)),
            (b"Up", Some(Key::UP | KeyModifiers::CURSOR)),
            (
                b"s-M-c-a",
                Some(Key::from_char('a') | KeyModifiers::CTRL | KeyModifiers::META | KeyModifiers::SHIFT),
            ),
            (b"^A", Some(Key::from_char('a') | KeyModifiers::CTRL)),
            (b"^\xff", Some(Key::from(0xff) | KeyModifiers::CTRL)),
            (b"^M-x", Some(Key::from_char('x') | KeyModifiers::CTRL | KeyModifiers::META)),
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
            assert_eq!(
                Key::from_name(&fixture.widths, &fixture.characters, name),
                expected,
                "{:?}",
                BStr::new(name)
            );
        }

        let beyond_unicode = Key::from_name(&fixture.widths, &fixture.characters, b"0x110000")
            .expect("glibc encodes past U+10FFFF");
        assert!(beyond_unicode.is_unicode());
        assert_eq!(beyond_unicode.name(&fixture.characters, false), b"\xf4\x90\x80\x80");
    }

    #[test]
    fn byte_name_methods_cover_c_string_boundaries() {
        let widths = WidthTable::default();
        let characters = CharacterTable::default();
        assert_eq!(Key::from_name(&widths, &characters, b""), None);
        assert_eq!(Key::from_name(&widths, &characters, b"missing-key"), None);
        assert_eq!(Key::from_name(&widths, &characters, b"F1\0ignored"), Some(Key::F1));
        assert_eq!(Key::from_name(&widths, &characters, b"^\xff"), Some(Key::from(0xff) | KeyModifiers::CTRL));
        assert_eq!(Key::from_name(&widths, &characters, b"\0F1"), None);
        assert_eq!(Key::from_name(&widths, &characters, b"0x41\0ff"), Some(Key::from(0x4100_0041)));

        let literal = Key::from(0xff) | KeyModifiers::LITERAL;
        assert_eq!(literal.name(&characters, false), BString::from(b"\xff"));
        assert_eq!(Key::from(KeyModifiers::LITERAL.bits()).name(&characters, false), BString::default());
        assert_eq!(Key::from(0x4200_0061).name(&characters, false), b"a");
    }

    /// The numeric forms share C whitespace classification, including the vertical tab.
    #[test]
    fn numeric_names_accept_each_c_whitespace_byte() {
        let fixture = key_name_guard();
        for space in [b' ', b'\t', b'\n', 0x0b, 0x0c, b'\r'] {
            let hex = [b'0', b'x', space, b'4', b'1'];
            assert_eq!(Key::from_name(&fixture.widths, &fixture.characters, &hex), Some(Key::from(0x4100_0041)));
            let user = [b'U', b's', b'e', b'r', space, b'5'];
            assert_eq!(
                Key::from_name(&fixture.widths, &fixture.characters, &user),
                Some(Key::from(Key::USER.bits() + 5))
            );
        }
    }

    /// Printer cases pinned from the differential run, including the C buffer
    /// quirks.
    #[test]
    fn prints_like_the_c_implementation() {
        let fixture = key_name_guard();
        let user = |n: u64| Key::from(Key::USER.bits() + n);
        let cases: &[(Key, &[u8], &[u8])] = &[
            (Key::from(0), b"[NUL]", b"[NUL]"),
            (Key::from_char(' '), b"Space", b"Space"),
            (Key::from(127), b"C-?", b"C-?"),
            (Key::IC | KeyModifiers::IMPLIED_META, b"IC", b"IC[I]"),
            (Key::KP_FIVE | KeyModifiers::KEYPAD, b"KP5", b"KP5[K]"),
            (
                Key::UP | KeyModifiers::CTRL | KeyModifiers::META | KeyModifiers::SHIFT | KeyModifiers::CURSOR,
                b"C-M-S-Up",
                b"C-M-S-Up[C]",
            ),
            (Key::F1 | KeyModifiers::VI, b"F1", b"F1[]"),
            (Key::MOUSEMOVE_PANE, b"MouseMovePane", b"MouseMovePane"),
            (Key::WHEELUP_STATUS, b"WheelUpStatus", b"WheelUpStatus"),
            (Key::UNKNOWN | KeyModifiers::META, b"M-Unknown", b"M-Unknown"),
            (user(7), b"User7", b"User7"),
            // C printed `User%u` into an 8-byte buffer.
            (user(1000), b"User100", b"User100"),
            (Key::from_char('a') | KeyModifiers::LITERAL | KeyModifiers::CTRL, b"a", b"a[L]"),
            (Key::from(0xff) | KeyModifiers::LITERAL, b"\xff", b"\xff[L]"),
            (
                KeyModifiers::LITERAL
                    .bits()
                    .into(),
                b"",
                b"[L]",
            ),
            (
                Key::from((2 << 32) + 0x999) | KeyModifiers::CTRL | KeyModifiers::SENT,
                b"Invalid#40200200000999",
                b"Invalid#40200200000999[S]",
            ),
            (Key::from(0x0100_0080), b"\x80", b"\x80"),
            (Key::from(0x0200_0080), b"\x80", b"\x80"),
        ];
        for &(key, printed, printed_with_flags) in cases {
            assert_eq!(BStr::new(&key.name(&fixture.characters, false)), BStr::new(printed));
            assert_eq!(BStr::new(&key.name(&fixture.characters, true)), BStr::new(printed_with_flags));
        }
    }

    /// Every table name parses to its entry (implied Meta dropped) and prints
    /// back to a name of the same key, under each modifier prefix.
    #[test]
    fn every_table_name_round_trips() {
        let fixture = key_name_guard();
        for &(name, entry) in &KEY_NAMES {
            for (prefix, modifiers) in [
                (&b""[..], KeyModifiers::empty()),
                (b"c-", KeyModifiers::CTRL),
                (b"M-", KeyModifiers::META),
                (b"C-M-S-", KeyModifiers::CTRL | KeyModifiers::META | KeyModifiers::SHIFT),
            ] {
                let mut expected = entry | modifiers;
                if !modifiers.contains(KeyModifiers::META) {
                    expected = expected.without_modifiers(KeyModifiers::IMPLIED_META);
                }
                let full = [prefix, name].concat();
                let shown = BStr::new(&full);
                assert_eq!(
                    Key::from_name(&fixture.widths, &fixture.characters, &full),
                    Some(expected),
                    "{shown:?}"
                );
                assert_eq!(
                    Key::from_name(
                        &fixture.widths,
                        &fixture.characters,
                        &expected.name(&fixture.characters, false)
                    ),
                    Some(expected),
                    "{shown:?}"
                );
            }
        }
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
        assert_eq!(
            key.with_base(Key::BTAB)
                .base(),
            Key::BTAB
        );
        assert_eq!(
            key.with_base(Key::BTAB)
                .modifiers(),
            modifiers
        );
        assert!(key.has(KeyModifiers::CTRL) && !key.has(KeyModifiers::SHIFT));
        assert_eq!(
            key.without_modifiers(KeyModifiers::META)
                .modifiers(),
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
}
