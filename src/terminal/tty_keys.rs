//! Decoding what a client terminal sends: keys, mouse reports and the replies
//! to tmux's own queries.

use core::ffi::{CStr, c_void};
use std::ffi::CString;
use std::ptr;

use nix::sys::termios::Termios;

use crate::app::log::LogBytes;
use crate::app::paste::paste_add;
use crate::app::server_client::{
    CLIENT_FOCUSED, key_event, server_client_handle_key, server_client_update_theme_colours,
};
use crate::app::tmux::global_options;
use crate::config::key_string::{KEYC_NUSER, Key, KeyModifiers, c0_control, key_to_string};
use crate::config::options::{
    options_array_get_index, options_array_item_string, options_get, options_get_number,
};
use crate::events::events_fire_client;
use crate::mux::session::session_theme_changed;
use crate::mux::window::window_update_focus;
use crate::platform::base64::b64_pton;
use crate::platform::is_c_space;
use crate::platform::libc_bindings::{_POSIX_VDISABLE, VERASE, cc_t, free, wchar_t};
use crate::platform::xmalloc::{xcalloc, xmalloc, xmemdup};
use crate::runtime::deadline::DeadlineKind;
use crate::terminal::colour::Colour;
use crate::terminal::grid::utf8_char;
use crate::terminal::input::{
    input_request_clipboard_data, input_request_palette_data, input_request_reply, input_request_type,
};
use crate::terminal::tty::{
    TtyFlags, tty, tty_arm_deadline, tty_cancel_deadline, tty_code_code, tty_invalidate, tty_set_size,
    tty_update_features,
};
use crate::terminal::tty_features::{tty_default_features, tty_parse_client_features};
use crate::terminal::tty_term::tty_term_string;
use crate::terminal::utf8::{
    Utf8Char, until_nul, utf8_append, utf8_from_data, utf8_fromwc, utf8_open, utf8_state,
};

/// One mouse report from the client terminal, and where the server resolved it.
///
/// `tty_keys_mouse` fills the coordinates and buttons from the terminal's
/// sequence; `server_client_check_mouse` then records the status line layout,
/// the window view offset and the session, window and pane under the pointer.
/// The default value is the all-zero event C code built with `memset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseEvent {
    /// Set once the server has resolved this event as mouse input; key events
    /// carry an event that is not valid.
    pub valid: bool,
    /// The event came from a double-click timeout and must not be passed on to
    /// the pane.
    pub ignore: bool,
    /// The mouse key the server resolved the event to.
    pub key: Key,
    /// First status line row, or -1 when the client shows no status line; the
    /// value `status_at_line` returns.
    pub status_at: i32,
    pub status_lines: u32,
    pub x: u32,
    pub y: u32,
    /// Button and modifier bits in the terminal's encoding (`MOUSE_MASK_*`).
    pub button: u32,
    /// Position and button of the previous report from this terminal.
    pub last_x: u32,
    pub last_y: u32,
    pub last_button: u32,
    /// Top-left of the window area this client shows, from `tty_window_offset`.
    pub offset_x: u32,
    pub offset_y: u32,
    // Object ids with -1 for "none". They stay signed rather than `Option`
    // because the zero-initialised event is id 0, not "none", and callers
    // compare `pane_id` with the client's `click_wp`, which shares the
    // encoding.
    pub session_id: i32,
    pub window_id: i32,
    pub pane_id: i32,
    /// SGR final byte (`M` press, `m` release), or `' '` for other encodings.
    pub sgr_type: u32,
    /// Button bits as the SGR sequence sent them, before release rewriting.
    pub sgr_button: u32,
}

/// The sequences a client terminal sends for keys, matched against the start
/// of its input. Each tty builds its own from the built-in tables, its terminfo
/// keys and `user-keys`.
///
/// Children stay in the order they were added: the "keys in list" log line
/// walks each node's first child, as C walked the root of each level of its
/// ternary tree, which was the first node added there.
#[derive(Default)]
pub struct KeyTrie {
    roots: Vec<KeyTrieNode>,
}

/// One byte of the stored sequences; `key` is set where a sequence ends.
struct KeyTrieNode {
    byte: u8,
    key: Option<Key>,
    children: Vec<KeyTrieNode>,
}

impl KeyTrieNode {
    /// The nodes for `sequence` (not empty), ending in `key`.
    #[must_use]
    fn path(sequence: &[u8], key: Key) -> Self {
        let (last, leading) = sequence
            .split_last()
            .expect("a stored sequence is not empty");
        let leaf = Self {
            byte: *last,
            key: Some(key),
            children: Vec::new(),
        };
        leading
            .iter()
            .rev()
            .fold(leaf, |child, byte| Self {
                byte: *byte,
                key: None,
                children: vec![child],
            })
    }

    /// A key that no longer sequence continues ends a match even when more
    /// input follows.
    #[inline]
    fn ends_match(&self) -> bool {
        self.children
            .is_empty()
            && self
                .key
                .is_some()
    }
}

impl KeyTrie {
    /// Matches the start of `input`, returning the node reached and the bytes
    /// it took. The walk stops at the end of `input` (the node may have no key
    /// yet, or continue) or at a leaf with a key. A byte no sequence continues
    /// with is no match at all, even past a shorter key.
    #[must_use]
    fn find(&self, input: &[u8]) -> Option<(&KeyTrieNode, usize)> {
        let mut level = &self.roots;
        for (index, byte) in input
            .iter()
            .enumerate()
        {
            let node = level
                .iter()
                .find(|node| node.byte == *byte)?;
            let size = index + 1;
            if size == input.len() || node.ends_match() {
                return Some((node, size));
            }
            level = &node.children;
        }
        None
    }

    /// Stores `key` for `sequence`. Where a lookup of `sequence` stops at an
    /// existing node, that node's key is replaced instead -- including a leaf
    /// that `sequence` extends, as C did.
    fn add(&mut self, sequence: &[u8], key: Key) {
        // C read past the terminator of an empty sequence; no lookup matches one.
        if sequence.is_empty() {
            return;
        }
        let replaced = self.insert(sequence, key);
        let action = if replaced { "replacing" } else { "new" };
        crate::log_debug!(
            "{action} key {}: {:#x} ({})",
            LogBytes(sequence),
            u64::from(key),
            LogBytes(&key_to_string(key, true)),
        );
    }

    /// Returns whether an existing node's key was replaced.
    fn insert(&mut self, sequence: &[u8], key: Key) -> bool {
        let mut level = &mut self.roots;
        for (index, byte) in sequence
            .iter()
            .enumerate()
        {
            let Some(position) = level
                .iter()
                .position(|node| node.byte == *byte)
            else {
                level.push(KeyTrieNode::path(&sequence[index..], key));
                return false;
            };
            let node = &mut level[position];
            if index + 1 == sequence.len() || node.ends_match() {
                node.key = Some(key);
                return true;
            }
            level = &mut node.children;
        }
        unreachable!("add rejects empty sequences")
    }
}

/// A sequence terminals send whatever terminfo says.
struct RawKey {
    sequence: &'static [u8],
    key: Key,
}

/// An xterm sequence with `_` where the modifier parameter goes.
struct XtermKeyTemplate {
    template: &'static [u8],
    key: Key,
}

/// A key whose sequence comes from the terminal's terminfo entry.
struct TerminfoKey {
    code: tty_code_code,
    key: Key,
}
/// What the legacy mouse encoding adds to the button, so that it is printable.
pub const MOUSE_PARAM_BTN_OFF: u32 = 0x20;
/// What the legacy mouse encoding adds to a zero-based position.
pub const MOUSE_PARAM_POS_OFF: u32 = 0x21;
/// The button bits of a mouse report; 3 is a release.
pub const MOUSE_MASK_BUTTONS: u32 = 195;
const MOUSE_WHEEL_UP: u32 = 64;
const MOUSE_WHEEL_DOWN: u32 = 65;
const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
static RAW_KEYS: [RawKey; 102] = [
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
static XTERM_KEY_TEMPLATES: [XtermKeyTemplate; 30] = [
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
static XTERM_MODIFIERS: [KeyModifiers; 10] = [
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
static TERMINFO_KEYS: [TerminfoKey; 136] = [
    TerminfoKey {
        code: tty_code_code::TTYC_KF1,
        key: Key::F1,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF2,
        key: Key::F2,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF3,
        key: Key::F3,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF4,
        key: Key::F4,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF5,
        key: Key::F5,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF6,
        key: Key::F6,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF7,
        key: Key::F7,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF8,
        key: Key::F8,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF9,
        key: Key::F9,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF10,
        key: Key::F10,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF11,
        key: Key::F11,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF12,
        key: Key::F12,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF13,
        key: Key::F1.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF14,
        key: Key::F2.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF15,
        key: Key::F3.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF16,
        key: Key::F4.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF17,
        key: Key::F5.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF18,
        key: Key::F6.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF19,
        key: Key::F7.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF20,
        key: Key::F8.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF21,
        key: Key::F9.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF22,
        key: Key::F10.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF23,
        key: Key::F11.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF24,
        key: Key::F12.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF25,
        key: Key::F1.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF26,
        key: Key::F2.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF27,
        key: Key::F3.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF28,
        key: Key::F4.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF29,
        key: Key::F5.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF30,
        key: Key::F6.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF31,
        key: Key::F7.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF32,
        key: Key::F8.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF33,
        key: Key::F9.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF34,
        key: Key::F10.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF35,
        key: Key::F11.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF36,
        key: Key::F12.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF37,
        key: Key::F1.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF38,
        key: Key::F2.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF39,
        key: Key::F3.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF40,
        key: Key::F4.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF41,
        key: Key::F5.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF42,
        key: Key::F6.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF43,
        key: Key::F7.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF44,
        key: Key::F8.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF45,
        key: Key::F9.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF46,
        key: Key::F10.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF47,
        key: Key::F11.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF48,
        key: Key::F12.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF49,
        key: Key::F1.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF50,
        key: Key::F2.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF51,
        key: Key::F3.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF52,
        key: Key::F4.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF53,
        key: Key::F5.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF54,
        key: Key::F6.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF55,
        key: Key::F7.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF56,
        key: Key::F8.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF57,
        key: Key::F9.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF58,
        key: Key::F10.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF59,
        key: Key::F11.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF60,
        key: Key::F12.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF61,
        key: Key::F1.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::SHIFT),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF62,
        key: Key::F2.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::SHIFT),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KF63,
        key: Key::F3.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::SHIFT),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KICH1,
        key: Key::IC,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDCH1,
        key: Key::DC,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOME,
        key: Key::HOME,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND,
        key: Key::END,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNP,
        key: Key::NPAGE,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPP,
        key: Key::PPAGE,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KCBT,
        key: Key::BTAB,
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KCUU1,
        key: Key::UP.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KCUD1,
        key: Key::DOWN.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KCUB1,
        key: Key::LEFT.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KCUF1,
        key: Key::RIGHT.with_modifiers(KeyModifiers::CURSOR),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDC2,
        key: Key::DC.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDC3,
        key: Key::DC.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDC4,
        key: Key::DC.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDC5,
        key: Key::DC.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDC6,
        key: Key::DC.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDC7,
        key: Key::DC.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIND,
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDN2,
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDN3,
        key: Key::DOWN.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDN4,
        key: Key::DOWN.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDN5,
        key: Key::DOWN.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDN6,
        key: Key::DOWN.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KDN7,
        key: Key::DOWN.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND2,
        key: Key::END.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND3,
        key: Key::END.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND4,
        key: Key::END.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND5,
        key: Key::END.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND6,
        key: Key::END.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KEND7,
        key: Key::END.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOM2,
        key: Key::HOME.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOM3,
        key: Key::HOME.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOM4,
        key: Key::HOME.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOM5,
        key: Key::HOME.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOM6,
        key: Key::HOME.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KHOM7,
        key: Key::HOME.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIC2,
        key: Key::IC.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIC3,
        key: Key::IC.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIC4,
        key: Key::IC.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIC5,
        key: Key::IC.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIC6,
        key: Key::IC.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KIC7,
        key: Key::IC.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KLFT2,
        key: Key::LEFT.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KLFT3,
        key: Key::LEFT.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KLFT4,
        key: Key::LEFT.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KLFT5,
        key: Key::LEFT.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KLFT6,
        key: Key::LEFT.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KLFT7,
        key: Key::LEFT.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNXT2,
        key: Key::NPAGE.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNXT3,
        key: Key::NPAGE.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNXT4,
        key: Key::NPAGE.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNXT5,
        key: Key::NPAGE.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNXT6,
        key: Key::NPAGE.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KNXT7,
        key: Key::NPAGE.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPRV2,
        key: Key::PPAGE.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPRV3,
        key: Key::PPAGE.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPRV4,
        key: Key::PPAGE.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPRV5,
        key: Key::PPAGE.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPRV6,
        key: Key::PPAGE.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KPRV7,
        key: Key::PPAGE.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRIT2,
        key: Key::RIGHT.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRIT3,
        key: Key::RIGHT.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRIT4,
        key: Key::RIGHT.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRIT5,
        key: Key::RIGHT.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRIT6,
        key: Key::RIGHT.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRIT7,
        key: Key::RIGHT.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KRI,
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KUP2,
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KUP3,
        key: Key::UP.with_modifiers(KeyModifiers::META.union(KeyModifiers::IMPLIED_META)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KUP4,
        key: Key::UP.with_modifiers(
            KeyModifiers::SHIFT
                .union(KeyModifiers::META)
                .union(KeyModifiers::IMPLIED_META),
        ),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KUP5,
        key: Key::UP.with_modifiers(KeyModifiers::CTRL),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KUP6,
        key: Key::UP.with_modifiers(KeyModifiers::SHIFT.union(KeyModifiers::CTRL)),
    },
    TerminfoKey {
        code: tty_code_code::TTYC_KUP7,
        key: Key::UP.with_modifiers(
            KeyModifiers::META
                .union(KeyModifiers::IMPLIED_META)
                .union(KeyModifiers::CTRL),
        ),
    },
];
/// Rebuilds the tty's key table: the xterm modifier variants, the raw
/// sequences, the terminfo keys and then `user-keys`, each later sequence
/// replacing an earlier key it collides with.
pub unsafe fn tty_keys_build(tty: *mut tty) {
    let mut keys = KeyTrie::default();
    for template in &XTERM_KEY_TEMPLATES {
        for (parameter, modifiers) in XTERM_MODIFIERS
            .iter()
            .enumerate()
            .skip(2)
        {
            let digit = b'0' + parameter as u8;
            let sequence: Vec<u8> = template
                .template
                .iter()
                .map(|byte| if *byte == b'_' { digit } else { *byte })
                .collect();
            keys.add(&sequence, template.key | *modifiers);
        }
    }
    for raw in &RAW_KEYS {
        keys.add(raw.sequence, raw.key);
    }
    for terminfo in &TERMINFO_KEYS {
        let sequence = CStr::from_ptr(tty_term_string((*tty).term, terminfo.code));
        keys.add(sequence.to_bytes(), terminfo.key);
    }
    let user_keys = options_get(global_options, c"user-keys".as_ptr());
    if !user_keys.is_null() {
        for index in 0..=KEYC_NUSER {
            let item = options_array_get_index(user_keys, index);
            if !item.is_null() {
                let sequence = CStr::from_ptr(options_array_item_string(item));
                keys.add(sequence.to_bytes(), Key::from(u64::from(Key::USER) + u64::from(index)));
            }
        }
    }
    *(*tty).key_trie = keys;
}

/// Why a parser took nothing from the start of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unparsed {
    /// Not this kind of sequence, or a malformed one: the next parser tries.
    NoMatch,
    /// This kind of sequence may still arrive with more input.
    Partial,
}

/// A complete sequence of `size` bytes at the start of the input, and what
/// it said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Parsed<T> {
    pub(crate) size: usize,
    pub(crate) value: T,
}

pub(crate) type ParseResult<T> = Result<Parsed<T>, Unparsed>;

/// Checks that `input` starts with `expected`; `Partial` while it might once
/// more arrives.
fn expect_bytes(input: &[u8], expected: &[u8]) -> Result<(), Unparsed> {
    if input.starts_with(expected) {
        Ok(())
    } else if expected.starts_with(input) {
        Err(Unparsed::Partial)
    } else {
        Err(Unparsed::NoMatch)
    }
}

/// The input after `prefix`; `Partial` until a byte past it arrives, as every
/// sequence goes on after its fixed start.
fn after_prefix<'a>(input: &'a [u8], prefix: &[u8]) -> Result<&'a [u8], Unparsed> {
    expect_bytes(input, prefix)?;
    let rest = &input[prefix.len()..];
    if rest.is_empty() {
        return Err(Unparsed::Partial);
    }
    Ok(rest)
}

/// `ESC [`, a run of digits and `;`, and the final byte after the run: the
/// frame of window size reports and extended keys. C copied the run into a
/// 64-byte buffer, so the final byte must come within the first 64.
fn numeric_csi(input: &[u8]) -> ParseResult<(&[u8], u8)> {
    const LIMIT: usize = 64;
    after_prefix(input, b"\x1b[")?;
    let scanned = input
        .len()
        .min(LIMIT);
    let end = (2..scanned)
        .find(|&index| !matches!(input[index], b'0'..=b'9' | b';'))
        .unwrap_or(scanned);
    if end == input.len() {
        return Err(Unparsed::Partial);
    }
    if end == LIMIT {
        return Err(Unparsed::NoMatch);
    }
    Ok(Parsed {
        size: end + 1,
        value: (&input[2..end], input[end]),
    })
}

/// The two numbers glibc `sscanf(parameters, "<prefix>%u;%u")` reads from a
/// run of digits and `;`: each needs a digit, and anything after the second
/// is ignored.
fn scan_number_pair(parameters: &[u8], prefix: &[u8]) -> Option<(u32, u32)> {
    let rest = parameters.strip_prefix(prefix)?;
    let (first, rest) = scan_unsigned(rest)?;
    let (second, _) = scan_unsigned(rest.strip_prefix(b";")?)?;
    Some((first, second))
}

/// A `%u` over plain digits: glibc converts them with `strtoul`, which
/// saturates, and stores the low 32 bits in the `unsigned int`.
fn scan_unsigned(input: &[u8]) -> Option<(u32, &[u8])> {
    let length = input
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let (digits, rest) = input.split_at(length);
    Some((decimal_value(digits).unwrap_or(u64::MAX) as u32, rest))
}

/// The value of ASCII `digits`; `None` past `u64::MAX`.
fn decimal_value(digits: &[u8]) -> Option<u64> {
    digits
        .iter()
        .try_fold(0u64, |value, digit| {
            value
                .checked_mul(10)?
                .checked_add(u64::from(digit - b'0'))
        })
}

/// The largest string reply C copied: `char tmp[128]` less its NUL.
const REPLY_LIMIT: usize = 127;

/// An OSC or DCS reply: `prefix`, then a string ended by ST (`ESC \`) or,
/// where `bel_ends`, by BEL, within `limit` bytes. The value is the string up
/// to the terminator's last byte, so an ST leaves its ESC on the end.
fn string_reply<'a>(input: &'a [u8], prefix: &[u8], limit: usize, bel_ends: bool) -> ParseResult<&'a [u8]> {
    expect_bytes(input, prefix)?;
    for offset in 0..limit {
        let end = prefix.len() + offset;
        let Some(&byte) = input.get(end) else {
            return Err(Unparsed::Partial);
        };
        if input[end - 1] == ESC && byte == b'\\' || bel_ends && byte == BEL {
            return Ok(Parsed {
                size: end + 1,
                value: &input[prefix.len()..end],
            });
        }
    }
    Err(Unparsed::NoMatch)
}

/// The text of a string reply as C used it: without a trailing ESC and, as a
/// C string, only up to a NUL.
fn reply_text(string: &[u8]) -> &[u8] {
    until_nul(
        string
            .strip_suffix(&[ESC])
            .unwrap_or(string),
    )
}

/// Whether `input` is a proper start of the bracketed paste end sequence.
fn is_partial_paste_end(input: &[u8]) -> bool {
    const PASTE_END: &[u8] = b"\x1b[201~";
    !input.is_empty() && input.len() < PASTE_END.len() && PASTE_END.starts_with(input)
}

/// The terminal's erase character (termios VERASE), which tmux takes as
/// backspace because terminfo's `kbs` is unreliable; `None` when disabled or
/// before the tty has its termios.
fn erase_character(termios: Option<&Termios>) -> Option<cc_t> {
    let erase = termios.map_or(_POSIX_VDISABLE as cc_t, |termios| termios.control_chars[VERASE as usize]);
    (i32::from(erase) != _POSIX_VDISABLE).then_some(erase)
}

/// A key from the tty's key table, or else a UTF-8 character. Without
/// `expired`, a key that a longer sequence continues from waits for more.
unsafe fn tty_keys_lookup(tty: *mut tty, input: &[u8], expired: bool) -> ParseResult<Key> {
    let terminal = &*tty;
    let client = &*terminal.client;
    let name = LogBytes::c_str(client.name);
    crate::log_debug!(
        "{name}: next key is {} ({}) (expired={})",
        input.len(),
        LogBytes(until_nul(input)),
        i32::from(expired),
    );
    let key_trie = &*terminal.key_trie;
    if let Some((node, matched)) = key_trie.find(input)
        && let Some(key) = node.key
    {
        for link in std::iter::successors(Some(node), |link| {
            link.children
                .first()
        }) {
            let listed = link
                .key
                .unwrap_or(Key::UNKNOWN);
            crate::log_debug!("{name}: keys in list: {:#x}", u64::from(listed));
        }
        if !node
            .children
            .is_empty()
            && !expired
        {
            return Err(Unparsed::Partial);
        }
        if key.base() == Key::PASTE_START {
            (*tty).flags |= TtyFlags::BRACKET_PASTE;
        } else if key.base() == Key::PASTE_END {
            (*tty).flags &= !TtyFlags::BRACKET_PASTE;
        }
        return Ok(Parsed {
            size: matched,
            value: key,
        });
    }

    let mut character = Utf8Char::EMPTY;
    if utf8_open(&mut character, input[0]) != utf8_state::UTF8_MORE {
        return Err(Unparsed::NoMatch);
    }
    let Some(bytes) = input.get(..character.len()) else {
        return Err(if expired { Unparsed::NoMatch } else { Unparsed::Partial });
    };
    let mut state = utf8_state::UTF8_MORE;
    for &byte in &bytes[1..] {
        state = utf8_append(&mut character, byte);
    }
    let mut packed: utf8_char = 0;
    if state != utf8_state::UTF8_DONE || utf8_from_data(&character, &mut packed) != utf8_state::UTF8_DONE {
        return Err(Unparsed::NoMatch);
    }
    let key = Key::from(u64::from(packed));
    crate::log_debug!("{name}: UTF-8 key {} {:#x}", LogBytes(until_nul(character.as_bytes())), u64::from(key),);
    Ok(Parsed {
        size: character.len(),
        value: key,
    })
}

/// A window size report, to tmux's query: `CSI 8;rows;columns t` in
/// characters or `CSI 4;height;width t` in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowSizeReport {
    Characters {
        columns: u32,
        rows: u32,
    },
    Pixels {
        width: u32,
        height: u32,
    },
}

fn parse_window_size(parameters: &[u8]) -> Option<WindowSizeReport> {
    if let Some((rows, columns)) = scan_number_pair(parameters, b"8;") {
        return Some(WindowSizeReport::Characters {
            columns,
            rows,
        });
    }
    let (height, width) = scan_number_pair(parameters, b"4;")?;
    Some(WindowSizeReport::Pixels {
        width,
        height,
    })
}

/// Applies a window size report. Like C, a character size is taken as it is,
/// even 0 or one tmux cannot draw.
unsafe fn tty_keys_winsz(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    if !(*tty)
        .flags
        .contains(TtyFlags::WINSIZE_QUERY)
    {
        return Err(Unparsed::NoMatch);
    }
    let Parsed {
        size,
        value: (parameters, final_byte),
    } = numeric_csi(input)?;
    if final_byte != b't' {
        return Err(Unparsed::NoMatch);
    }
    match parse_window_size(parameters) {
        Some(WindowSizeReport::Characters {
            columns,
            rows,
        }) => {
            tty_set_size(tty, columns, rows, (*tty).xpixel, (*tty).ypixel);
        }
        Some(WindowSizeReport::Pixels {
            width,
            height,
        }) => {
            let cell_width = if width != 0 && (*tty).width != 0 {
                width / (*tty).width
            } else {
                0
            };
            let cell_height = if height != 0 && (*tty).height != 0 {
                height / (*tty).height
            } else {
                0
            };
            tty_set_size(tty, (*tty).width, (*tty).height, cell_width, cell_height);
            tty_invalidate(tty);
            (*tty).flags &= !TtyFlags::WINSIZE_QUERY;
        }
        None => {
            let terminal = &*tty;
            let client = &*terminal.client;
            crate::log_debug!(
                "{}: unrecognized window size sequence: {}",
                LogBytes::c_str(client.name),
                LogBytes(parameters),
            );
            return Err(Unparsed::NoMatch);
        }
    }
    Ok(Parsed {
        size,
        value: (),
    })
}

/// Extended key input: `CSI 27;modifiers;key ~` or `CSI key;modifiers u`,
/// with the key as a number.
unsafe fn tty_keys_extended_key(tty: *mut tty, input: &[u8]) -> ParseResult<Key> {
    let Parsed {
        size,
        value: (parameters, final_byte),
    } = numeric_csi(input)?;
    let numbers = match final_byte {
        b'~' => scan_number_pair(parameters, b"27;").map(|(modifiers, number)| (number, modifiers)),
        b'u' => scan_number_pair(parameters, b""),
        _ => None,
    };
    let (number, modifiers) = numbers.ok_or(Unparsed::NoMatch)?;
    let erase = erase_character(
        (*tty)
            .tio
            .as_ref(),
    );
    let key = extended_key(number, modifiers, erase).ok_or(Unparsed::NoMatch)?;
    let terminal = &*tty;
    let client = &*terminal.client;
    crate::log_debug!(
        "{}: extended key {} is {:x} ({})",
        LogBytes::c_str(client.name),
        LogBytes(until_nul(&input[..size])),
        u64::from(key),
        LogBytes(&key_to_string(key, true)),
    );
    Ok(Parsed {
        size,
        value: key,
    })
}

/// The key an extended key report means. `number` is a code point, or the
/// erase character for backspace; `modifiers` is one more than xterm's
/// modifier bits. `None` for a code point that is no character.
fn extended_key(number: u32, modifiers: u32, erase: Option<cc_t>) -> Option<Key> {
    let mut key = if erase.is_some_and(|erase| number == u32::from(erase)) {
        Key::BSPACE
    } else {
        Key::from(u64::from(number))
    };
    // A code point past ASCII becomes the packed character Unicode keys hold.
    if key != Key::BSPACE && u64::from(key) & !0x7f != 0 {
        let mut character = Utf8Char::EMPTY;
        let mut packed: utf8_char = 0;
        // SAFETY: both are live locals the calls write. C passed the number as
        // a wchar_t.
        let converted = unsafe {
            utf8_fromwc(number as wchar_t, &mut character) == utf8_state::UTF8_DONE
                && utf8_from_data(&character, &mut packed) == utf8_state::UTF8_DONE
        };
        if !converted {
            return None;
        }
        key = Key::from(u64::from(packed));
    }
    if let Some(bits) = modifiers.checked_sub(1) {
        if bits & 1 != 0 {
            key |= KeyModifiers::SHIFT;
        }
        // Alt (2) and Meta (8) are both Meta.
        if bits & 2 != 0 {
            key |= KeyModifiers::META | KeyModifiers::IMPLIED_META;
        }
        if bits & 4 != 0 {
            key |= KeyModifiers::CTRL;
        }
        if bits & 8 != 0 {
            key |= KeyModifiers::META | KeyModifiers::IMPLIED_META;
        }
    }
    if key.base() == Key::from_char('\t') && key.has(KeyModifiers::SHIFT) {
        key = key
            .with_base(Key::BTAB)
            .without_modifiers(KeyModifiers::SHIFT);
    }
    // Shift alone on a printable character is dropped: in mode 2 some
    // terminals report S-a as A and some as S-A, and restoring a missing
    // Shift would need the keyboard layout.
    let only_key = u64::from(key.base());
    if ((0x21..0x7f).contains(&only_key) || key.is_unicode()) && key.modifiers() == KeyModifiers::SHIFT {
        key = key.without_modifiers(KeyModifiers::SHIFT);
    }
    Some(key)
}

/// What a mouse report says, before the tty's last position is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseReport {
    Event {
        x: u32,
        y: u32,
        button: u32,
        sgr_type: u8,
        sgr_button: u32,
    },
    /// A report tmux drops: off the top-left, or a wheel release PuTTY 0.63
    /// sends by mistake for a wheel press.
    Ignored,
}

/// A mouse report: `ESC [ M` and three bytes offset to be printable (the
/// UTF-8 variant is not supported), or SGR `ESC [ <` and three numbers
/// separated by `;` and ended by `M` (press) or `m` (release).
fn parse_mouse(input: &[u8]) -> ParseResult<MouseReport> {
    let rest = after_prefix(input, b"\x1b[")?;
    match rest[0] {
        b'M' => {
            let Some(&[button, x, y]) = input.get(3..6) else {
                return Err(Unparsed::Partial);
            };
            let (button, x, y) = (u32::from(button), u32::from(x), u32::from(y));
            let value = if button < MOUSE_PARAM_BTN_OFF || x < MOUSE_PARAM_POS_OFF || y < MOUSE_PARAM_POS_OFF {
                MouseReport::Ignored
            } else {
                MouseReport::Event {
                    x: x - MOUSE_PARAM_POS_OFF,
                    y: y - MOUSE_PARAM_POS_OFF,
                    button: button - MOUSE_PARAM_BTN_OFF,
                    sgr_type: b' ',
                    sgr_button: 0,
                }
            };
            Ok(Parsed {
                size: 6,
                value,
            })
        }
        b'<' => {
            let mut size = 3;
            let (sgr_button, _) = sgr_mouse_number(input, &mut size, b";")?;
            let (x, _) = sgr_mouse_number(input, &mut size, b";")?;
            let (y, sgr_type) = sgr_mouse_number(input, &mut size, b"Mm")?;
            let wheel = matches!(sgr_button & MOUSE_MASK_BUTTONS, MOUSE_WHEEL_UP | MOUSE_WHEEL_DOWN);
            let value = if x < 1 || y < 1 || sgr_type == b'm' && wheel {
                MouseReport::Ignored
            } else {
                MouseReport::Event {
                    x: x - 1,
                    y: y - 1,
                    // A release is button 3, as in the legacy encoding.
                    button: if sgr_type == b'm' { 3 } else { sgr_button },
                    sgr_type,
                    sgr_button,
                }
            };
            Ok(Parsed {
                size,
                value,
            })
        }
        _ => Err(Unparsed::NoMatch),
    }
}

/// The number of an SGR mouse report at `*position`, and which of
/// `terminators` ended it; `*position` moves past the terminator.
fn sgr_mouse_number(input: &[u8], position: &mut usize, terminators: &[u8]) -> Result<(u32, u8), Unparsed> {
    let mut value: u32 = 0;
    loop {
        let &byte = input
            .get(*position)
            .ok_or(Unparsed::Partial)?;
        *position += 1;
        if terminators.contains(&byte) {
            return Ok((value, byte));
        }
        if !byte.is_ascii_digit() {
            return Err(Unparsed::NoMatch);
        }
        // Wraps like C: the terminal's digits are summed in an unsigned int.
        value = value
            .wrapping_mul(10)
            .wrapping_add(u32::from(byte - b'0'));
    }
}

/// A mouse report as the event it becomes, `None` for one to drop. The tty
/// remembers the event's position and button for the next report.
unsafe fn tty_keys_mouse(tty: *mut tty, input: &[u8]) -> ParseResult<Option<MouseEvent>> {
    let Parsed {
        size,
        value,
    } = parse_mouse(input)?;
    let encoding = if input[2] == b'<' { " (SGR)" } else { "" };
    let terminal = &*tty;
    let client = &*terminal.client;
    crate::log_debug!(
        "{}: mouse input{encoding}: {}",
        LogBytes::c_str(client.name),
        LogBytes(until_nul(&input[..size])),
    );
    let MouseReport::Event {
        x,
        y,
        button,
        sgr_type,
        sgr_button,
    } = value
    else {
        return Ok(Parsed {
            size,
            value: None,
        });
    };
    let event = MouseEvent {
        x,
        y,
        button,
        last_x: (*tty).mouse_last_x,
        last_y: (*tty).mouse_last_y,
        last_button: (*tty).mouse_last_b,
        sgr_type: u32::from(sgr_type),
        sgr_button,
        ..MouseEvent::default()
    };
    (*tty).mouse_last_x = x;
    (*tty).mouse_last_y = y;
    (*tty).mouse_last_b = button;
    Ok(Parsed {
        size,
        value: Some(event),
    })
}

/// The payload of an OSC 52 clipboard reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClipboardReply<'a> {
    /// The clipboard named before the data, or 0 unless exactly one was.
    selection: u8,
    /// The base64 data.
    data: &'a [u8],
}

/// An OSC 52 reply `ESC ] 52 ; selection ; data`; the value is `None` when it
/// carries no data.
fn parse_clipboard(input: &[u8]) -> ParseResult<Option<ClipboardReply<'_>>> {
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1b]52;", usize::MAX, true)?;
    // The ESC of an ST is no part of the payload; one before a BEL is.
    let payload = if input[size - 1] == BEL {
        string
    } else {
        &string[..string.len() - 1]
    };
    let selection = match payload {
        [selection, b';', ..] if *selection != b';' => *selection,
        _ => 0,
    };
    let reply = payload
        .iter()
        .position(|byte| *byte == b';')
        .map(|separator| &payload[separator + 1..])
        .filter(|data| !data.is_empty())
        .map(|data| ClipboardReply {
            selection,
            data,
        });
    Ok(Parsed {
        size,
        value: reply,
    })
}

/// A clipboard reply: answers the pane that asked, and becomes a paste buffer
/// when tmux itself asked.
unsafe fn tty_keys_clipboard(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    let Parsed {
        size,
        value: reply,
    } = parse_clipboard(input)?;
    let complete = Ok(Parsed {
        size,
        value: (),
    });
    let Some(reply) = reply else {
        return complete;
    };
    // C decoded the data as a C string, so up to a NUL, into room for all of it.
    let capacity = reply
        .data
        .len()
        .div_ceil(4)
        * 3;
    // The buffer is malloc'd because paste_add takes ownership of it; it is
    // zeroed so it can be viewed as initialised bytes.
    let decoded = xmalloc(capacity).cast::<u8>();
    ptr::write_bytes(decoded, 0, capacity);
    let target = core::slice::from_raw_parts_mut(decoded, capacity);
    let Some(length) = b64_pton(until_nul(reply.data), target) else {
        free(decoded.cast());
        return complete;
    };
    crate::log_debug!("tty_keys_clipboard: {}", LogBytes(until_nul(&target[..length])));
    let mut data = input_request_clipboard_data {
        buf: decoded,
        len: length,
        clip: reply.selection,
    };
    input_request_reply(
        (*tty).client,
        input_request_type::INPUT_REQUEST_CLIPBOARD,
        (&raw mut data).cast::<c_void>(),
    );
    if (*tty)
        .flags
        .contains(TtyFlags::OSC52_QUERY)
    {
        paste_add(ptr::null(), decoded.cast(), length);
        tty_cancel_deadline(tty, DeadlineKind::TtyClipboard);
        (*tty).flags &= !TtyFlags::OSC52_QUERY;
    } else {
        free(decoded.cast());
    }
    complete
}

/// The parameters of a device attributes reply: after `prefix`, up to the
/// first lowercase letter, which must be `c`. C copied them into 128 bytes.
fn device_attributes_reply<'a>(input: &'a [u8], prefix: &[u8]) -> ParseResult<&'a [u8]> {
    const LIMIT: usize = 128;
    let rest = after_prefix(input, prefix)?;
    let Some(end) = rest
        .iter()
        .take(LIMIT)
        .position(u8::is_ascii_lowercase)
    else {
        return Err(if rest.len() < LIMIT {
            Unparsed::Partial
        } else {
            Unparsed::NoMatch
        });
    };
    if rest[end] != b'c' {
        return Err(Unparsed::NoMatch);
    }
    Ok(Parsed {
        size: prefix.len() + end + 1,
        value: &rest[..end],
    })
}

/// The numbers of device attributes as C kept them: up to 32 `;`-separated
/// fields of what was a C string (so up to a NUL), each the `strtoul` of the
/// whole field (else 0) narrowed to a signed char.
fn device_attribute_numbers(parameters: &[u8]) -> Vec<i8> {
    until_nul(parameters)
        .split(|byte| *byte == b';')
        .take(32)
        .map(|field| strtoul_whole(field).map_or(0, |value| value as u8 as i8))
        .collect()
}

/// `strtoul(field, &end, 10)` when it converts all of `field`: white space, a
/// sign, then digits only. A value past `u64::MAX` saturates.
fn strtoul_whole(field: &[u8]) -> Option<u64> {
    let start = field
        .iter()
        .position(|byte| !is_c_space(*byte))
        .unwrap_or(field.len());
    let (negative, digits) = match &field[start..] {
        [b'-', digits @ ..] => (true, digits),
        [b'+', digits @ ..] => (false, digits),
        digits => (false, digits),
    };
    if digits.is_empty()
        || !digits
            .iter()
            .all(u8::is_ascii_digit)
    {
        return None;
    }
    Some(match decimal_value(digits) {
        None => u64::MAX,
        // Wraps like C: strtoul negates in unsigned long.
        Some(magnitude) if negative => magnitude.wrapping_neg(),
        Some(magnitude) => magnitude,
    })
}

/// A primary device attributes reply `CSI ? … c`: the conformance level
/// (61 to 65) and the features it lists.
unsafe fn tty_keys_device_attributes(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    if (*tty)
        .flags
        .contains(TtyFlags::HAVE_DA)
    {
        return Err(Unparsed::NoMatch);
    }
    let client = (*tty).client;
    let Parsed {
        size,
        value: parameters,
    } = device_attributes_reply(input, b"\x1b[?")?;
    let numbers = device_attribute_numbers(parameters);
    if (61..=65).contains(&numbers[0]) {
        for &number in &numbers[1..] {
            crate::log_debug!("{}: DA feature: {number}", LogBytes::c_str((*client).name));
            let feature = match number {
                4 => c"sixel",
                21 => c"margins",
                28 => c"rectfill",
                52 => c"clipboard",
                _ => continue,
            };
            tty_parse_client_features(client, feature.as_ptr(), c",".as_ptr());
        }
    }
    crate::log_debug!(
        "{}: received primary DA {}",
        LogBytes::c_str((*client).name),
        LogBytes(until_nul(&input[..size])),
    );
    tty_update_features(tty);
    (*tty).flags |= TtyFlags::HAVE_DA;
    Ok(Parsed {
        size,
        value: (),
    })
}

/// A secondary device attributes reply `CSI > … c`, whose first number
/// names a few terminals.
unsafe fn tty_keys_device_attributes2(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    if (*tty)
        .flags
        .contains(TtyFlags::HAVE_DA2)
    {
        return Err(Unparsed::NoMatch);
    }
    let client = (*tty).client;
    let Parsed {
        size,
        value: parameters,
    } = device_attributes_reply(input, b"\x1b[>")?;
    let terminal = match device_attribute_numbers(parameters)[0] as u8 {
        b'M' => Some(c"mintty"),
        b'T' => Some(c"tmux"),
        b'U' => Some(c"rxvt-unicode"),
        _ => None,
    };
    if let Some(terminal) = terminal {
        tty_default_features(client, terminal.as_ptr(), 0);
    }
    crate::log_debug!(
        "{}: received secondary DA {}",
        LogBytes::c_str((*client).name),
        LogBytes(until_nul(&input[..size])),
    );
    tty_update_features(tty);
    (*tty).flags |= TtyFlags::HAVE_DA2;
    Ok(Parsed {
        size,
        value: (),
    })
}

/// The version prefixes of extended device attributes replies tmux knows,
/// and the terminal each names. C compared "WezTerm " over 7 bytes, so the
/// space is not required there.
const EXTENDED_DEVICE_ATTRIBUTE_TERMINALS: [(&[u8], &CStr); 8] = [
    (b"iTerm2 ", c"iTerm2"),
    (b"tmux ", c"tmux"),
    (b"XTerm(", c"XTerm"),
    (b"mintty ", c"mintty"),
    (b"foot(", c"foot"),
    (b"WezTerm", c"WezTerm"),
    (b"ghostty ", c"ghostty"),
    (b"Rio ", c"Rio"),
];

/// An extended device attributes reply `DCS > | version ST`: the terminal's
/// name and version, which also becomes the client's terminal type.
unsafe fn tty_keys_extended_device_attributes(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    if (*tty)
        .flags
        .contains(TtyFlags::HAVE_XDA)
    {
        return Err(Unparsed::NoMatch);
    }
    let client = (*tty).client;
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1bP>|", REPLY_LIMIT, false)?;
    let version = reply_text(string);
    let terminal = EXTENDED_DEVICE_ATTRIBUTE_TERMINALS
        .iter()
        .find(|(prefix, _)| version.starts_with(prefix));
    if let Some((_, terminal)) = terminal {
        tty_default_features(client, terminal.as_ptr(), 0);
    }
    crate::log_debug!(
        "{}: received extended DA {}",
        LogBytes::c_str((*client).name),
        LogBytes(until_nul(&input[..size])),
    );
    free(
        (*client)
            .term_type
            .cast(),
    );
    (*client).term_type = xmemdup(
        version
            .as_ptr()
            .cast(),
        version.len(),
    );
    tty_update_features(tty);
    (*tty).flags |= TtyFlags::HAVE_XDA;
    Ok(Parsed {
        size,
        value: (),
    })
}

/// A reply to a foreground (OSC 10) or background (OSC 11) colour query,
/// stored in `foreground` or `background`. refresh-client passes the
/// colours of a pane; `tty` is the client's either way.
pub(crate) unsafe fn tty_keys_colours(
    tty: *mut tty,
    input: &[u8],
    foreground: &mut Option<Colour>,
    background: &mut Option<Colour>,
) -> ParseResult<()> {
    let client = (*tty).client;
    // refresh-client may pass an empty reply; C read its NUL, which matches nothing.
    if input.is_empty() {
        return Err(Unparsed::NoMatch);
    }
    let is_foreground = input.get(3) != Some(&b'1');
    let prefix: &[u8] = if is_foreground { b"\x1b]10;" } else { b"\x1b]11;" };
    let Parsed {
        size,
        value: string,
    } = string_reply(input, prefix, REPLY_LIMIT, true)?;
    let complete = Ok(Parsed {
        size,
        value: (),
    });
    let Ok(colour) = Colour::parse_x11(reply_text(string)) else {
        return complete;
    };
    let which = if is_foreground { "fg" } else { "bg" };
    let name = CString::from(colour);
    if client.is_null() {
        crate::log_debug!("{which} is {}", LogBytes(name.to_bytes()));
    } else {
        crate::log_debug!("{} {which} is {}", LogBytes::c_str((*client).name), LogBytes(name.to_bytes()),);
    }
    if is_foreground {
        *foreground = Some(colour);
        (*tty).flags &= !TtyFlags::WAIT_FOREGROUND;
    } else {
        *background = Some(colour);
        (*tty).flags &= !TtyFlags::WAIT_BACKGROUND;
    }
    complete
}

/// The index and colour of an OSC 4 reply `index;colour`: the index is C's
/// `strtol`, narrowed to an `int`, and must be 0 to 255.
fn palette_entry(text: &[u8]) -> Option<(i32, &[u8])> {
    let (value, rest) = strtol_prefix(text);
    let colour = rest.strip_prefix(b";")?;
    let index = value as i32;
    (0..=255)
        .contains(&index)
        .then_some((index, colour))
}

/// `strtol(text, &end, 10)`: the value, saturated at the `long` range, and
/// the bytes from `end`. Without digits that is 0 and all of `text`.
fn strtol_prefix(text: &[u8]) -> (i64, &[u8]) {
    let start = text
        .iter()
        .position(|byte| !is_c_space(*byte))
        .unwrap_or(text.len());
    let (negative, number) = match &text[start..] {
        [b'-', number @ ..] => (true, number),
        [b'+', number @ ..] => (false, number),
        number => (false, number),
    };
    let length = number
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return (0, text);
    }
    let (digits, rest) = number.split_at(length);
    let value = match (negative, decimal_value(digits)) {
        (false, Some(magnitude)) => i64::try_from(magnitude).unwrap_or(i64::MAX),
        (true, Some(magnitude)) => 0i64
            .checked_sub_unsigned(magnitude)
            .unwrap_or(i64::MIN),
        (false, None) => i64::MAX,
        (true, None) => i64::MIN,
    };
    (value, rest)
}

/// A palette colour reply `OSC 4 ; index ; colour`, answering the pane that
/// asked.
unsafe fn tty_keys_palette(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1b]4;", REPLY_LIMIT, true)?;
    let complete = Ok(Parsed {
        size,
        value: (),
    });
    // Unlike a lone ESC, which has no index, an empty reply is complete.
    if string.is_empty() {
        return complete;
    }
    let (index, colour) = palette_entry(reply_text(string)).ok_or(Unparsed::NoMatch)?;
    let Ok(colour) = Colour::parse_x11(colour) else {
        return complete;
    };
    let mut data = input_request_palette_data {
        idx: index,
        c: i32::from(colour),
    };
    input_request_reply(
        (*tty).client,
        input_request_type::INPUT_REQUEST_PALETTE,
        (&raw mut data).cast::<c_void>(),
    );
    complete
}

/// The status of a DECRPM reply for synchronized output (mode 2026):
/// `CSI ? 2026 ; status $ y` with a status of 0 to 4.
fn parse_sync_mode(input: &[u8]) -> ParseResult<u8> {
    const PREFIX: &[u8] = b"\x1b[?2026;";
    let rest = after_prefix(input, PREFIX)?;
    let status = rest[0];
    if !(b'0'..=b'4').contains(&status) {
        return Err(Unparsed::NoMatch);
    }
    expect_bytes(&rest[1..], b"$y")?;
    Ok(Parsed {
        size: PREFIX.len() + 3,
        value: status - b'0',
    })
}

/// A synchronized output mode report: a set or reset mode (1 to 3) means the
/// terminal has the feature.
unsafe fn tty_keys_sync(tty: *mut tty, input: &[u8]) -> ParseResult<()> {
    if (*tty)
        .flags
        .contains(TtyFlags::HAVE_SYNC)
    {
        return Err(Unparsed::NoMatch);
    }
    let client = (*tty).client;
    let Parsed {
        size,
        value: status,
    } = parse_sync_mode(input)?;
    if (1..=3).contains(&status) {
        tty_parse_client_features(client, c"sync".as_ptr(), c",".as_ptr());
        tty_update_features(tty);
    }
    crate::log_debug!(
        "{}: received DECRPM {}",
        LogBytes::c_str((*client).name),
        LogBytes(until_nul(&input[..size])),
    );
    (*tty).flags |= TtyFlags::HAVE_SYNC;
    Ok(Parsed {
        size,
        value: (),
    })
}

/// What the start of the tty's input comes to.
enum NextKey {
    /// `size` bytes are one key, `Key::UNKNOWN` for a reply already handled;
    /// a mouse key comes with its event.
    Complete {
        size: usize,
        key: Key,
        mouse: MouseEvent,
    },
    /// `size` bytes are a mouse report to drop.
    Discard {
        size: usize,
    },
    /// The input may be the start of a longer sequence.
    Partial,
}

impl NextKey {
    /// `size` bytes of `key`, which carries no mouse event.
    fn key(size: usize, key: Key) -> Self {
        Self::Complete {
            size,
            key,
            mouse: MouseEvent::default(),
        }
    }

    /// A reply parser's outcome; `None` when the input is no such reply.
    fn from_reply(result: ParseResult<()>) -> Option<Self> {
        match result {
            Ok(Parsed {
                size,
                ..
            }) => Some(Self::key(size, Key::UNKNOWN)),
            Err(Unparsed::Partial) => Some(Self::Partial),
            Err(Unparsed::NoMatch) => None,
        }
    }
}

/// The replies to tmux's queries and the sequences carrying values, tried in
/// C's order; `None` when the input starts with none of them.
unsafe fn tty_keys_special(tty: *mut tty, input: &[u8]) -> Option<NextKey> {
    let client = (*tty).client;
    let query_reply = NextKey::from_reply(tty_keys_clipboard(tty, input))
        .or_else(|| NextKey::from_reply(tty_keys_sync(tty, input)))
        .or_else(|| NextKey::from_reply(tty_keys_device_attributes(tty, input)))
        .or_else(|| NextKey::from_reply(tty_keys_device_attributes2(tty, input)))
        .or_else(|| NextKey::from_reply(tty_keys_extended_device_attributes(tty, input)));
    if query_reply.is_some() {
        return query_reply;
    }

    let previous_background = (*tty).bg;
    let (mut foreground, mut background) = ((*tty).fg, (*tty).bg);
    let colours = tty_keys_colours(tty, input, &mut foreground, &mut background);
    ((*tty).fg, (*tty).bg) = (foreground, background);
    if let Some(next) = NextKey::from_reply(colours) {
        // C did this for a partial reply too.
        if (*tty).bg != previous_background {
            server_client_update_theme_colours(client);
        }
        session_theme_changed((*client).session);
        return Some(next);
    }
    if let Some(next) = NextKey::from_reply(tty_keys_palette(tty, input)) {
        return Some(next);
    }

    match tty_keys_mouse(tty, input) {
        Ok(Parsed {
            size,
            value: Some(mouse),
        }) => {
            return Some(NextKey::Complete {
                size,
                key: Key::MOUSE,
                mouse,
            });
        }
        Ok(Parsed {
            size,
            value: None,
        }) => {
            return Some(NextKey::Discard {
                size,
            });
        }
        Err(Unparsed::Partial) => return Some(NextKey::Partial),
        Err(Unparsed::NoMatch) => {}
    }
    match tty_keys_extended_key(tty, input) {
        Ok(Parsed {
            size,
            value: key,
        }) => return Some(NextKey::key(size, key)),
        Err(Unparsed::Partial) => return Some(NextKey::Partial),
        Err(Unparsed::NoMatch) => {}
    }
    NextKey::from_reply(tty_keys_winsz(tty, input))
}

/// The first key of `input` when it is no reply: a key from the table, such
/// a key after an ESC (Meta), or else the first byte or two as they are.
unsafe fn tty_keys_plain(tty: *mut tty, input: &[u8], expired: bool) -> NextKey {
    match tty_keys_lookup(tty, input, expired) {
        Ok(Parsed {
            size,
            value: key,
        }) => return NextKey::key(size, key),
        Err(Unparsed::Partial) => return NextKey::Partial,
        Err(Unparsed::NoMatch) => {}
    }
    if input[0] == ESC && input.len() > 1 {
        match tty_keys_lookup(tty, &input[1..], expired) {
            // An xterm sequence that implies Meta has its own escape, so this
            // is Escape then that key: ESC ESC [1;3D is Escape and M-Left.
            Ok(Parsed {
                value: key,
                ..
            }) if key.has(KeyModifiers::IMPLIED_META) => {
                return NextKey::key(1, Key::from_char('\u{1b}'));
            }
            Ok(Parsed {
                size,
                value: key,
            }) => {
                return NextKey::key(size + 1, key | KeyModifiers::META);
            }
            Err(Unparsed::Partial) => return NextKey::Partial,
            Err(Unparsed::NoMatch) => {}
        }
    }
    // Partial neither with nor without the escape, so the bytes go through
    // even before the key timer expires.
    let (size, key) = if input[0] == ESC && input.len() > 1 {
        (2, Key::from(u64::from(input[1])) | KeyModifiers::META)
    } else {
        (1, Key::from(u64::from(input[0])))
    };
    let terminal = &*tty;
    let client = &*terminal.client;
    let client_name = CStr::from_ptr(client.name).to_bytes();
    let erase = erase_character(
        (*tty)
            .tio
            .as_ref(),
    );
    NextKey::key(size, byte_key(key, erase, client_name))
}

/// A byte key as tmux names it: NUL is C-Space, the `erase` character is
/// BSpace, and other C0 codes without a key of their own are Ctrl keys, with
/// A to Z lowercased (so ^A is C-a). `client_name` is for the log.
fn byte_key(key: Key, erase: Option<cc_t>, client_name: &[u8]) -> Key {
    let mut key = key;
    let meta = key.modifiers() & KeyModifiers::META;
    if key.base() == c0_control::C0_NUL.key() {
        key = Key::from_char(' ') | KeyModifiers::CTRL | meta;
    }
    if let Some(erase) = erase {
        let name = LogBytes(client_name);
        let erase = Key::from(u64::from(erase));
        if key == erase {
            crate::log_debug!("{name}: key {:#x} is BSpace", u64::from(key));
            key = Key::BSPACE;
        }
        if key == erase | KeyModifiers::META {
            crate::log_debug!("{name}: key {:#x} is M-BSpace", u64::from(key));
            key = Key::BSPACE | KeyModifiers::META;
        }
    }
    let only_key = u64::from(key.base());
    let own_key = [c0_control::C0_HT, c0_control::C0_CR, c0_control::C0_ESC]
        .iter()
        .any(|control| only_key == u64::from(control.key()));
    if only_key < 0x20 && !own_key {
        let mut character = only_key | 0x40;
        if (u64::from(b'A')..=u64::from(b'Z')).contains(&character) {
            character |= 0x20;
        }
        key = Key::from(character) | KeyModifiers::CTRL | (key.modifiers() & KeyModifiers::META);
    }
    key
}

/// Whether the key timer of a partial key has expired. A timer not yet
/// running starts: `escape-time` (at least 1ms), or at least 500ms while a
/// paste end may be arriving or a query is outstanding.
unsafe fn tty_keys_timer_expired(tty: *mut tty, input: &[u8]) -> bool {
    if (*tty)
        .flags
        .contains(TtyFlags::KEY_TIMER)
    {
        let terminal = &*tty;
        return terminal
            .native
            .key_expired;
    }
    let client = (*tty).client;
    let name = LogBytes::c_str((*client).name);
    // C keeps escape-time in an int: the low 32 bits of the option number.
    let mut delay = options_get_number(global_options, c"escape-time".as_ptr()) as i32;
    if delay == 0 {
        delay = 1;
    }
    if (*tty)
        .flags
        .contains(TtyFlags::BRACKET_PASTE)
        && is_partial_paste_end(input)
    {
        crate::log_debug!("{name}: increasing delay (partial paste end)");
        delay = delay.max(500);
    }
    let waiting = (*tty)
        .flags
        .intersects(TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND)
        || (*tty)
            .flags
            .intersects(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
        || !(*tty)
            .flags
            .contains(TtyFlags::ALL_REQUESTS)
        || !(*client)
            .input_requests
            .tqh_first
            .is_null();
    if waiting {
        crate::log_debug!("{name}: increasing delay (active query)");
        delay = delay.max(500);
    }
    tty_arm_deadline(tty, DeadlineKind::TtyKey, std::time::Duration::from_millis(delay as u64));
    (*tty).flags |= TtyFlags::KEY_TIMER;
    false
}

/// Handles `key`, read from `sequence`: focus changes update the client, and
/// any key but a handled reply goes to it.
unsafe fn tty_keys_dispatch(tty: *mut tty, sequence: &[u8], key: Key, mouse: MouseEvent) {
    let client = (*tty).client;
    crate::log_debug!(
        "{}: complete key {} {:#x}",
        LogBytes::c_str((*client).name),
        LogBytes(until_nul(sequence)),
        u64::from(key),
    );
    tty_cancel_deadline(tty, DeadlineKind::TtyKey);
    (*tty).flags &= !TtyFlags::KEY_TIMER;
    if key == Key::FOCUS_OUT {
        (*client).flags &= !(CLIENT_FOCUSED as u64);
        let client_ref = &*client;
        let session = &*client_ref.session;
        let current = &*session.current();
        window_update_focus(current.window());
        events_fire_client(c"client-focus-out".as_ptr(), client);
    } else if key == Key::FOCUS_IN {
        (*client).flags |= CLIENT_FOCUSED as u64;
        events_fire_client(c"client-focus-in".as_ptr(), client);
        let client_ref = &*client;
        let session = &*client_ref.session;
        let current = &*session.current();
        window_update_focus(current.window());
    }
    if key == Key::UNKNOWN {
        return;
    }
    // The event and its copy of the bytes are malloc'd: the client keeps and
    // frees them when it takes the key.
    let event = xcalloc(1, size_of::<key_event>()).cast::<key_event>();
    (*event).key = key;
    (*event).m = mouse;
    (*event).buf = xmalloc(sequence.len()).cast();
    (*event).len = sequence.len();
    ptr::copy_nonoverlapping(
        sequence.as_ptr(),
        (*event)
            .buf
            .cast(),
        sequence.len(),
    );
    if server_client_handle_key(client, event) == 0 {
        free(
            (*event)
                .buf
                .cast(),
        );
        free(event.cast());
    }
}

/// Appends `bytes` from the client terminal and handles every key they
/// complete. A refused allocation leaves the input as it was.
pub(crate) unsafe fn tty_keys_feed(
    tty: *mut tty,
    bytes: &[u8],
) -> Result<(), std::collections::TryReserveError> {
    let terminal = &mut *tty;
    terminal
        .input
        .try_reserve(bytes.len())?;
    terminal
        .input
        .extend_from_slice(bytes);
    while tty_keys_next(tty) {}
    Ok(())
}

/// Takes the first key or reply off the tty's input and handles it. Returns
/// whether something was taken: `false` once the input is empty or must wait
/// for more.
pub unsafe fn tty_keys_next(tty: *mut tty) -> bool {
    // Nothing below touches the input buffer until its bytes are drained.
    let terminal = &*tty;
    let input_buffer = &*terminal.input;
    let input = core::slice::from_raw_parts(input_buffer.as_ptr(), input_buffer.len());
    if input.is_empty() {
        return false;
    }
    let client = &*terminal.client;
    let name = LogBytes::c_str(client.name);
    crate::log_debug!("{name}: keys are {} ({})", input.len(), LogBytes(until_nul(input)));

    // Step 1: replies and value-carrying sequences, else plain keys.
    let mut next = match tty_keys_special(tty, input) {
        Some(next) => next,
        None => tty_keys_plain(tty, input, false),
    };
    // Step 2: a partial sequence waits for the key timer; once it has expired
    // the input is read as plain keys, which no longer wait.
    let size = loop {
        match next {
            NextKey::Complete {
                size,
                key,
                mouse,
            } => {
                tty_keys_dispatch(tty, &input[..size], key, mouse);
                break size;
            }
            NextKey::Discard {
                size,
            } => {
                crate::log_debug!(
                    "{name}: discard key {} {:#x}",
                    LogBytes(until_nul(&input[..size])),
                    u64::from(Key::MOUSE),
                );
                break size;
            }
            NextKey::Partial => {
                crate::log_debug!("{name}: partial key {}", LogBytes(until_nul(input)));
                if !tty_keys_timer_expired(tty, input) {
                    return false;
                }
                next = tty_keys_plain(tty, input, true);
            }
        }
    };
    let terminal = &mut *tty;
    terminal
        .input
        .drain(..size);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::client;
    use std::mem::MaybeUninit;

    /// Run `tty_keys_mouse` on `bytes` for a terminal whose previous report was
    /// button 1 pressed at (4,7).
    fn parse_mouse_event(bytes: &[u8]) -> ParseResult<Option<MouseEvent>> {
        // The parser only reads the client's name, for its log line.
        let mut client_storage = Box::new(MaybeUninit::<client>::zeroed());
        let client = client_storage.as_mut_ptr();
        let mut terminal = tty::new();
        unsafe {
            (*client).name = c"mouse-test"
                .as_ptr()
                .cast_mut();
            terminal.client = client;
            terminal.mouse_last_x = 4;
            terminal.mouse_last_y = 7;
            terminal.mouse_last_b = 0;
            let result = tty_keys_mouse(&raw mut terminal, bytes);
            if let Ok(Parsed {
                value: Some(event),
                ..
            }) = result
            {
                assert_eq!(
                    (terminal.mouse_last_x, terminal.mouse_last_y),
                    (event.x, event.y),
                    "the report becomes the terminal's last position"
                );
            }
            result
        }
    }

    #[test]
    fn default_event_is_the_zeroed_c_event() {
        // Containers holding an event are still zero-filled by xcalloc, so the
        // two must agree.
        let zeroed = unsafe { MaybeUninit::<MouseEvent>::zeroed().assume_init() };
        assert_eq!(MouseEvent::default(), zeroed);
        assert!(!zeroed.valid);
        assert_eq!(zeroed.pane_id, 0);
    }

    #[test]
    fn legacy_report_fills_position_and_button() {
        // Button 3 (value 2) at column 10, row 5, each offset by the X10 bias.
        let event = MouseEvent {
            x: 10,
            y: 5,
            button: 2,
            last_x: 4,
            last_y: 7,
            last_button: 0,
            sgr_type: ' ' as u32,
            ..MouseEvent::default()
        };
        assert_eq!(
            parse_mouse_event(b"\x1b[M\x22\x2b\x26"),
            Ok(Parsed {
                size: 6,
                value: Some(event)
            })
        );
    }

    #[test]
    fn sgr_release_keeps_the_sent_button_apart() {
        let bytes = b"\x1b[<2;11;6m";
        let event = MouseEvent {
            x: 10,
            y: 5,
            // A release is button 3 in the legacy encoding; the SGR button
            // survives separately.
            button: 3,
            sgr_type: 'm' as u32,
            sgr_button: 2,
            last_x: 4,
            last_y: 7,
            last_button: 0,
            ..MouseEvent::default()
        };
        assert_eq!(
            parse_mouse_event(bytes),
            Ok(Parsed {
                size: bytes.len(),
                value: Some(event)
            })
        );
    }

    mod replies {
        //! The reply parsers on cases whose C results a differential run
        //! recorded, and on hostile input.

        use super::super::*;
        use crate::app::server_client::client;
        use std::mem::MaybeUninit;

        /// Every truncation of each prefix, and each prefix followed by every
        /// string of up to `tail` bytes of `alphabet`.
        fn sequences(prefixes: &[&[u8]], alphabet: &[u8], tail: usize) -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            for prefix in prefixes {
                for end in 1..=prefix.len() {
                    out.push(prefix[..end].to_vec());
                }
                let mut level = vec![prefix.to_vec()];
                for _ in 0..tail {
                    let next: Vec<Vec<u8>> = level
                        .iter()
                        .flat_map(|stem| {
                            alphabet
                                .iter()
                                .map(move |byte| [stem.as_slice(), &[*byte]].concat())
                        })
                        .collect();
                    out.extend(
                        next.iter()
                            .cloned(),
                    );
                    level = next;
                }
            }
            out
        }

        fn complete<T>(size: usize, value: T) -> ParseResult<T> {
            Ok(Parsed {
                size,
                value,
            })
        }

        #[test]
        fn window_sizes_keep_the_c_number_rules() {
            assert_eq!(numeric_csi(b"\x1b[8;24;80t"), complete(10, (b"8;24;80".as_slice(), b't')));
            assert_eq!(
                parse_window_size(b"8;24;80"),
                Some(WindowSizeReport::Characters {
                    columns: 80,
                    rows: 24
                })
            );
            // `%u` keeps the low 32 bits, and saturates past u64::MAX first.
            assert_eq!(
                parse_window_size(b"8;4294967296;7"),
                Some(WindowSizeReport::Characters {
                    columns: 7,
                    rows: 0
                })
            );
            assert_eq!(
                parse_window_size(b"8;99999999999999999999;1"),
                Some(WindowSizeReport::Characters {
                    columns: 1,
                    rows: u32::MAX
                })
            );
            assert_eq!(
                parse_window_size(b"4;600;800;9"),
                Some(WindowSizeReport::Pixels {
                    width: 800,
                    height: 600
                })
            );
            assert_eq!(parse_window_size(b"8;24"), None);
            assert_eq!(parse_window_size(b"08;1;1"), None);
            // The final byte must come within C's 64-byte copy.
            let digits = |count: usize| [b"\x1b[".as_slice(), &b"1".repeat(count)].concat();
            assert_eq!(numeric_csi(&[digits(61), b"t".to_vec()].concat()).map(|parsed| parsed.size), Ok(64));
            assert_eq!(numeric_csi(&[digits(62), b"t".to_vec()].concat()), Err(Unparsed::NoMatch));
            assert_eq!(numeric_csi(&digits(62)), Err(Unparsed::Partial));
        }

        #[test]
        fn extended_keys_keep_the_c_rules() {
            let control_a = Key::from_char('a') | KeyModifiers::CTRL;
            assert_eq!(extended_key(97, 5, None), Some(control_a));
            assert_eq!(extended_key(9, 2, None), Some(Key::BTAB));
            assert_eq!(extended_key(65, 2, None), Some(Key::from_char('A')));
            assert_eq!(extended_key(0x7f, 1, Some(0x7f)), Some(Key::BSPACE));
            assert_eq!(extended_key(0x11_0000, 1, None), None);
            let mut client = Box::new(MaybeUninit::<client>::zeroed());
            let mut terminal = tty::new();
            unsafe {
                (*client.as_mut_ptr()).name = c"extended".as_ptr();
                terminal.client = client.as_mut_ptr();
                // The key number keeps its low 32 bits: 2^32 + 97 is `a`.
                assert_eq!(
                    tty_keys_extended_key(&raw mut terminal, b"\x1b[27;5;4294967393~"),
                    complete(18, control_a)
                );
                assert_eq!(tty_keys_extended_key(&raw mut terminal, b"\x1b[97;5x"), Err(Unparsed::NoMatch));
            }
        }

        #[test]
        fn hostile_mouse_reports_wrap_like_c() {
            // An overlong SGR number wraps in an unsigned int.
            let Ok(Parsed {
                value: MouseReport::Event {
                    button,
                    ..
                },
                ..
            }) = parse_mouse(b"\x1b[<4294967296;1;1M")
            else {
                panic!("an SGR report")
            };
            assert_eq!(button, 0);
            // Off the top-left, a wheel release, and a legacy byte below the offset.
            for ignored in [b"\x1b[<0;0;5M".as_slice(), b"\x1b[<64;3;3m", b"\x1b[M\x1f!!"] {
                assert_eq!(parse_mouse(ignored), complete(ignored.len(), MouseReport::Ignored));
            }
            assert_eq!(parse_mouse(b"\x1b[<1;x"), Err(Unparsed::NoMatch));
        }

        #[test]
        fn device_attributes_keep_the_c_number_rules() {
            assert_eq!(device_attributes_reply(b"\x1b[?64;4c", b"\x1b[?"), complete(8, b"64;4".as_slice()));
            assert_eq!(device_attributes_reply(b"\x1b[?64;4x", b"\x1b[?"), Err(Unparsed::NoMatch));
            let long = |count: usize| [b"\x1b[?".as_slice(), &b"1".repeat(count)].concat();
            assert_eq!(device_attributes_reply(&long(127), b"\x1b[?"), Err(Unparsed::Partial));
            assert_eq!(device_attributes_reply(&long(128), b"\x1b[?"), Err(Unparsed::NoMatch));
            // strtoul negates and saturates; the store keeps a signed low byte.
            assert_eq!(
                device_attribute_numbers(b"64;-4;300;x;;18446744073709551616; 5"),
                vec![64, -4, 44, 0, 0, -1, 5]
            );
            assert_eq!(device_attribute_numbers(b"1\x002"), vec![1]);
            assert_eq!(device_attribute_numbers(&b"1;".repeat(40)).len(), 32);
        }

        #[test]
        fn string_replies_keep_the_c_limits() {
            let colour = |body: &[u8], end: &[u8]| [b"\x1b]11;".as_slice(), body, end].concat();
            assert_eq!(
                string_reply(&colour(&b"x".repeat(126), b"\x07"), b"\x1b]11;", REPLY_LIMIT, true)
                    .map(|parsed| parsed.size),
                Ok(132)
            );
            assert_eq!(
                string_reply(&colour(&b"x".repeat(127), b"\x07"), b"\x1b]11;", REPLY_LIMIT, true),
                Err(Unparsed::NoMatch)
            );
            assert_eq!(
                string_reply(&colour(&b"x".repeat(126), b""), b"\x1b]11;", REPLY_LIMIT, true),
                Err(Unparsed::Partial)
            );
            assert_eq!(reply_text(b"rgb:1/2/3\x1b"), b"rgb:1/2/3");
            assert_eq!(reply_text(b"ab\x00cd\x1b"), b"ab");
            let version = |text: &[u8]| {
                EXTENDED_DEVICE_ATTRIBUTE_TERMINALS
                    .iter()
                    .position(|(prefix, _)| text.starts_with(prefix))
            };
            assert_eq!(version(b"WezTermX"), Some(5));
            assert_eq!(version(b"ghostty"), None);
        }

        #[test]
        fn clipboard_and_palette_keep_the_c_rules() {
            let reply = |selection, data| {
                Some(ClipboardReply {
                    selection,
                    data,
                })
            };
            assert_eq!(parse_clipboard(b"\x1b]52;c;QUJD\x1b\\"), complete(13, reply(b'c', b"QUJD".as_slice())));
            // An ESC before a BEL stays in the data.
            assert_eq!(
                parse_clipboard(b"\x1b]52;;QUJD\x1b\x07"),
                complete(12, reply(0, b"QUJD\x1b".as_slice()))
            );
            assert_eq!(parse_clipboard(b"\x1b]52;cp;QUJD\x07"), complete(13, reply(0, b"QUJD".as_slice())));
            assert_eq!(parse_clipboard(b"\x1b]52;c\x07"), complete(7, None));
            // strtol saturates at the long range and the int keeps its low 32 bits.
            assert_eq!(palette_entry(b"4294967296;red"), Some((0, b"red".as_slice())));
            assert_eq!(palette_entry(b"-9223372036854775809;x"), Some((0, b"x".as_slice())));
            assert_eq!(palette_entry(b" +7;x"), Some((7, b"x".as_slice())));
            assert_eq!(palette_entry(b";x"), Some((0, b"x".as_slice())));
            assert_eq!(palette_entry(b"256;x"), None);
            assert_eq!(palette_entry(b"-1;x"), None);
            assert_eq!(palette_entry(b"x;y"), None);
        }

        #[test]
        fn sync_mode_and_paste_end() {
            assert_eq!(parse_sync_mode(b"\x1b[?2026;2$y"), complete(11, 2));
            assert_eq!(parse_sync_mode(b"\x1b[?2026;5$y"), Err(Unparsed::NoMatch));
            assert_eq!(parse_sync_mode(b"\x1b[?2026;2$"), Err(Unparsed::Partial));
            assert!(is_partial_paste_end(b"\x1b[20"));
            assert!(!is_partial_paste_end(b"\x1b[201~"));
            assert!(!is_partial_paste_end(b""));
        }

        #[test]
        fn every_split_of_a_reply_waits_for_the_rest() {
            let parsers: [(&[u8], fn(&[u8]) -> Result<usize, Unparsed>); 9] = [
                (b"\x1b[8;24;80t", |input| numeric_csi(input).map(|parsed| parsed.size)),
                (b"\x1b[27;5;97~", |input| numeric_csi(input).map(|parsed| parsed.size)),
                (b"\x1b[M !!", |input| parse_mouse(input).map(|parsed| parsed.size)),
                (b"\x1b[<0;1;1M", |input| parse_mouse(input).map(|parsed| parsed.size)),
                (b"\x1b]52;c;QUJD\x07", |input| parse_clipboard(input).map(|parsed| parsed.size)),
                (b"\x1b]52;c;QUJD\x1b\\", |input| parse_clipboard(input).map(|parsed| parsed.size)),
                (b"\x1b[?64;4c", |input| device_attributes_reply(input, b"\x1b[?").map(|parsed| parsed.size)),
                (b"\x1b]11;rgb:0/0/0\x1b\\", |input| {
                    string_reply(input, b"\x1b]11;", REPLY_LIMIT, true).map(|parsed| parsed.size)
                }),
                (b"\x1b[?2026;2$y", |input| parse_sync_mode(input).map(|parsed| parsed.size)),
            ];
            for (reply, parse) in parsers {
                for cut in 1..reply.len() {
                    assert_eq!(parse(&reply[..cut]), Err(Unparsed::Partial), "{:?}", &reply[..cut]);
                }
                assert_eq!(parse(reply), Ok(reply.len()));
            }
        }

        #[test]
        fn malformed_input_never_panics() {
            let alphabet = b"\x00\x1b[]P>|?<Mm;09ct~u\x07\\\xff";
            for input in sequences(&[b""], alphabet, 4)
                .iter()
                .filter(|input| !input.is_empty())
            {
                let _ = numeric_csi(input).map(|parsed| {
                    let (parameters, _) = parsed.value;
                    (parse_window_size(parameters), scan_number_pair(parameters, b""))
                });
                let _ = parse_mouse(input);
                let _ = parse_clipboard(input);
                let _ = device_attributes_reply(input, b"\x1b[?")
                    .map(|parsed| device_attribute_numbers(parsed.value));
                let _ = string_reply(input, b"\x1b]4;", REPLY_LIMIT, true)
                    .map(|parsed| palette_entry(reply_text(parsed.value)));
                let _ = string_reply(input, b"\x1b]52;", usize::MAX, true);
                let _ = parse_sync_mode(input);
                let _ = strtol_prefix(input);
                let _ = strtoul_whole(input);
            }
        }
    }

    mod key_lookup_snapshot {
        //! What a terminal's key table resolves: every sequence it stores (the
        //! built-in tables, the terminfo keys of a few descriptions and
        //! `user-keys`) with each prefix, a trailing byte and a meta prefix,
        //! looked up both before and after the escape timer expires.
        //!
        //! The transcript hash was recorded from the C-shaped `tty_key` tree
        //! before its representation changed.

        use std::collections::BTreeSet;
        use std::ffi::{CStr, CString, c_char};
        use std::fmt::Write as _;
        use std::mem::MaybeUninit;

        use crate::app::server::tests::message::global_options_guard;
        use crate::app::server_client::client;
        use crate::config::options::{
            options_array_set, options_create, options_default, options_free, options_search,
        };
        use crate::environment::{environ_create, environ_free};
        use crate::terminal::tty_term::{TermCaps, tty_term_create};

        use super::super::*;

        /// The FNV-1a hash of the transcript the C-shaped `tty_key` tree produced.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 8_092_608_366_465_148_312;

        /// Set to a file path to keep the transcript for inspection.
        const TRANSCRIPT_ENV: &str = "SOMA_TTY_KEYS_SNAPSHOT_TRANSCRIPT";

        const XTERM_KEYS: &[&[u8]] = &[
            b"kf1=\x1bOP",
            b"kf2=\x1bOQ",
            b"kf5=\x1b[15~",
            b"kf13=\x1b[1;2P",
            b"kf63=\x1b[1;4R",
            b"kcuu1=\x1bOA",
            b"kcud1=\x1bOB",
            b"kcuf1=\x1bOC",
            b"kcub1=\x1bOD",
            b"khome=\x1bOH",
            b"kend=\x1bOF",
            b"kich1=\x1b[2~",
            b"kdch1=\x1b[3~",
            b"knp=\x1b[6~",
            b"kpp=\x1b[5~",
            b"kcbt=\x1b[Z",
            b"kUP=\x1b[1;2A",
            b"kUP5=\x1b[1;5A",
            b"kLFT=\x1b[1;2D",
            b"kri=\x1b[1;2A",
            b"kind=\x1b[1;2B",
        ];

        const RXVT_KEYS: &[&[u8]] = &[
            b"kf1=\x1b[11~",
            b"kf2=\x1b[12~",
            b"khome=\x1b[7~",
            b"kend=\x1b[8~",
            b"kcuu1=\x1b[A",
            b"kcud1=\x1b[B",
            b"kUP=\x1b[a",
            b"kDC=\x1b[3$",
            b"kcbt=\x1b[Z",
        ];

        /// Terminfo keys that collide with the built-in tables in every way the
        /// tree distinguishes.
        const COLLIDING_KEYS: &[&[u8]] = &[
            // ESC alone becomes a key that longer sequences continue from.
            b"kf1=\x1b",
            // An interior node of the xterm keys.
            b"kf2=\x1b[1;5",
            // Extends a stored leaf.
            b"kf3=\x1b[1;5AB",
            b"kf4=x",
            b"kf5=\xc3\xa9",
            // The same sequence as a built-in key, added later.
            b"kf6=\x1b[1;5A",
            b"kf7=\x1bOP",
        ];

        const USER_KEYS: [&CStr; 5] = [
            // An xterm key.
            c"\x1b[1;5A",
            // Extends the terminfo leaf `kf1`.
            c"\x1bOPx",
            // An interior node.
            c"\x1b[",
            c"zz",
            // The same sequence again, at a later index.
            c"\x1b[1;5A",
        ];

        const EXTRA_PROBES: &[&[u8]] = &[
            b"\x1b",
            b"\x1b\x1b",
            b"\x1b\x1bOA",
            b"\x1bO",
            b"\x1b[",
            b"\x1b[1;",
            b"\x1b[200~",
            b"\x1b[201~",
            b"\xc3\xa9",
            b"\xc3",
            b"\xe2\x82",
            b"\xff",
            b"a",
            b"\x7f",
            b"\x00",
        ];

        fn escaped(bytes: &[u8]) -> String {
            bytes
                .iter()
                .flat_map(|byte| std::ascii::escape_default(*byte))
                .map(char::from)
                .collect()
        }

        struct Terminal {
            client: Box<MaybeUninit<client>>,
            tty: Box<tty>,
            term: *mut TermCaps,
        }

        impl Terminal {
            /// A client terminal with the description `name` has, and its keys built.
            unsafe fn open(name: &CStr, keys: &[&[u8]]) -> Self {
                let mut client_storage = Box::new(MaybeUninit::<client>::zeroed());
                let client = client_storage.as_mut_ptr();
                let mut tty = Box::new(tty::new());
                let capabilities: Vec<CString> = [b"clear=\x1b[H\x1b[2J".as_slice(), b"cup=\x1b[%i%p1%d;%p2%dH"]
                    .iter()
                    .chain(keys)
                    .map(|value| CString::new(*value).unwrap())
                    .collect();
                let mut pointers: Vec<*mut c_char> = capabilities
                    .iter()
                    .map(|value| {
                        value
                            .as_ptr()
                            .cast_mut()
                    })
                    .collect();
                unsafe {
                    (*client).name = c"keys".as_ptr();
                    (*client).environ = environ_create();
                    tty.client = client;
                    let term = tty_term_create(
                        &raw mut *tty,
                        name.as_ptr()
                            .cast_mut(),
                        pointers.as_mut_ptr(),
                        pointers.len() as u32,
                    )
                    .expect("the corpus terminal supports clear and cup");
                    tty.term = term;
                    tty_keys_build(&raw mut *tty);
                    Self {
                        client: client_storage,
                        tty,
                        term,
                    }
                }
            }

            fn tty(&mut self) -> *mut tty {
                &raw mut *self.tty
            }
        }

        impl Drop for Terminal {
            fn drop(&mut self) {
                unsafe {
                    // SAFETY: `tty_term_create` made the description with `Box::into_raw`.
                    drop(Box::from_raw(self.term));
                    environ_free(
                        (*self
                            .client
                            .as_mut_ptr())
                        .environ,
                    );
                }
            }
        }

        /// Every sequence the table stores a key for, in byte order.
        unsafe fn stored_keys(tty: *mut tty) -> Vec<(Vec<u8>, Key)> {
            fn walk(nodes: &[KeyTrieNode], prefix: &mut Vec<u8>, out: &mut Vec<(Vec<u8>, Key)>) {
                for node in nodes {
                    prefix.push(node.byte);
                    if let Some(key) = node.key {
                        out.push((prefix.clone(), key));
                    }
                    walk(&node.children, prefix, out);
                    prefix.pop();
                }
            }
            let mut out = Vec::new();
            // SAFETY: callers keep the terminal and its key trie alive for this traversal.
            let terminal = unsafe { &*tty };
            walk(
                &terminal
                    .key_trie
                    .roots,
                &mut Vec::new(),
                &mut out,
            );
            out.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
            });
            out
        }

        /// The table lookup `tty_keys_lookup` starts from: the bytes matched,
        /// whether longer sequences continue, and the keys its "keys in list"
        /// log line walks.
        unsafe fn describe_find(tty: *mut tty, bytes: &[u8]) -> String {
            // SAFETY: callers keep the terminal and its key trie alive for this lookup.
            let terminal = unsafe { &*tty };
            let Some((node, size)) = terminal
                .key_trie
                .find(bytes)
            else {
                return "none".into();
            };
            let chain: Vec<String> = std::iter::successors(Some(node), |link| {
                link.children
                    .first()
            })
            .map(|link| {
                format!(
                    "{:#x}",
                    u64::from(
                        link.key
                            .unwrap_or(Key::UNKNOWN)
                    )
                )
            })
            .collect();
            format!(
                "size={size} more={} chain=[{}]",
                !node
                    .children
                    .is_empty(),
                chain.join(",")
            )
        }

        /// One `tty_keys_lookup` call, starting with bracketed paste `pasting`.
        unsafe fn describe_next(tty: *mut tty, bytes: &[u8], expired: bool, pasting: bool) -> String {
            unsafe {
                if pasting {
                    (*tty).flags |= TtyFlags::BRACKET_PASTE;
                } else {
                    (*tty).flags &= !TtyFlags::BRACKET_PASTE;
                }
                let result = tty_keys_lookup(tty, bytes, expired);
                let pasting = (*tty)
                    .flags
                    .contains(TtyFlags::BRACKET_PASTE);
                // The transcript keeps C's result codes: 0, 1 and -1.
                match result {
                    Ok(Parsed {
                        size,
                        value: key,
                    }) => {
                        format!("key={:#x} size={size} paste={pasting}", u64::from(key))
                    }
                    Err(Unparsed::Partial) => format!("partial paste={pasting}"),
                    Err(Unparsed::NoMatch) => format!("-1 paste={pasting}"),
                }
            }
        }

        unsafe fn render(out: &mut String, label: &str, terminal: &mut Terminal, extra: &[&[u8]]) {
            let tty = terminal.tty();
            let stored = unsafe { stored_keys(tty) };
            let _ = writeln!(out, "== {label}: {} keys ==", stored.len());
            let mut probes = BTreeSet::new();
            for (sequence, key) in &stored {
                let _ = writeln!(out, "{} -> {:#x}", escaped(sequence), u64::from(*key));
                for end in 1..=sequence.len() {
                    probes.insert(sequence[..end].to_vec());
                }
                for suffix in [b"x".as_slice(), b"\x1b", b"A"] {
                    probes.insert([sequence.as_slice(), suffix].concat());
                }
                probes.insert([b"\x1b".as_slice(), sequence].concat());
            }
            probes.extend(
                EXTRA_PROBES
                    .iter()
                    .chain(extra)
                    .map(|probe| probe.to_vec()),
            );
            for probe in &probes {
                unsafe {
                    let _ = writeln!(
                        out,
                        "{}: find {} | live {} | expired {}",
                        escaped(probe),
                        describe_find(tty, probe),
                        describe_next(tty, probe, false, false),
                        describe_next(tty, probe, true, true),
                    );
                }
            }
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // FNV-1a mix is modular by definition.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        #[test]
        fn lookup_transcript_matches_the_c_shaped_tree() {
            let _guard = global_options_guard();
            let mut transcript = String::new();
            unsafe {
                assert!(global_options.is_null(), "another test left server options behind");
                global_options = options_create(None);
                for name in [c"terminal-overrides", c"terminal-features"] {
                    assert!(!options_default(global_options, options_search(name.as_ptr())).is_null());
                }

                let cases: [(&CStr, &[&[u8]]); 3] = [
                    (c"xterm-256color", XTERM_KEYS),
                    (c"rxvt-unicode-256color", RXVT_KEYS),
                    (c"snap-colliding", COLLIDING_KEYS),
                ];
                let mut terminals = Vec::new();
                for (name, keys) in cases {
                    let mut terminal = Terminal::open(name, keys);
                    render(
                        &mut transcript,
                        name.to_str()
                            .unwrap(),
                        &mut terminal,
                        &[],
                    );
                    terminals.push(terminal);
                }

                // `user-keys` changes rebuild the table of an open terminal.
                let user_keys = options_default(global_options, options_search(c"user-keys".as_ptr()));
                for (index, value) in USER_KEYS
                    .iter()
                    .enumerate()
                {
                    let index = CString::new(index.to_string()).unwrap();
                    options_array_set(user_keys, &index, value, false).unwrap();
                }
                let user_probes: Vec<&[u8]> = USER_KEYS
                    .iter()
                    .map(|value| value.to_bytes())
                    .collect();
                let terminal = &mut terminals[0];
                tty_keys_build(terminal.tty());
                render(&mut transcript, "xterm-256color with user-keys", terminal, &user_probes);

                drop(terminals);
                options_free(global_options);
                global_options = ptr::null_mut();
            }

            if let Some(path) = std::env::var_os(TRANSCRIPT_ENV) {
                std::fs::write(path, &transcript).expect("failed to write the transcript");
            }
            assert_eq!(
                fnv1a(transcript.as_bytes()),
                EXPECTED_TRANSCRIPT_HASH,
                "key lookup transcript changed; set {TRANSCRIPT_ENV} to inspect it",
            );
        }
    }
}
