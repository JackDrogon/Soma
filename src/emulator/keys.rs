//! The bytes a pane's application reads for a key or a mouse event, in the
//! encoding its screen modes asked for.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::emulator::emulator_settings::EmulatorSettings;
use crate::emulator::screen::ScreenMode;
use crate::kernel::key::{C0Control, Key, KeyModifiers};
use crate::kernel::mouse::{MOUSE_PARAM_BTN_OFF, MOUSE_PARAM_POS_OFF, MouseEvent, mouse_button};
use crate::kernel::option_choices::ExtendedKeysFormat;
use crate::kernel::packed_char::PackedUtf8Char;
use crate::kernel::pane_id::PaneId;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::{LoggedCharacterTable, character_to_wide};
use crate::text::c_string_bytes;
use crate::text::utf8::Utf8Char;

/// The largest parameter the legacy mouse encoding carries in one byte.
const MOUSE_PARAM_MAX: u32 = 0xff;
/// The largest parameter the UTF-8 (1005) mouse encoding carries.
const MOUSE_PARAM_UTF8_MAX: u32 = 0x7ff;

/// The pane's key mode has no encoding for a key (C returned -1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnencodableKey;

/// A key and the sequence a pane reads for it. With `BUILD_MODIFIERS`, `_`
/// in the sequence stands for the xterm modifier parameter.
struct DefaultInputKey {
    key: Key,
    sequence: &'static [u8],
}

static INPUT_KEY_DEFAULTS: [DefaultInputKey; 85] = [
    DefaultInputKey {
        key: Key::PASTE_START,
        sequence: b"\x1B[200~",
    },
    DefaultInputKey {
        key: Key::PASTE_START.with_modifiers(KeyModifiers::IMPLIED_META),
        sequence: b"\x1B[200~",
    },
    DefaultInputKey {
        key: Key::PASTE_END,
        sequence: b"\x1B[201~",
    },
    DefaultInputKey {
        key: Key::PASTE_END.with_modifiers(KeyModifiers::IMPLIED_META),
        sequence: b"\x1B[201~",
    },
    DefaultInputKey {
        key: Key::F1,
        sequence: b"\x1BOP",
    },
    DefaultInputKey {
        key: Key::F2,
        sequence: b"\x1BOQ",
    },
    DefaultInputKey {
        key: Key::F3,
        sequence: b"\x1BOR",
    },
    DefaultInputKey {
        key: Key::F4,
        sequence: b"\x1BOS",
    },
    DefaultInputKey {
        key: Key::F5,
        sequence: b"\x1B[15~",
    },
    DefaultInputKey {
        key: Key::F6,
        sequence: b"\x1B[17~",
    },
    DefaultInputKey {
        key: Key::F7,
        sequence: b"\x1B[18~",
    },
    DefaultInputKey {
        key: Key::F8,
        sequence: b"\x1B[19~",
    },
    DefaultInputKey {
        key: Key::F9,
        sequence: b"\x1B[20~",
    },
    DefaultInputKey {
        key: Key::F10,
        sequence: b"\x1B[21~",
    },
    DefaultInputKey {
        key: Key::F11,
        sequence: b"\x1B[23~",
    },
    DefaultInputKey {
        key: Key::F12,
        sequence: b"\x1B[24~",
    },
    DefaultInputKey {
        key: Key::IC,
        sequence: b"\x1B[2~",
    },
    DefaultInputKey {
        key: Key::DC,
        sequence: b"\x1B[3~",
    },
    DefaultInputKey {
        key: Key::HOME,
        sequence: b"\x1B[1~",
    },
    DefaultInputKey {
        key: Key::END,
        sequence: b"\x1B[4~",
    },
    DefaultInputKey {
        key: Key::NPAGE,
        sequence: b"\x1B[6~",
    },
    DefaultInputKey {
        key: Key::PPAGE,
        sequence: b"\x1B[5~",
    },
    DefaultInputKey {
        key: Key::BTAB,
        sequence: b"\x1B[Z",
    },
    DefaultInputKey {
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR),
        sequence: b"\x1BOA",
    },
    DefaultInputKey {
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR),
        sequence: b"\x1BOB",
    },
    DefaultInputKey {
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR),
        sequence: b"\x1BOC",
    },
    DefaultInputKey {
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR),
        sequence: b"\x1BOD",
    },
    DefaultInputKey {
        key: Key::UP,
        sequence: b"\x1B[A",
    },
    DefaultInputKey {
        key: Key::DOWN,
        sequence: b"\x1B[B",
    },
    DefaultInputKey {
        key: Key::RIGHT,
        sequence: b"\x1B[C",
    },
    DefaultInputKey {
        key: Key::LEFT,
        sequence: b"\x1B[D",
    },
    DefaultInputKey {
        key: Key::KP_SLASH.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOo",
    },
    DefaultInputKey {
        key: Key::KP_STAR.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOj",
    },
    DefaultInputKey {
        key: Key::KP_MINUS.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOm",
    },
    DefaultInputKey {
        key: Key::KP_SEVEN.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOw",
    },
    DefaultInputKey {
        key: Key::KP_EIGHT.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOx",
    },
    DefaultInputKey {
        key: Key::KP_NINE.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOy",
    },
    DefaultInputKey {
        key: Key::KP_PLUS.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOk",
    },
    DefaultInputKey {
        key: Key::KP_FOUR.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOt",
    },
    DefaultInputKey {
        key: Key::KP_FIVE.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOu",
    },
    DefaultInputKey {
        key: Key::KP_SIX.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOv",
    },
    DefaultInputKey {
        key: Key::KP_ONE.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOq",
    },
    DefaultInputKey {
        key: Key::KP_TWO.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOr",
    },
    DefaultInputKey {
        key: Key::KP_THREE.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOs",
    },
    DefaultInputKey {
        key: Key::KP_ENTER.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOM",
    },
    DefaultInputKey {
        key: Key::KP_ZERO.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOp",
    },
    DefaultInputKey {
        key: Key::KP_PERIOD.with_modifiers(KeyModifiers::KEYPAD),
        sequence: b"\x1BOn",
    },
    DefaultInputKey {
        key: Key::KP_SLASH,
        sequence: b"/",
    },
    DefaultInputKey {
        key: Key::KP_STAR,
        sequence: b"*",
    },
    DefaultInputKey {
        key: Key::KP_MINUS,
        sequence: b"-",
    },
    DefaultInputKey {
        key: Key::KP_SEVEN,
        sequence: b"7",
    },
    DefaultInputKey {
        key: Key::KP_EIGHT,
        sequence: b"8",
    },
    DefaultInputKey {
        key: Key::KP_NINE,
        sequence: b"9",
    },
    DefaultInputKey {
        key: Key::KP_PLUS,
        sequence: b"+",
    },
    DefaultInputKey {
        key: Key::KP_FOUR,
        sequence: b"4",
    },
    DefaultInputKey {
        key: Key::KP_FIVE,
        sequence: b"5",
    },
    DefaultInputKey {
        key: Key::KP_SIX,
        sequence: b"6",
    },
    DefaultInputKey {
        key: Key::KP_ONE,
        sequence: b"1",
    },
    DefaultInputKey {
        key: Key::KP_TWO,
        sequence: b"2",
    },
    DefaultInputKey {
        key: Key::KP_THREE,
        sequence: b"3",
    },
    DefaultInputKey {
        key: Key::KP_ENTER,
        sequence: b"\n",
    },
    DefaultInputKey {
        key: Key::KP_ZERO,
        sequence: b"0",
    },
    DefaultInputKey {
        key: Key::KP_PERIOD,
        sequence: b".",
    },
    DefaultInputKey {
        key: Key::F1.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_P",
    },
    DefaultInputKey {
        key: Key::F2.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_Q",
    },
    DefaultInputKey {
        key: Key::F3.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_R",
    },
    DefaultInputKey {
        key: Key::F4.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_S",
    },
    DefaultInputKey {
        key: Key::F5.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[15;_~",
    },
    DefaultInputKey {
        key: Key::F6.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[17;_~",
    },
    DefaultInputKey {
        key: Key::F7.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[18;_~",
    },
    DefaultInputKey {
        key: Key::F8.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[19;_~",
    },
    DefaultInputKey {
        key: Key::F9.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[20;_~",
    },
    DefaultInputKey {
        key: Key::F10.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[21;_~",
    },
    DefaultInputKey {
        key: Key::F11.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[23;_~",
    },
    DefaultInputKey {
        key: Key::F12.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[24;_~",
    },
    DefaultInputKey {
        key: Key::UP.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_A",
    },
    DefaultInputKey {
        key: Key::DOWN.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_B",
    },
    DefaultInputKey {
        key: Key::RIGHT.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_C",
    },
    DefaultInputKey {
        key: Key::LEFT.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_D",
    },
    DefaultInputKey {
        key: Key::HOME.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_H",
    },
    DefaultInputKey {
        key: Key::END.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[1;_F",
    },
    DefaultInputKey {
        key: Key::PPAGE.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[5;_~",
    },
    DefaultInputKey {
        key: Key::NPAGE.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[6;_~",
    },
    DefaultInputKey {
        key: Key::IC.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[2;_~",
    },
    DefaultInputKey {
        key: Key::DC.with_modifiers(KeyModifiers::BUILD_MODIFIERS),
        sequence: b"\x1B[3;_~",
    },
];

/// The modifiers for each xterm modifier parameter (one more than the
/// modifier bits it encodes); 0 and 1 carry none.
static INPUT_KEY_MODIFIERS: [KeyModifiers; 9] = [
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
];

/// Every key with a fixed sequence: the defaults, with each
/// `BUILD_MODIFIERS` entry expanded to a key per xterm modifier parameter.
static INPUT_KEYS: LazyLock<BTreeMap<Key, Cow<'static, [u8]>>> = LazyLock::new(|| {
    let mut keys = BTreeMap::new();
    for default in &INPUT_KEY_DEFAULTS {
        // The first entry for a key wins, as C's RB_INSERT kept it.
        if !default
            .key
            .has(KeyModifiers::BUILD_MODIFIERS)
        {
            keys.entry(default.key)
                .or_insert(Cow::Borrowed(default.sequence));
            continue;
        }
        let key = default
            .key
            .without_modifiers(KeyModifiers::BUILD_MODIFIERS);
        for (parameter, modifiers) in INPUT_KEY_MODIFIERS
            .iter()
            .enumerate()
            .skip(2)
        {
            let mut sequence = default
                .sequence
                .to_vec();
            if let Some(slot) = sequence
                .iter_mut()
                .find(|byte| **byte == b'_')
            {
                *slot = b'0' + parameter as u8;
            }
            keys.entry(key | *modifiers)
                .or_insert(Cow::Owned(sequence));
        }
    }
    keys
});

/// Builds the table of fixed key sequences and logs it; the server calls this
/// once as it starts.
pub fn input_key_build(characters: &LoggedCharacterTable) {
    for (key, sequence) in INPUT_KEYS.iter() {
        crate::log_debug!(
            "input_key_build: 0x{:x} ({}) is {}",
            u64::from(*key),
            LogBytes::new(&key.name(characters, true)),
            LogBytes::new(sequence),
        );
    }
}

/// Synchronous destination for encoded key bytes; production writes to a pane endpoint.
struct InputKeyOutput<'a>(&'a mut dyn FnMut(&[u8]));

impl InputKeyOutput<'_> {
    /// Writes `bytes`, logged as written by `writer`.
    fn write(&mut self, writer: &str, bytes: &[u8]) {
        crate::log_debug!("{writer}: {}", LogBytes::new(c_string_bytes(bytes)));
        (self.0)(bytes);
    }
}

/// Encodes a key using the caller's live pane identity and visible-screen mode.
/// Mouse positions are already resolved against pane geometry and visibility; writes stay synchronous.
pub fn input_key_pane(
    settings: EmulatorSettings,
    characters: &LoggedCharacterTable,
    pane_id: PaneId,
    mode: ScreenMode,
    key: Key,
    mouse: Option<(&MouseEvent, (u32, u32))>,
    write: &mut dyn FnMut(&[u8]),
) -> std::result::Result<(), UnencodableKey> {
    crate::log_debug!(
        "writing key 0x{:x} ({}) to {}",
        u64::from(key),
        LogBytes::new(&key.name(characters, true)),
        pane_id,
    );
    if key.is_mouse() {
        if let Some((mouse, position)) = mouse
            && mouse.pane_id == Some(pane_id)
        {
            input_key_mouse(pane_id, mode, mouse, position, &mut InputKeyOutput(write));
        }
        return Ok(());
    }
    input_key_to(settings, characters, mode, &mut InputKeyOutput(write), key)
}

/// The character of a Unicode key, which packs it in its low 32 bits.
fn key_character(characters: &LoggedCharacterTable, key: Key) -> Utf8Char {
    characters.unpack(u64::from(key) as PackedUtf8Char)
}

/// Encodes `key` for an application in screen modes `mode`.
/// Port of `input_key()`; output is synchronous and may consist of an ESC prefix followed by a sequence.
///
/// # Errors
/// Returns `UnencodableKey` when the selected legacy/extended encoding cannot represent the key.
fn input_key_to(
    settings: EmulatorSettings,
    characters: &LoggedCharacterTable,
    mode: ScreenMode,
    output: &mut InputKeyOutput<'_>,
    key: Key,
) -> std::result::Result<(), UnencodableKey> {
    let mut key = key;
    // Mouse keys are written by input_key_mouse.
    if key.is_mouse() {
        return Ok(());
    }

    // Step 1: keys sent as they are.
    if key.has(KeyModifiers::LITERAL) {
        output.write("input_key", &[u64::from(key) as u8]);
        return Ok(());
    }
    if key.base() == Key::BSPACE {
        let replacement = settings.backspace;
        crate::log_debug!(
            "input_key: key 0x{:x} is backspace -> 0x{:x}",
            u64::from(key),
            u64::from(replacement),
        );
        if key
            .modifiers()
            .is_empty()
        {
            if let Some(byte) = backspace_byte(replacement) {
                output.write("input_key", &[byte]);
            }
            return Ok(());
        }
        key = replacement | key.modifiers() | key.flags();
    }
    // Back tab is Shift-Tab to an application in extended key mode 2.
    if key.base() == Key::BTAB {
        key = if mode.contains(ScreenMode::EXTENDED_KEYS_2) {
            key.with_base(Key::from_char('\t')) | KeyModifiers::SHIFT
        } else {
            key.without_modifiers(key.modifiers())
        };
    }
    if write_unmodified_key(characters, output, key) {
        return Ok(());
    }

    // Step 2: the fixed sequences. Keypad and cursor keys have application
    // sequences only in those modes.
    if !mode.contains(ScreenMode::KEYPAD) {
        key = key.without_modifiers(KeyModifiers::KEYPAD);
    }
    if !mode.contains(ScreenMode::CURSOR_KEYS) {
        key = key.without_modifiers(KeyModifiers::CURSOR);
    }
    if let Some(sequence) = input_key_sequence(key) {
        crate::log_debug!("input_key: found key 0x{:x}: \"{}\"", u64::from(key), LogBytes::new(sequence),);
        if key.is_paste() && !mode.contains(ScreenMode::BRACKET_PASTE) {
            return Ok(());
        }
        if key.has(KeyModifiers::META) && !key.has(KeyModifiers::IMPLIED_META) {
            output.write("input_key", b"\x1b");
        }
        output.write("input_key", sequence);
        return Ok(());
    }
    if key.is_user() || key.is_special() || key.is_mouse() {
        crate::log_debug!("input_key: ignoring key 0x{:x}", u64::from(key));
        return Ok(());
    }

    // Step 3: everything else in the key mode the application chose.
    match mode & ScreenMode::EXTENDED_KEY_MODES {
        ScreenMode::EXTENDED_KEYS_2 => {
            input_key_extended(settings.extended_keys_format, characters, output, key)
        }
        ScreenMode::EXTENDED_KEYS => input_key_mode1(characters, output, key)
            .or_else(|_| input_key_extended(settings.extended_keys_format, characters, output, key)),
        _ => input_key_vt10x(characters, output, key),
    }
}

/// Writes directly representable unmodified keyboard characters, returning whether the key was consumed.
/// Port of the trivial-key cases in `input_key()`; other C0 controls and modified keys require encoding.
fn write_unmodified_key(characters: &LoggedCharacterTable, output: &mut InputKeyOutput<'_>, key: Key) -> bool {
    if key.base() != key {
        return false;
    }
    if key == C0Control::C0_HT.key()
        || key == C0Control::C0_CR.key()
        || key == C0Control::C0_ESC.key()
        || (Key::from(0x20)..=Key::from(0x7f)).contains(&key)
    {
        output.write("input_key", &[u64::from(key) as u8]);
        return true;
    }
    if key.is_unicode() {
        output.write("input_key", key_character(characters, key).as_bytes());
        return true;
    }
    false
}

/// The byte an unmodified backspace sends for the `backspace` option's key:
/// the key's own byte, or a Ctrl key's control code.
fn backspace_byte(replacement: Key) -> Option<u8> {
    let byte = if replacement
        .modifiers()
        .is_empty()
    {
        u64::from(replacement) as u8
    } else if replacement.modifiers() == KeyModifiers::CTRL {
        match u8::try_from(u64::from(replacement.base())) {
            Ok(b'?') => 0x7f,
            Ok(character @ b'@'..=b'_') => character - 0x40,
            Ok(character @ b'a'..=b'z') => character - 0x60,
            _ => return None,
        }
    } else {
        return None;
    };
    // C marked "nothing to send" with 255, so a key whose byte is 255 sends
    // nothing either.
    (byte != 0xff).then_some(byte)
}

/// The fixed sequence for `key`, or failing that for `key` without a typed
/// Meta (sent as an ESC prefix instead), without the cursor flag or without
/// the keypad flag.
fn input_key_sequence(key: Key) -> Option<&'static [u8]> {
    let keys: &'static BTreeMap<Key, Cow<'static, [u8]>> = &INPUT_KEYS;
    let mut sequence = keys.get(&key);
    if sequence.is_none() && key.has(KeyModifiers::META) && !key.has(KeyModifiers::IMPLIED_META) {
        sequence = keys.get(&key.without_modifiers(KeyModifiers::META));
    }
    if sequence.is_none() && key.has(KeyModifiers::CURSOR) {
        sequence = keys.get(&key.without_modifiers(KeyModifiers::CURSOR));
    }
    if sequence.is_none() && key.has(KeyModifiers::KEYPAD) {
        sequence = keys.get(&key.without_modifiers(KeyModifiers::KEYPAD));
    }
    sequence.map(|sequence| &**sequence)
}

/// Extended key mode 2: `CSI 27;m;k~` or `CSI k;mu` by `extended-keys-format`.
fn input_key_extended(
    format: ExtendedKeysFormat,
    characters: &LoggedCharacterTable,
    output: &mut InputKeyOutput<'_>,
    key: Key,
) -> std::result::Result<(), UnencodableKey> {
    const SHIFT_META: KeyModifiers = KeyModifiers::SHIFT.union(KeyModifiers::META);
    const SHIFT_CTRL: KeyModifiers = KeyModifiers::SHIFT.union(KeyModifiers::CTRL);
    const META_CTRL: KeyModifiers = KeyModifiers::META.union(KeyModifiers::CTRL);
    const SHIFT_META_CTRL: KeyModifiers = SHIFT_META.union(KeyModifiers::CTRL);
    let modifier = match key.modifiers() {
        KeyModifiers::SHIFT => '2',
        KeyModifiers::META => '3',
        SHIFT_META => '4',
        KeyModifiers::CTRL => '5',
        SHIFT_CTRL => '6',
        META_CTRL => '7',
        SHIFT_META_CTRL => '8',
        _ => return Err(UnencodableKey),
    };
    let number = if key.is_unicode() {
        let Some(code_point) = character_to_wide(&key_character(characters, key)) else {
            return Err(UnencodableKey);
        };
        u64::from(code_point)
    } else {
        u64::from(key.base())
    };
    let sequence = if format == ExtendedKeysFormat::Xterm {
        format!("\x1b[27;{modifier};{number}~")
    } else {
        format!("\x1b[{number};{modifier}u")
    };
    output.write("input_key_extended", sequence.as_bytes());
    Ok(())
}

/// Standard (VT10x) mode: Meta as an ESC prefix and Ctrl as a control code.
fn input_key_vt10x(
    characters: &LoggedCharacterTable,
    output: &mut InputKeyOutput<'_>,
    key: Key,
) -> std::result::Result<(), UnencodableKey> {
    let mut key = key;
    crate::log_debug!("input_key_vt10x: key in {:x}", u64::from(key));
    if key.has(KeyModifiers::META) {
        output.write("input_key_vt10x", b"\x1b");
    }
    // Standard mode cannot report modifiers of a Unicode key; they are lost.
    if key.is_unicode() {
        output.write("input_key_vt10x", key_character(characters, key).as_bytes());
        return Ok(());
    }
    let only_key = u64::from(key.base());
    // Tab, CR and LF would otherwise become other control codes.
    if (*b"\r\n\t")
        .map(u64::from)
        .contains(&only_key)
    {
        key = key.without_modifiers(KeyModifiers::CTRL);
    }
    if key.has(KeyModifiers::CTRL) {
        key = Key::from(u64::from(control_code(only_key)?));
    }
    crate::log_debug!("input_key_vt10x: key out {:x}", u64::from(key));
    output.write("input_key_vt10x", &[(u64::from(key) & 0x7f) as u8]);
    Ok(())
}

/// The byte Ctrl with `only_key` sends in standard mode: a few keys map to
/// printable ASCII, the rest to C0 control codes.
fn control_code(only_key: u64) -> std::result::Result<u8, UnencodableKey> {
    // C searched these with `strchr`, which compares only the low byte and
    // also finds the terminating NUL; both tables keep that NUL.
    const KEYS: &[u8; 23] = b"1!9(0)=+;:'\",<.>/-8? 2\0";
    const CODES: &[u8; 23] = b"119900=+;;'',,..\x1f\x1f\x7f\x7f\0\0\0";
    if let Some(index) = KEYS
        .iter()
        .position(|byte| *byte == only_key as u8)
    {
        return Ok(CODES[index]);
    }
    match u8::try_from(only_key) {
        Ok(character @ b'3'..=b'7') => Ok(character - 0x18),
        Ok(character @ b'@'..=b'~') => Ok(character & 0x1f),
        _ => Err(UnencodableKey),
    }
}

/// Extended key mode 1: the keys standard mode encodes unambiguously go as
/// in standard mode, the rest as extended keys.
fn input_key_mode1(
    characters: &LoggedCharacterTable,
    output: &mut InputKeyOutput<'_>,
    key: Key,
) -> std::result::Result<(), UnencodableKey> {
    crate::log_debug!("input_key_mode1: key in {:x}", u64::from(key));
    if key.has(KeyModifiers::META) && !key.has(KeyModifiers::CTRL) {
        return input_key_vt10x(characters, output, key);
    }
    let standard_control =
        matches!(u8::try_from(u64::from(key.base())), Ok(b' ' | b'/' | b'2'..=b'8' | b'@'..=b'~'));
    if key.has(KeyModifiers::CTRL) && standard_control {
        return input_key_vt10x(characters, output, key);
    }
    Err(UnencodableKey)
}

#[inline]
fn is_mouse_drag(button: u32) -> bool {
    button & mouse_button::DRAG != 0
}

#[inline]
fn is_mouse_release(button: u32) -> bool {
    button & mouse_button::BUTTON_MASK == 3
}

/// The sequence reporting `mouse` at pane position (`x`, `y`) in the mouse
/// modes of `screen`; `None` when the application does not want the event or
/// its encoding cannot carry it.
#[must_use]
/// Encodes an event in the mouse protocol requested by the application's screen modes.
pub(crate) fn mouse_sequence(mode: ScreenMode, mouse: &MouseEvent, x: u32, y: u32) -> Option<Vec<u8>> {
    // Step 1: the events the application asked for. Motion needs button or
    // all mode; a release outside all mode is dropped. SGR tells a release
    // by its final byte, the other encodings only by the last button being
    // a release too.
    if is_mouse_drag(mouse.button) && !mode.intersects(ScreenMode::MOTION_MOUSE_MODES) {
        return None;
    }
    if !mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
        return None;
    }
    let from_sgr = mouse
        .sgr_type
        .is_some();
    let release = if from_sgr {
        is_mouse_drag(mouse.sgr_button) && is_mouse_release(mouse.sgr_button)
    } else {
        is_mouse_drag(mouse.button) && is_mouse_release(mouse.button) && is_mouse_release(mouse.last_button)
    };
    if release && !mode.contains(ScreenMode::MOUSE_ALL) {
        return None;
    }

    // Step 2: SGR (1006) only when the terminal sent SGR too, as a legacy
    // release does not say which button it was; then UTF-8 (1005) if asked
    // for, else the legacy encoding.
    if let Some(sgr_type) = mouse.sgr_type
        && mode.contains(ScreenMode::MOUSE_SGR)
    {
        // A position left of or above a popup arrives as u32::MAX.
        let column = x.wrapping_add(1);
        let row = y.wrapping_add(1);
        let mut sequence = format!("\x1b[<{};{column};{row}", mouse.sgr_button).into_bytes();
        // C's `%c`: the event's type byte as it is.
        sequence.push(sgr_type);
        return Some(sequence);
    }
    let mut sequence = b"\x1b[M".to_vec();
    if mode.contains(ScreenMode::MOUSE_UTF8) {
        if mouse.button > MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_BTN_OFF
            || x > MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_POS_OFF
            || y > MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_POS_OFF
        {
            return None;
        }
        for parameter in [mouse.button + MOUSE_PARAM_BTN_OFF, x + MOUSE_PARAM_POS_OFF, y + MOUSE_PARAM_POS_OFF] {
            push_utf8_mouse_parameter(&mut sequence, parameter);
        }
        return Some(sequence);
    }
    // A hostile SGR button near u32::MAX wraps before the legacy range check.
    let button = mouse
        .button
        .wrapping_add(MOUSE_PARAM_BTN_OFF);
    if button > MOUSE_PARAM_MAX {
        return None;
    }
    // A popup coordinate near u32::MAX wraps before the legacy clamp.
    let position = |value: u32| {
        value
            .wrapping_add(MOUSE_PARAM_POS_OFF)
            .min(MOUSE_PARAM_MAX) as u8
    };
    sequence.extend([button as u8, position(x), position(y)]);
    Some(sequence)
}

/// Appends a UTF-8 (1005) mouse parameter: two bytes above 0x7f.
fn push_utf8_mouse_parameter(sequence: &mut Vec<u8>, parameter: u32) {
    if parameter > 0x7f {
        sequence.extend([(parameter >> 6 | 0xc0) as u8, (parameter & 0x3f | 0x80) as u8]);
    } else {
        sequence.push(parameter as u8);
    }
}

/// Writes an already positioned mouse event when the application requested its report.
fn input_key_mouse(
    pane_id: PaneId,
    mode: ScreenMode,
    mouse: &MouseEvent,
    (x, y): (u32, u32),
    output: &mut InputKeyOutput<'_>,
) {
    if mouse.ignore || !mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
        return;
    }
    let Some(sequence) = mouse_sequence(mode, mouse, x, y) else {
        return;
    };
    crate::log_debug!("writing mouse {} to {}", LogBytes::new(c_string_bytes(&sequence)), pane_id,);
    output.write("input_key_mouse", &sequence);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::screen::Screen;

    mod mouse_modes {
        use super::*;

        /// Given a zero-initialized event, when forwarded as SGR, then its original zero terminator survives.
        #[test]
        fn default_event_keeps_the_zero_terminator() {
            // Given
            let mouse = MouseEvent::default();
            // When
            let sequence = mouse_sequence(ScreenMode::MOUSE_STANDARD | ScreenMode::MOUSE_SGR, &mouse, 0, 0);
            // Then
            assert_eq!(sequence, Some(b"\x1b[<0;1;1\0".to_vec()));
        }

        /// Given the same click, when mouse mode changes, then reporting switches off, to legacy, and to SGR.
        #[test]
        fn screen_modes_select_the_mouse_encoding() {
            // Given
            let mut screen = Screen::default();
            let mouse = MouseEvent {
                sgr_type: Some(b'M'),
                ..MouseEvent::default()
            };

            // When / Then
            assert_eq!(mouse_sequence(screen.mode(), &mouse, 2, 3), None);
            screen.set_mode(ScreenMode::MOUSE_STANDARD);
            assert_eq!(mouse_sequence(screen.mode(), &mouse, 2, 3), Some(b"\x1b[M\x20\x23\x24".to_vec()));
            screen.insert_mode(ScreenMode::MOUSE_SGR);
            assert_eq!(mouse_sequence(screen.mode(), &mouse, 2, 3), Some(b"\x1b[<0;3;4M".to_vec()));
        }
    }

    mod pane_output {
        use super::*;

        /// Given a pane, when a mouse key has no matching event, then no report is required.
        #[test]
        fn mouse_keys_without_a_matching_event_are_ignored() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = PaneId::new(7);
            let mouse = MouseEvent {
                pane_id: None,
                ..MouseEvent::default()
            };

            // When / Then
            let settings = core
                .server_borrow()
                .with_input(None, |input| {
                    input
                        .emulator()
                        .settings()
                });
            let mode = ScreenMode::MOUSE_STANDARD | ScreenMode::MOUSE_SGR;
            let mut bytes = Vec::new();
            let mut write = |chunk: &[u8]| bytes.extend_from_slice(chunk);
            assert_eq!(
                input_key_pane(
                    settings,
                    core.format_borrow()
                        .characters(),
                    pane,
                    mode,
                    Key::MOUSE,
                    None,
                    &mut write
                ),
                Ok(())
            );
            assert_eq!(
                input_key_pane(
                    settings,
                    core.format_borrow()
                        .characters(),
                    pane,
                    mode,
                    Key::MOUSE,
                    Some((&mouse, (2, 3))),
                    &mut write
                ),
                Ok(())
            );
            assert!(bytes.is_empty());
        }

        /// Positioned reports and ordinary keys use the same synchronous byte destination.
        #[test]
        fn supplied_mouse_position_and_key_mode_preserve_bytes() {
            let core = crate::app::core::test_support::test_core();
            let settings = core
                .server_borrow()
                .with_input(None, |input| {
                    input
                        .emulator()
                        .settings()
                });
            let pane = PaneId::new(7);
            let mouse = MouseEvent {
                pane_id: Some(pane),
                sgr_type: Some(b'M'),
                ..MouseEvent::default()
            };
            let mut bytes = Vec::new();
            input_key_pane(
                settings,
                core.format_borrow()
                    .characters(),
                pane,
                ScreenMode::MOUSE_STANDARD | ScreenMode::MOUSE_SGR,
                Key::MOUSE,
                Some((&mouse, (2, 3))),
                &mut |chunk| bytes.extend_from_slice(chunk),
            )
            .unwrap();
            input_key_pane(
                settings,
                core.format_borrow()
                    .characters(),
                pane,
                ScreenMode::CURSOR_KEYS,
                Key::UP | KeyModifiers::CURSOR,
                None,
                &mut |chunk| bytes.extend_from_slice(chunk),
            )
            .unwrap();
            assert_eq!(bytes, b"\x1b[<0;3;4M\x1bOA");
        }
    }

    #[test]
    fn modifier_templates_expand_to_a_key_per_parameter() {
        // 63 fixed keys and 22 templates of 7 parameters each, none colliding.
        assert_eq!(INPUT_KEYS.len(), 63 + 22 * 7);
        let shifted_f1 = Key::F1 | KeyModifiers::SHIFT;
        assert_eq!(input_key_sequence(shifted_f1), Some(b"\x1B[1;2P".as_slice()));
        let every_modifier = Key::DC | INPUT_KEY_MODIFIERS[8];
        assert_eq!(input_key_sequence(every_modifier), Some(b"\x1B[3;8~".as_slice()));
    }

    #[test]
    fn control_codes_follow_the_c_lookup() {
        assert_eq!(control_code(u64::from(b'2')), Ok(0));
        assert_eq!(control_code(u64::from(b'?')), Ok(0x7f));
        assert_eq!(control_code(u64::from(b'5')), Ok(0x1d));
        assert_eq!(control_code(u64::from(b'a')), Ok(0x01));
        // `strchr` found the terminating NUL, and compared only the low byte.
        assert_eq!(control_code(0), Ok(0));
        assert_eq!(control_code(0x100 | u64::from(b'9')), Ok(b'9'));
        assert_eq!(control_code(0x7f), Err(UnencodableKey));
        assert_eq!(control_code(0x100 | u64::from(b'a')), Err(UnencodableKey));
    }

    #[test]
    fn hostile_mouse_values_wrap_like_c() {
        let mut screen = Screen::default();
        screen.set_mode(ScreenMode::MOUSE_ALL | ScreenMode::MOUSE_SGR);
        // A huge SGR button wraps past the legacy range check (its drag bit
        // needs a motion mode).
        let legacy = MouseEvent {
            button: u32::MAX - 31,
            sgr_type: None,
            ..MouseEvent::default()
        };
        assert_eq!(mouse_sequence(screen.mode(), &legacy, u32::MAX, 300), Some(b"\x1b[M\x00\x20\xff".to_vec()));
        let sgr = MouseEvent {
            sgr_button: u32::MAX,
            sgr_type: Some(b'M'),
            ..MouseEvent::default()
        };
        assert_eq!(mouse_sequence(screen.mode(), &sgr, u32::MAX, 4), Some(b"\x1b[<4294967295;0;5M".to_vec()));
    }

    mod encoding_snapshot {
        //! The bytes every screen mode sends for a wide set of keys and mouse
        //! events. The transcript hashes were recorded from the C-shaped
        //! encoders before they were rewritten.

        use std::fmt::Write as _;

        use super::super::*;
        use crate::app::core::CoreState;
        use crate::app::role::server::tests::message::global_options_guard;
        use crate::config::options::OptionDef;
        use crate::emulator::screen::Screen;

        /// Under the UTF-8 `LC_CTYPE` tmux selects.
        const EXPECTED_KEY_HASH: u64 = 732_314_923_613_899_546;
        const EXPECTED_MOUSE_HASH: u64 = 1_645_717_945_627_706_903;

        /// Set to a directory to keep the transcripts for inspection.
        const TRANSCRIPT_ENV: &str = "SOMA_INPUT_KEYS_SNAPSHOT_DIR";

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // FNV-1a mix is modular by definition.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        fn hex(bytes: &[u8]) -> String {
            bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        }

        fn keep(name: &str, transcript: &str) {
            if let Some(directory) = std::env::var_os(TRANSCRIPT_ENV) {
                let path = std::path::Path::new(&directory).join(name);
                std::fs::write(path, transcript).expect("failed to write the transcript");
            }
        }

        /// Every mode combination the key encoders look at.
        fn key_modes() -> Vec<ScreenMode> {
            let bits = [
                ScreenMode::KEYPAD,
                ScreenMode::CURSOR_KEYS,
                ScreenMode::BRACKET_PASTE,
                ScreenMode::EXTENDED_KEYS,
                ScreenMode::EXTENDED_KEYS_2,
            ];
            (0..1u32 << bits.len())
                .map(|set| {
                    bits.iter()
                        .enumerate()
                        .filter(|(index, _)| set & 1 << index != 0)
                        .fold(ScreenMode::empty(), |mode, (_, bit)| mode | *bit)
                })
                .collect()
        }

        fn keys(characters: &LoggedCharacterTable) -> Vec<Key> {
            let mut bases: Vec<Key> = (0..=0x17f)
                .map(Key::from)
                .collect();
            bases.extend((0..=0x34).map(|offset| Key::from(u64::from(Key::NONE) + offset)));
            bases.extend((0..3).map(|offset| Key::from(u64::from(Key::USER) + offset)));
            bases.extend([Key::MOUSEMOVE_PANE, Key::from(0x7_0000_0000)]);
            bases.extend(
                [b"\xc3\xa9".as_slice(), b"\xe2\x82\xac", b"\xf0\x9f\x98\x80"]
                    .into_iter()
                    .map(|bytes| {
                        let packed = characters
                            .pack(&Utf8Char::from_parts(bytes, 1))
                            .expect("test registry has room");
                        Key::from(u64::from(packed))
                    }),
            );
            bases.extend([Key::from(0x80), Key::from(0xffff), Key::from(0x0100_0100)]);
            let modifier_sets = [
                KeyModifiers::empty(),
                KeyModifiers::SHIFT,
                KeyModifiers::META,
                KeyModifiers::CTRL,
                KeyModifiers::META | KeyModifiers::IMPLIED_META,
                KeyModifiers::SHIFT | KeyModifiers::META,
                KeyModifiers::SHIFT | KeyModifiers::CTRL,
                KeyModifiers::META | KeyModifiers::CTRL,
                KeyModifiers::SHIFT | KeyModifiers::META | KeyModifiers::CTRL,
                KeyModifiers::KEYPAD,
                KeyModifiers::CURSOR,
                KeyModifiers::KEYPAD | KeyModifiers::META,
                KeyModifiers::CURSOR | KeyModifiers::META,
                KeyModifiers::LITERAL,
                KeyModifiers::LITERAL | KeyModifiers::CTRL,
                KeyModifiers::SENT | KeyModifiers::CTRL,
            ];
            bases
                .iter()
                .flat_map(|base| {
                    modifier_sets
                        .iter()
                        .map(move |modifiers| *base | *modifiers)
                })
                .collect()
        }

        /// The `backspace` option values the transcript covers.
        const BACKSPACE_VALUES: [u64; 7] = [
            0x7f,
            0xff,
            0x2_0000_0007,
            0x3f | 0x2000_0000_0000,
            0x48 | 0x2000_0000_0000,
            0x61 | 0x2000_0000_0000,
            0x41 | 0x1000_0000_0000,
        ];

        fn encode(core: &CoreState, mode: ScreenMode, key: Key) -> String {
            let mut bytes = Vec::new();
            let result = input_key_to(
                core.server_borrow()
                    .with_input(None, |input| {
                        input
                            .emulator()
                            .settings()
                    }),
                core.format_borrow()
                    .characters(),
                mode,
                &mut InputKeyOutput(&mut |chunk| bytes.extend_from_slice(chunk)),
                key,
            );
            let result = if result.is_ok() { "ok" } else { "err" };
            format!("{result} {}", hex(&bytes))
        }

        #[test]
        fn key_transcript_matches_the_c_shaped_encoder() {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let mut transcript = String::new();
            {
                {
                    let globals = mux.globals();
                    let mut global_options = globals
                        .global_options()
                        .borrow_mut();
                    for name in ["backspace", "extended-keys-format"] {
                        let definition = OptionDef::find(name.as_bytes()).expect("key option is in the schema");
                        global_options.set_default(definition, None);
                    }
                }
                input_key_build(
                    core.format_borrow()
                        .characters(),
                );
                let keys = keys(
                    core.format_borrow()
                        .characters(),
                );
                for format in [0, 1] {
                    let options = mux
                        .globals()
                        .global_options();
                    options
                        .borrow_mut()
                        .set_number(b"extended-keys-format", format);
                    crate::emulator::test_support::input::refresh_settings(&core);
                    for mode in key_modes() {
                        for key in &keys {
                            let _ = writeln!(
                                transcript,
                                "{format} {:x} {:x}: {}",
                                mode.bits(),
                                u64::from(*key),
                                encode(&core, mode, *key)
                            );
                        }
                    }
                }
                for backspace in BACKSPACE_VALUES {
                    let options = mux
                        .globals()
                        .global_options();
                    options
                        .borrow_mut()
                        .set_number(b"backspace", backspace as i64);
                    crate::emulator::test_support::input::refresh_settings(&core);
                    for mode in [ScreenMode::empty(), ScreenMode::EXTENDED_KEYS_2] {
                        for modifiers in [KeyModifiers::empty(), KeyModifiers::META, KeyModifiers::CTRL] {
                            let key = Key::BSPACE | modifiers;
                            let _ = writeln!(
                                transcript,
                                "bspace {backspace:x} {:x} {:x}: {}",
                                mode.bits(),
                                u64::from(key),
                                encode(&core, mode, key)
                            );
                        }
                    }
                }
            }
            keep("keys.txt", &transcript);
            assert_eq!(fnv1a(transcript.as_bytes()), EXPECTED_KEY_HASH, "key transcript changed");
        }

        #[test]
        fn mouse_transcript_matches_the_c_shaped_encoder() {
            let mode_bits = [
                ScreenMode::MOUSE_STANDARD,
                ScreenMode::MOUSE_BUTTON,
                ScreenMode::MOUSE_ALL,
                ScreenMode::MOUSE_UTF8,
                ScreenMode::MOUSE_SGR,
            ];
            let buttons =
                [0, 1, 2, 3, 32, 35, 64, 65, 66, 67, 195, 223, 224, 225, 0x7df, 0x7e0, u32::MAX - 31, u32::MAX];
            let sgr_buttons = [0, 3, 32, 35, 64, u32::MAX];
            let positions = [
                (0, 0),
                (1, 94),
                (222, 223),
                (223, 222),
                (224, 0x7de),
                (0x7df, 0x7e0),
                (0x7e0, 5),
                (u32::MAX, u32::MAX),
            ];
            let mut transcript = String::new();
            for set in 0..1u32 << mode_bits.len() {
                let mode = mode_bits
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| set & 1 << index != 0)
                    .fold(ScreenMode::empty(), |mode, (_, bit)| mode | *bit);
                let mut screen = Screen::default();
                screen.set_mode(mode);
                for button in buttons {
                    for last_button in [0, 3] {
                        for sgr_type in [b' ', b'M', b'm', 0] {
                            for sgr_button in sgr_buttons {
                                for (x, y) in positions {
                                    let event = MouseEvent {
                                        button,
                                        last_button,
                                        sgr_type: (sgr_type != b' ').then_some(sgr_type),
                                        sgr_button,
                                        ..MouseEvent::default()
                                    };
                                    let bytes = mouse_sequence(screen.mode(), &event, x, y)
                                        .map_or_else(|| "-".into(), |bytes| hex(&bytes));
                                    let _ = writeln!(
                                        transcript,
                                        "{:x} {button:x} {last_button} {sgr_type:x} {sgr_button:x} {x:x} {y:x}: {bytes}",
                                        mode.bits()
                                    );
                                }
                            }
                        }
                    }
                }
            }
            keep("mouse.txt", &transcript);
            assert_eq!(fnv1a(transcript.as_bytes()), EXPECTED_MOUSE_HASH, "mouse transcript changed");
        }
    }
}
