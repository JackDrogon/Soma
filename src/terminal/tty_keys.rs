//! Decoding what a client terminal sends: keys, mouse reports and the replies
//! to tmux's own queries.

use core::ffi::CStr;
use std::ffi::CString;

use bstr::BString;
use mouse_button::{BUTTON_MASK, WHEEL_DOWN, WHEEL_UP};
use rustix::termios::{SpecialCodeIndex, Termios};

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server_client::{ClientView, KeyEvent, TtyClientUpdate, server_client_handle_key};
use crate::config::key_string::{C0Control, KEYC_NUSER, Key, KeyModifiers};
use crate::mux::model::ClientKey;
use crate::mux::{PaneId, SessionId, WindowId};
use crate::platform::base64::b64_pton;
use crate::platform::is_c_space;
use crate::runtime::deadline::DeadlineKind;
use crate::terminal::colour::Colour;
use crate::terminal::input::{InputReply, input_request_reply};
use crate::terminal::tty::{Tty, TtyClient, TtyClientHandle, TtyCode, TtyFlags, TtyOutputCommand};
use crate::terminal::utf8::{Utf8Char, Utf8DecodeStatus, Utf8State, until_nul};

/// One mouse report from the client terminal, and where the server resolved it.
///
/// `tty_keys_mouse` fills the coordinates and buttons from the terminal's
/// sequence; `server_client_check_mouse` then records the status line layout,
/// the window view offset and the session, window and pane under the pointer.
/// The default value is the all-zero event C code built with `memset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    /// Set once the server has resolved this event as mouse input; key events
    /// carry an event that is not valid.
    pub valid: bool,
    /// The event came from a double-click timeout and must not be passed on to
    /// the pane.
    pub ignore: bool,
    /// The mouse key the server resolved the event to.
    pub key: Key,
    /// First status line row, absent when the client shows no status line.
    pub status_at: Option<u32>,
    pub status_lines: u32,
    pub x: u32,
    pub y: u32,
    /// Button and modifier bits in the terminal's encoding (see `mouse_button`).
    pub button: u32,
    /// Position and button of the previous report from this terminal.
    pub last_x: u32,
    pub last_y: u32,
    pub last_button: u32,
    /// Top-left of the window area this client shows, from `Tty::viewport`.
    pub offset_x: u32,
    pub offset_y: u32,
    pub session_id: Option<SessionId>,
    pub window_id: Option<WindowId>,
    pub pane_id: Option<PaneId>,
    /// SGR final byte (`M` press, `m` release), absent for other encodings.
    pub sgr_type: Option<u8>,
    /// Button bits as the SGR sequence sent them, before release rewriting.
    pub sgr_button: u32,
}

impl Default for MouseEvent {
    fn default() -> Self {
        // C zero-initialized unresolved events; absence is only recorded during resolution.
        Self {
            valid: false,
            ignore: false,
            key: Key::from(0),
            status_at: Some(0),
            status_lines: 0,
            x: 0,
            y: 0,
            button: 0,
            last_x: 0,
            last_y: 0,
            last_button: 0,
            offset_x: 0,
            offset_y: 0,
            session_id: Some(SessionId::new(0)),
            window_id: Some(WindowId::new(0)),
            pane_id: Some(PaneId::new(0)),
            sgr_type: Some(0),
            sgr_button: 0,
        }
    }
}

impl MouseEvent {
    /// The bottom boundary used by mouse routing; wrapped rows from undersized terminals remain offscreen.
    pub(crate) fn bottom_status_row(&self) -> Option<u32> {
        // C tested this row as a positive signed int, unlike status range hit testing.
        self.status_at
            .filter(|&row| (1..=i32::MAX as u32).contains(&row))
    }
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
    fn add(&mut self, utf8: &Utf8State, sequence: &[u8], key: Key) {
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
            LogBytes(&key.name(utf8, true)),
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
    code: TtyCode,
    key: Key,
}
/// What the legacy mouse encoding adds to the button, so that it is printable.
pub const MOUSE_PARAM_BTN_OFF: u32 = 0x20;
/// What the legacy mouse encoding adds to a zero-based position.
pub const MOUSE_PARAM_POS_OFF: u32 = 0x21;
/// Raw terminal button values and masks, shared by decoding, routing and forwarding.
pub(crate) mod mouse_button {
    pub(crate) const BUTTON_MASK: u32 = 195;
    pub(crate) const SHIFT: u32 = 4;
    pub(crate) const META: u32 = 8;
    pub(crate) const CTRL: u32 = 16;
    pub(crate) const DRAG: u32 = 32;
    pub(crate) const MODIFIERS: u32 = SHIFT | META | CTRL;
    pub(crate) const WHEEL_UP: u32 = 64;
    pub(crate) const WHEEL_DOWN: u32 = 65;
    pub(crate) const LEFT: u32 = 0;
    pub(crate) const MIDDLE: u32 = 1;
    pub(crate) const RIGHT: u32 = 2;
    pub(crate) const BUTTON_6: u32 = 66;
    pub(crate) const BUTTON_7: u32 = 67;
    pub(crate) const BUTTON_8: u32 = 128;
    pub(crate) const BUTTON_9: u32 = 129;
    pub(crate) const BUTTON_10: u32 = 130;
    pub(crate) const BUTTON_11: u32 = 131;
}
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
/// Rebuilds the tty's key table: the xterm modifier variants, the raw
/// sequences, the terminfo keys and then `user-keys`, each later sequence
/// replacing an earlier key it collides with.
pub(crate) fn tty_keys_build(core: &crate::app::core::CoreState, terminal: &mut Tty) {
    terminal.replace_key_trie(KeyTrie::for_terminal(core, terminal.term()));
}

impl KeyTrie {
    /// Prepares the complete key table before the terminal is installed in its client.
    pub(crate) fn for_terminal(core: &CoreState, term: &crate::terminal::tty_term::TermCaps) -> Self {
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
                keys.add(core.utf8(), &sequence, template.key | *modifiers);
            }
        }
        for raw in &RAW_KEYS {
            keys.add(core.utf8(), raw.sequence, raw.key);
        }
        for terminfo in &TERMINFO_KEYS {
            let sequence = term.string(terminfo.code);
            keys.add(core.utf8(), sequence.to_bytes(), terminfo.key);
        }
        let user_keys = core
            .global_options()
            .borrow()
            .array_items(b"user-keys");
        for (key, sequence) in user_keys {
            let crate::config::options::ArrayKey::Index(index) = key else {
                continue;
            };
            if index <= KEYC_NUSER {
                keys.add(core.utf8(), &sequence, Key::from(u64::from(Key::USER) + u64::from(index)));
            }
        }
        keys
    }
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

/// The signed, whitespace-prefixed `%u` form used by external control flags.
pub(crate) fn scan_unsigned_prefix(input: &[u8]) -> Option<u32> {
    let start = input
        .iter()
        .position(|byte| !is_c_space(*byte))?;
    let (negative, digits) = match &input[start..] {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        rest => (false, rest),
    };
    let length = digits
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let value = match decimal_value(&digits[..length]) {
        None => u64::MAX,
        // glibc negates representable external negative values before narrowing to unsigned int.
        Some(value) if negative => value.wrapping_neg(),
        Some(value) => value,
    };
    Some(value as u32)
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
fn erase_character(termios: Option<&Termios>) -> Option<u8> {
    let erase = termios?.special_codes[SpecialCodeIndex::VERASE];
    (erase != 0).then_some(erase)
}

/// A key from the tty's key table, or else a UTF-8 character. Without
/// `expired`, a key that a longer sequence continues from waits for more.
fn tty_keys_lookup(
    utf8: &Utf8State,
    key_trie: &KeyTrie,
    flags: &mut TtyFlags,
    input: &[u8],
    expired: bool,
    client_name: &[u8],
) -> ParseResult<Key> {
    let name = LogBytes(client_name);
    crate::log_debug!(
        "{name}: next key is {} ({}) (expired={})",
        input.len(),
        LogBytes(until_nul(input)),
        i32::from(expired),
        name = name,
    );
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
            crate::log_debug!("{name}: keys in list: {:#x}", u64::from(listed), name = name);
        }
        if !node
            .children
            .is_empty()
            && !expired
        {
            return Err(Unparsed::Partial);
        }
        if key.base() == Key::PASTE_START {
            *flags |= TtyFlags::BRACKET_PASTE;
        } else if key.base() == Key::PASTE_END {
            *flags &= !TtyFlags::BRACKET_PASTE;
        }
        return Ok(Parsed {
            size: matched,
            value: key,
        });
    }

    let mut character = Utf8Char::EMPTY;
    if character.open(input[0]) != Utf8DecodeStatus::UTF8_MORE {
        return Err(Unparsed::NoMatch);
    }
    let Some(bytes) = input.get(..character.len()) else {
        return Err(if expired { Unparsed::NoMatch } else { Unparsed::Partial });
    };
    let mut state = Utf8DecodeStatus::UTF8_MORE;
    for &byte in &bytes[1..] {
        state = character.append(utf8, byte);
    }
    // Only a complete character may be packed: an invalid one has no usable width.
    if state != Utf8DecodeStatus::UTF8_DONE {
        return Err(Unparsed::NoMatch);
    }
    let (packed_state, packed) = utf8.pack_or_blank(&character);
    if packed_state != Utf8DecodeStatus::UTF8_DONE {
        return Err(Unparsed::NoMatch);
    }
    let key = Key::from(u64::from(packed));
    crate::log_debug!(
        "{name}: UTF-8 key {} {:#x}",
        LogBytes(until_nul(character.as_bytes())),
        u64::from(key),
        name = name
    );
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
fn apply_window_size_report(terminal: &mut Tty, input: &[u8], client_name: &[u8]) -> ParseResult<bool> {
    if !terminal
        .flags()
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
    let invalidate = match parse_window_size(parameters) {
        Some(WindowSizeReport::Characters {
            columns,
            rows,
        }) => {
            terminal.set_size(
                crate::geometry::Size {
                    width: columns,
                    height: rows,
                },
                terminal.cell_pixels(),
            );
            false
        }
        Some(WindowSizeReport::Pixels {
            width,
            height,
        }) => {
            let cells = terminal.size();
            let cell_width = if width != 0 && cells.width != 0 {
                width / cells.width
            } else {
                0
            };
            let cell_height = if height != 0 && cells.height != 0 {
                height / cells.height
            } else {
                0
            };
            terminal.set_size(
                cells,
                crate::geometry::Size {
                    width: cell_width,
                    height: cell_height,
                },
            );
            terminal.remove_flags(TtyFlags::WINSIZE_QUERY);
            true
        }
        None => {
            crate::log_debug!(
                "{}: unrecognized window size sequence: {}",
                LogBytes(client_name),
                LogBytes(parameters),
            );
            return Err(Unparsed::NoMatch);
        }
    };
    Ok(Parsed {
        size,
        value: invalidate,
    })
}

/// Extended key input: `CSI 27;modifiers;key ~` or `CSI key;modifiers u`,
/// with the key as a number.
fn tty_keys_extended_key(
    utf8: &Utf8State,
    terminal: &Tty,
    input: &[u8],
    client_name: &[u8],
) -> ParseResult<Key> {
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
    let erase = erase_character(terminal.saved_termios());
    let key = extended_key(utf8, number, modifiers, erase).ok_or(Unparsed::NoMatch)?;
    crate::log_debug!(
        "{}: extended key {} is {:x} ({})",
        LogBytes(client_name),
        LogBytes(until_nul(&input[..size])),
        u64::from(key),
        LogBytes(&key.name(utf8, true)),
    );
    Ok(Parsed {
        size,
        value: key,
    })
}

/// The key an extended key report means. `number` is a code point, or the
/// erase character for backspace; `modifiers` is one more than xterm's
/// modifier bits. `None` for a code point that is no character.
fn extended_key(utf8: &Utf8State, number: u32, modifiers: u32, erase: Option<u8>) -> Option<Key> {
    let mut key = if erase.is_some_and(|erase| number == u32::from(erase)) {
        Key::BSPACE
    } else {
        Key::from(u64::from(number))
    };
    // A code point past ASCII becomes the packed character Unicode keys hold.
    if key != Key::BSPACE && u64::from(key) & !0x7f != 0 {
        let character = Utf8Char::from_wide(utf8, number)?;
        let (state, packed) = utf8.pack_or_blank(&character);
        (state == Utf8DecodeStatus::UTF8_DONE).then_some(())?;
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
        sgr_type: Option<u8>,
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
                    sgr_type: None,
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
            let wheel = matches!(sgr_button & BUTTON_MASK, WHEEL_UP | WHEEL_DOWN);
            let value = if x < 1 || y < 1 || sgr_type == b'm' && wheel {
                MouseReport::Ignored
            } else {
                MouseReport::Event {
                    x: x - 1,
                    y: y - 1,
                    // A release is button 3, as in the legacy encoding.
                    button: if sgr_type == b'm' { 3 } else { sgr_button },
                    sgr_type: Some(sgr_type),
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
fn tty_keys_mouse(
    last_x: &mut u32,
    last_y: &mut u32,
    last_button: &mut u32,
    input: &[u8],
    client_name: &[u8],
    report: Parsed<MouseReport>,
) -> Parsed<Option<MouseEvent>> {
    let Parsed {
        size,
        value,
    } = report;
    let encoding = if input[2] == b'<' { " (SGR)" } else { "" };
    crate::log_debug!(
        "{}: mouse input{encoding}: {}",
        LogBytes(client_name),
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
        return Parsed {
            size,
            value: None,
        };
    };
    let event = MouseEvent {
        x,
        y,
        button,
        last_x: *last_x,
        last_y: *last_y,
        last_button: *last_button,
        sgr_type,
        sgr_button,
        ..MouseEvent::default()
    };
    *last_x = x;
    *last_y = y;
    *last_button = button;
    Parsed {
        size,
        value: Some(event),
    }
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

/// Decodes an OSC 52 reply before any request callback can inspect terminal input.
fn tty_keys_clipboard(input: &[u8]) -> ParseResult<ReplyAction> {
    let Parsed {
        size,
        value: reply,
    } = parse_clipboard(input)?;
    let Some(reply) = reply else {
        return Ok(Parsed {
            size,
            value: ReplyAction::None,
        });
    };
    // C decoded the data as a C string, so up to a NUL, into room for all of it.
    let capacity = reply
        .data
        .len()
        .div_ceil(4)
        * 3;
    // The shared decoder requires initialized output storage.
    let mut decoded = vec![0; capacity];
    let Some(length) = b64_pton(until_nul(reply.data), &mut decoded) else {
        return Ok(Parsed {
            size,
            value: ReplyAction::None,
        });
    };
    decoded.truncate(length);
    crate::log_debug!("tty_keys_clipboard: {}", LogBytes(until_nul(&decoded)));
    Ok(Parsed {
        size,
        value: ReplyAction::Clipboard {
            bytes: decoded,
            selection: reply.selection,
        },
    })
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
fn tty_keys_device_attributes(flags: TtyFlags, client: TtyClientHandle, input: &[u8]) -> ParseResult<TtyFlags> {
    if flags.contains(TtyFlags::HAVE_DA) {
        return Err(Unparsed::NoMatch);
    }
    let client_name = client.read(|client| {
        client
            .name()
            .to_vec()
    });
    let Parsed {
        size,
        value: parameters,
    } = device_attributes_reply(input, b"\x1b[?")?;
    let numbers = device_attribute_numbers(parameters);
    if (61..=65).contains(&numbers[0]) {
        for &number in &numbers[1..] {
            crate::log_debug!("{}: DA feature: {number}", LogBytes(&client_name));
            let feature = match number {
                4 => b"sixel".as_slice(),
                21 => b"margins",
                28 => b"rectfill",
                52 => b"clipboard",
                _ => continue,
            };
            client.add_features(feature);
        }
    }
    crate::log_debug!("{}: received primary DA {}", LogBytes(&client_name), LogBytes(until_nul(&input[..size])),);
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_DA,
    })
}

/// A secondary device attributes reply `CSI > … c`, whose first number
/// names a few terminals.
fn tty_keys_device_attributes2(flags: TtyFlags, client: TtyClientHandle, input: &[u8]) -> ParseResult<TtyFlags> {
    if flags.contains(TtyFlags::HAVE_DA2) {
        return Err(Unparsed::NoMatch);
    }
    let client_name = client.read(|client| {
        client
            .name()
            .to_vec()
    });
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
        client.default_features(terminal.to_bytes(), 0);
    }
    crate::log_debug!(
        "{}: received secondary DA {}",
        LogBytes(&client_name),
        LogBytes(until_nul(&input[..size])),
    );
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_DA2,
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
fn tty_keys_extended_device_attributes(
    flags: TtyFlags,
    client: TtyClientHandle,
    input: &[u8],
) -> ParseResult<TtyFlags> {
    if flags.contains(TtyFlags::HAVE_XDA) {
        return Err(Unparsed::NoMatch);
    }
    let client_name = client.read(|client| {
        client
            .name()
            .to_vec()
    });
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1bP>|", REPLY_LIMIT, false)?;
    let version = reply_text(string);
    let terminal = EXTENDED_DEVICE_ATTRIBUTE_TERMINALS
        .iter()
        .find(|(prefix, _)| version.starts_with(prefix));
    if let Some((_, terminal)) = terminal {
        client.default_features(terminal.to_bytes(), 0);
    }
    crate::log_debug!(
        "{}: received extended DA {}",
        LogBytes(&client_name),
        LogBytes(until_nul(&input[..size])),
    );
    client.update(|client| client.set_term_type(BString::from(version)));
    Ok(Parsed {
        size,
        value: TtyFlags::HAVE_XDA,
    })
}

/// A reply to a foreground (OSC 10) or background (OSC 11) colour query,
/// stored in `foreground` or `background`. refresh-client passes the colours of a pane;
/// `flags` always belong to the client's terminal, and `client_name` is only used for logging.
pub(crate) fn tty_keys_colours(
    flags: &mut TtyFlags,
    input: &[u8],
    foreground: &mut Option<Colour>,
    background: &mut Option<Colour>,
    client_name: Option<&[u8]>,
) -> ParseResult<()> {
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
    if let Some(client_name) = client_name {
        crate::log_debug!("{} {which} is {}", LogBytes(client_name), LogBytes(name.to_bytes()),);
    } else {
        crate::log_debug!("{which} is {}", LogBytes(name.to_bytes()));
    }
    if is_foreground {
        *foreground = Some(colour);
        *flags &= !TtyFlags::WAIT_FOREGROUND;
    } else {
        *background = Some(colour);
        *flags &= !TtyFlags::WAIT_BACKGROUND;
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
fn tty_keys_palette(input: &[u8]) -> ParseResult<ReplyAction> {
    let Parsed {
        size,
        value: string,
    } = string_reply(input, b"\x1b]4;", REPLY_LIMIT, true)?;
    let complete = Ok(Parsed {
        size,
        value: ReplyAction::None,
    });
    // Unlike a lone ESC, which has no index, an empty reply is complete.
    if string.is_empty() {
        return complete;
    }
    let (index, colour) = palette_entry(reply_text(string)).ok_or(Unparsed::NoMatch)?;
    let Ok(colour) = Colour::parse_x11(colour) else {
        return complete;
    };
    Ok(Parsed {
        size,
        value: ReplyAction::Palette {
            index,
            colour,
        },
    })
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
fn tty_keys_sync(flags: TtyFlags, client: TtyClientHandle, input: &[u8]) -> ParseResult<bool> {
    if flags.contains(TtyFlags::HAVE_SYNC) {
        return Err(Unparsed::NoMatch);
    }
    let client_name = client.read(|client| {
        client
            .name()
            .to_vec()
    });
    let Parsed {
        size,
        value: status,
    } = parse_sync_mode(input)?;
    let supported = (1..=3).contains(&status);
    if supported {
        client.add_features(b"sync");
    }
    crate::log_debug!("{}: received DECRPM {}", LogBytes(&client_name), LogBytes(until_nul(&input[..size])),);
    Ok(Parsed {
        size,
        value: supported,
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
    fn from_reply<T>(result: ParseResult<T>) -> Option<Self> {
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

#[derive(Clone, Copy)]
enum ReplyKind {
    Sync,
    Primary,
    Secondary,
    Extended,
    Size,
}

/// Bounded feature/size replies outlive the input borrow without a heap allocation.
struct ReplyBytes {
    bytes: [u8; REPLY_LIMIT + 8],
    len: usize,
}

impl ReplyBytes {
    fn capture(input: &[u8]) -> Self {
        Self {
            // Prefixes and terminators fit the eight bytes beyond the reply parser's payload limit.
            bytes: std::array::from_fn(|index| {
                input
                    .get(index)
                    .copied()
                    .unwrap_or(0)
            }),
            len: input.len(),
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// Effects leave the input borrow before request callbacks, feature output or notifications run.
enum ReplyAction {
    None,
    Clipboard {
        bytes: Vec<u8>,
        selection: u8,
    },
    Sequence {
        kind: ReplyKind,
        flags: TtyFlags,
        bytes: ReplyBytes,
    },
    Colours {
        flags: TtyFlags,
        foreground: Option<Colour>,
        background: Option<Colour>,
    },
    Palette {
        index: i32,
        colour: Colour,
    },
    Mouse {
        x: u32,
        y: u32,
        button: u32,
    },
}

impl ReplyAction {
    fn parsed(result: ParseResult<Self>) -> Option<(NextKey, Self)> {
        match result {
            Ok(Parsed {
                size,
                value,
            }) => Some((NextKey::key(size, Key::UNKNOWN), value)),
            Err(Unparsed::Partial) => Some((NextKey::Partial, Self::None)),
            Err(Unparsed::NoMatch) => None,
        }
    }

    fn sequence<T>(
        kind: ReplyKind,
        flags: TtyFlags,
        input: &[u8],
        result: ParseResult<T>,
    ) -> Option<(NextKey, Self)> {
        Self::parsed(result.map(|parsed| Parsed {
            size: parsed.size,
            value: Self::Sequence {
                kind,
                flags,
                bytes: ReplyBytes::capture(&input[..parsed.size]),
            },
        }))
    }
}

/// Tries replies and value-carrying sequences in C's order without re-entering the registry.
fn tty_keys_special(
    utf8: &Utf8State,
    tty: &Tty,
    input: &[u8],
    client_name: &[u8],
) -> Option<(NextKey, ReplyAction)> {
    if let Some(next) = ReplyAction::parsed(tty_keys_clipboard(input)) {
        return Some(next);
    }
    let flags = tty.flags();
    if !flags.contains(TtyFlags::HAVE_SYNC)
        && let Some(next) = ReplyAction::sequence(ReplyKind::Sync, flags, input, parse_sync_mode(input))
    {
        return Some(next);
    }
    for (received, kind, prefix) in [
        (TtyFlags::HAVE_DA, ReplyKind::Primary, b"\x1b[?".as_slice()),
        (TtyFlags::HAVE_DA2, ReplyKind::Secondary, b"\x1b[>"),
    ] {
        if !flags.contains(received)
            && let Some(next) = ReplyAction::sequence(kind, flags, input, device_attributes_reply(input, prefix))
        {
            return Some(next);
        }
    }
    if !flags.contains(TtyFlags::HAVE_XDA)
        && let Some(next) = ReplyAction::sequence(
            ReplyKind::Extended,
            flags,
            input,
            string_reply(input, b"\x1bP>|", REPLY_LIMIT, false),
        )
    {
        return Some(next);
    }
    let mut flags = flags;
    let (mut foreground, mut background) = tty.reported_colours();
    let colours = tty_keys_colours(&mut flags, input, &mut foreground, &mut background, Some(client_name));
    if let Some(next) = NextKey::from_reply(colours) {
        // C updates the session theme for a partial colour reply too.
        return Some((
            next,
            ReplyAction::Colours {
                flags,
                foreground,
                background,
            },
        ));
    }
    if let Some(next) = ReplyAction::parsed(tty_keys_palette(input)) {
        return Some(next);
    }
    let (mut x, mut y, mut button) = tty.last_mouse();
    let mouse =
        parse_mouse(input).map(|report| tty_keys_mouse(&mut x, &mut y, &mut button, input, client_name, report));
    match mouse {
        Ok(Parsed {
            size,
            value,
        }) => {
            let next = match value {
                Some(mouse) => NextKey::Complete {
                    size,
                    key: Key::MOUSE,
                    mouse,
                },
                None => NextKey::Discard {
                    size,
                },
            };
            return Some((
                next,
                ReplyAction::Mouse {
                    x,
                    y,
                    button,
                },
            ));
        }
        Err(Unparsed::Partial) => return Some((NextKey::Partial, ReplyAction::None)),
        Err(Unparsed::NoMatch) => {}
    }
    match tty_keys_extended_key(utf8, tty, input, client_name) {
        Ok(Parsed {
            size,
            value,
        }) => return Some((NextKey::key(size, value), ReplyAction::None)),
        Err(Unparsed::Partial) => return Some((NextKey::Partial, ReplyAction::None)),
        Err(Unparsed::NoMatch) => {}
    }
    if !tty
        .flags()
        .contains(TtyFlags::WINSIZE_QUERY)
    {
        return None;
    }
    let size = numeric_csi(input).and_then(|parsed| {
        if parsed
            .value
            .1
            != b't'
            || parse_window_size(
                parsed
                    .value
                    .0,
            )
            .is_none()
        {
            return Err(Unparsed::NoMatch);
        }
        Ok(parsed)
    });
    ReplyAction::sequence(ReplyKind::Size, flags, input, size)
}

/// The first key of `input` when it is no reply: a key from the table, such
/// a key after an ESC (Meta), or else the first byte or two as they are.
fn tty_keys_plain(
    utf8: &Utf8State,
    key_trie: &KeyTrie,
    flags: &mut TtyFlags,
    erase: Option<u8>,
    input: &[u8],
    expired: bool,
    client_name: &[u8],
) -> NextKey {
    match tty_keys_lookup(utf8, key_trie, flags, input, expired, client_name) {
        Ok(Parsed {
            size,
            value: key,
        }) => return NextKey::key(size, key),
        Err(Unparsed::Partial) => return NextKey::Partial,
        Err(Unparsed::NoMatch) => {}
    }
    if input[0] == ESC && input.len() > 1 {
        match tty_keys_lookup(utf8, key_trie, flags, &input[1..], expired, client_name) {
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
    NextKey::key(size, byte_key(key, erase, client_name))
}

/// A byte key as tmux names it: NUL is C-Space, the `erase` character is
/// BSpace, and other C0 codes without a key of their own are Ctrl keys, with
/// A to Z lowercased (so ^A is C-a). `client_name` is for the log.
fn byte_key(key: Key, erase: Option<u8>, client_name: &[u8]) -> Key {
    let mut key = key;
    let meta = key.modifiers() & KeyModifiers::META;
    if key.base() == C0Control::C0_NUL.key() {
        key = Key::from_char(' ') | KeyModifiers::CTRL | meta;
    }
    if let Some(erase) = erase {
        let name = LogBytes(client_name);
        let erase = Key::from(u64::from(erase));
        if key == erase {
            crate::log_debug!("{name}: key {:#x} is BSpace", u64::from(key), name = name);
            key = Key::BSPACE;
        }
        if key == erase | KeyModifiers::META {
            crate::log_debug!("{name}: key {:#x} is M-BSpace", u64::from(key), name = name);
            key = Key::BSPACE | KeyModifiers::META;
        }
    }
    let only_key = u64::from(key.base());
    let own_key = [C0Control::C0_HT, C0Control::C0_CR, C0Control::C0_ESC]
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
fn tty_keys_timer_expired(
    terminal: &mut Tty,
    core: &crate::app::core::CoreState,
    input: &[u8],
    client_name: &[u8],
    input_requests_pending: bool,
    escape_time: i32,
) -> bool {
    if terminal
        .flags()
        .contains(TtyFlags::KEY_TIMER)
    {
        return terminal
            .native()
            .key_expired();
    }
    let name = LogBytes(client_name);
    // C keeps escape-time in an int: the low 32 bits of the option number.
    let mut delay = escape_time;
    if delay == 0 {
        delay = 1;
    }
    if terminal
        .flags()
        .contains(TtyFlags::BRACKET_PASTE)
        && is_partial_paste_end(input)
    {
        crate::log_debug!("{name}: increasing delay (partial paste end)", name = name);
        delay = delay.max(500);
    }
    let flags = terminal.flags();
    let waiting = flags.intersects(TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND)
        || flags.intersects(TtyFlags::OSC52_QUERY | TtyFlags::WINSIZE_QUERY)
        || !flags.contains(TtyFlags::ALL_REQUESTS)
        || input_requests_pending;
    if waiting {
        crate::log_debug!("{name}: increasing delay (active query)", name = name);
        delay = delay.max(500);
    }
    terminal.arm_deadline(core, DeadlineKind::TtyKey, std::time::Duration::from_millis(delay as u64));
    terminal.insert_flags(TtyFlags::KEY_TIMER);
    false
}

/// Handles `key`, read from `sequence`: focus changes update the client, and
/// any key but a handled reply goes to it.
/// Decodes one registered terminal without retaining its input borrow across dispatch.
pub(crate) struct TtyKeys<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> TtyKeys<'a> {
    pub(crate) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Commits focus reports and routes decoded keys before their input bytes are drained.
    fn dispatch(&self, event: KeyEvent) {
        let key = event.key;
        if key == Key::FOCUS_OUT {
            ClientView::new(self.core, self.client).update_from_tty(TtyClientUpdate::FocusOut);
        } else if key == Key::FOCUS_IN {
            ClientView::new(self.core, self.client).update_from_tty(TtyClientUpdate::FocusIn);
        }
        if key == Key::UNKNOWN {
            return;
        }
        let _ = server_client_handle_key(self.core, self.client, event, None);
    }

    fn reply(&self, action: ReplyAction) {
        let core = self.core;
        let key = self.client;
        match action {
            ReplyAction::None => {}
            ReplyAction::Clipboard {
                bytes,
                selection,
            } => {
                input_request_reply(
                    core,
                    key,
                    InputReply::Clipboard {
                        bytes: &bytes,
                        selection,
                    },
                );
                let queried = core.with_registry(|registry| {
                    let Some(client) = registry.client(key) else {
                        return false;
                    };
                    let tty = client.tty();
                    tty.flags()
                        .contains(TtyFlags::OSC52_QUERY)
                });
                if queried {
                    crate::app::paste::paste_add_bytes(core, None, bytes);
                    core.with_registry_mut(|registry| {
                        if let Some(client) = registry.client_mut(key) {
                            let tty = client.tty_mut();
                            tty.cancel_deadline(core, DeadlineKind::TtyClipboard);
                            tty.remove_flags(TtyFlags::OSC52_QUERY);
                        }
                    });
                }
            }
            ReplyAction::Palette {
                index,
                colour,
            } => {
                input_request_reply(
                    core,
                    key,
                    InputReply::Palette {
                        index,
                        colour,
                    },
                );
            }
            ReplyAction::Sequence {
                kind,
                flags,
                bytes,
            } => {
                let bytes = bytes.as_bytes();
                let client = TtyClientHandle::new(core, key);
                let received = match kind {
                    ReplyKind::Sync => {
                        let reply = tty_keys_sync(flags, client, bytes).expect("prepared sync reply");
                        if reply.value {
                            TtyClient::new(core, key).update_features();
                        }
                        TtyFlags::HAVE_SYNC
                    }
                    ReplyKind::Primary | ReplyKind::Secondary | ReplyKind::Extended => {
                        let reply = match kind {
                            ReplyKind::Primary => tty_keys_device_attributes(flags, client, bytes),
                            ReplyKind::Secondary => tty_keys_device_attributes2(flags, client, bytes),
                            _ => tty_keys_extended_device_attributes(flags, client, bytes),
                        }
                        .expect("prepared device attributes reply");
                        TtyClient::new(core, key).update_features();
                        reply.value
                    }
                    ReplyKind::Size => {
                        let name = client.read(|client| {
                            client
                                .name()
                                .to_vec()
                        });
                        let invalidate = core.with_registry_mut(|registry| {
                            let client = registry.client_mut(key)?;
                            Some(
                                apply_window_size_report(client.tty_mut(), bytes, &name)
                                    .expect("prepared size reply")
                                    .value,
                            )
                        });
                        if invalidate == Some(true) {
                            crate::app::server_client::dispatch_client_tty_output(
                                core,
                                key,
                                TtyOutputCommand::Invalidate,
                            );
                        }
                        return;
                    }
                };
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(key) {
                        let tty = client.tty_mut();
                        tty.insert_flags(received);
                    }
                });
            }
            ReplyAction::Colours {
                flags,
                foreground,
                background,
            } => {
                let changed = core.with_registry_mut(|registry| {
                    let client = registry.client_mut(key)?;
                    let tty = client.tty_mut();
                    Some(tty.record_colours(flags, foreground, background))
                });
                if changed == Some(true) {
                    ClientView::new(core, key).update_from_tty(TtyClientUpdate::ThemeColours);
                }
                if changed.is_some() {
                    ClientView::new(core, key).update_from_tty(TtyClientUpdate::SessionTheme);
                }
            }
            ReplyAction::Mouse {
                x,
                y,
                button,
            } => {
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(key) {
                        let tty = client.tty_mut();
                        tty.record_mouse(x, y, button);
                    }
                });
            }
        }
    }

    /// Takes one key or reply; false means empty input or a partial sequence waiting for its timer.
    pub(crate) fn next(&self) -> bool {
        let core = self.core;
        let prepared = core.with_registry_mut(|registry| {
            let client = registry.client_mut(self.client)?;
            let name = client
                .name()
                .to_vec();
            let tty = client.tty_mut();
            let input = tty.input();
            if input.is_empty() {
                return None;
            }
            crate::log_debug!("{}: keys are {} ({})", LogBytes(&name), input.len(), LogBytes(until_nul(input)));
            let (next, action) = match tty_keys_special(core.utf8(), tty, input, &name) {
                Some(next) => next,
                None => {
                    let (trie, flags, termios, input) = tty.key_decoder_parts();
                    (
                        tty_keys_plain(core.utf8(), trie, flags, erase_character(termios), input, false, &name),
                        ReplyAction::None,
                    )
                }
            };
            Some((next, action, name))
        });
        let Some((mut next, action, name)) = prepared else {
            return false;
        };
        self.reply(action);

        if matches!(next, NextKey::Partial) {
            // C narrows the configured escape time to an int before applying the query/paste minimum.
            let escape_time = core
                .options(crate::config::options::OptionOwner::Global)
                .number(b"escape-time") as i32;
            let plain = core.with_registry_mut(|registry| {
                let client = registry.client_mut(self.client)?;
                let pending = !client
                    .input_requests_mut()
                    .is_empty();
                let tty = client.tty_mut();
                let partial_paste = is_partial_paste_end(tty.input());
                crate::log_debug!("{}: partial key {}", LogBytes(&name), LogBytes(until_nul(tty.input())));
                // Only the paste-end prefix is needed by the timer; keep the input in place for re-entry.
                let input: &[u8] = if partial_paste { b"\x1b[201" } else { b"" };
                if !tty_keys_timer_expired(tty, core, input, &name, pending, escape_time) {
                    return None;
                }
                let (trie, flags, termios, input) = tty.key_decoder_parts();
                Some(tty_keys_plain(core.utf8(), trie, flags, erase_character(termios), input, true, &name))
            });
            let Some(plain) = plain else { return false };
            next = plain;
        }
        let taken = core.with_registry_mut(|registry| {
            let client = registry.client_mut(self.client)?;
            let tty = client.tty_mut();
            match next {
                NextKey::Complete {
                    size,
                    key,
                    mouse,
                } => {
                    let sequence = &tty.input()[..size];
                    crate::log_debug!(
                        "{}: complete key {} {:#x}",
                        LogBytes(&name),
                        LogBytes(until_nul(sequence)),
                        u64::from(key)
                    );
                    let event = (key != Key::UNKNOWN).then(|| KeyEvent {
                        key,
                        m: mouse,
                        bytes: sequence.into(),
                        ..KeyEvent::default()
                    });
                    tty.cancel_deadline(core, DeadlineKind::TtyKey);
                    tty.remove_flags(TtyFlags::KEY_TIMER);
                    Some((size, event))
                }
                NextKey::Discard {
                    size,
                } => {
                    crate::log_debug!(
                        "{}: discard key {} {:#x}",
                        LogBytes(&name),
                        LogBytes(until_nul(&tty.input()[..size])),
                        u64::from(Key::MOUSE)
                    );
                    Some((size, None))
                }
                NextKey::Partial => unreachable!("expired plain key cannot be partial"),
            }
        });
        let Some((size, event)) = taken else { return false };
        if let Some(event) = event {
            self.dispatch(event);
        }
        core.with_registry_mut(|registry| {
            if let Some(client) = registry.client_mut(self.client) {
                let tty = client.tty_mut();
                let (_, _, _, input) = tty.key_decoder_parts();
                input.drain(..size);
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    mod codepoint_boundaries {
        use super::super::*;

        /// Given extended key reports, when decoded, then glibc's 1–6 byte range is retained.
        #[test]
        fn extended_keys_keep_the_signed_wide_character_limit() {
            // Given
            let utf8 = Utf8State::default();
            let cases: &[(u32, &[u8])] = &[
                (0x10ffff, b"\xf4\x8f\xbf\xbf"),
                (0x110000, b"\xf4\x90\x80\x80"),
                (0x1fffff, b"\xf7\xbf\xbf\xbf"),
                (0x200000, b"\xf8\x88\x80\x80\x80"),
                (0x3ffffff, b"\xfb\xbf\xbf\xbf\xbf"),
                (0x4000000, b"\xfc\x84\x80\x80\x80\x80"),
                (0x7fffffff, b"\xfd\xbf\xbf\xbf\xbf\xbf"),
            ];
            for &(number, bytes) in cases {
                // When
                let key = extended_key(&utf8, number, 1, None).expect("valid extended code point");
                // Then
                assert_eq!(
                    utf8.unpack(u64::from(key) as u32)
                        .as_bytes(),
                    bytes,
                    "U+{number:X}"
                );
            }
            // When / Then
            for number in [0xd800, 0xdfff, 0x80000000, u32::MAX] {
                assert!(extended_key(&utf8, number, 1, None).is_none(), "U+{number:X}");
            }
            assert_eq!(extended_key(&utf8, 0x7f, 1, Some(0x7f)), Some(Key::BSPACE));
        }
    }

    use super::*;

    mod input_dispatch {
        use super::*;
        use crate::terminal::tty::tests::Fixture;

        /// Given an unknown decoded key, when dispatched, then no client action consumes it.
        #[test]
        fn unknown_keys_leave_terminal_input_untouched() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| tty.feed_input(b"pending"));
            // When
            TtyKeys::new(fixture.core(), fixture.client_key()).dispatch(KeyEvent {
                key: Key::UNKNOWN,
                ..KeyEvent::default()
            });
            // Then
            fixture.with_registered_tty(|tty| assert_eq!(tty.input(), b"pending"));
        }

        /// Given sequential colour replies, when committed, then flags and colours follow each complete snapshot.
        #[test]
        fn colour_replies_commit_foreground_background_and_wait_flags_together() {
            // Given
            let fixture = Fixture::new();
            let core = fixture.core();
            let theme = crate::config::options::OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "theme")
                .unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(core, theme);
            core.global_options()
                .borrow_mut()
                .set_number(b"theme", 1);
            let decoder = TtyKeys::new(fixture.core(), fixture.client_key());
            let foreground = Some(Colour::Rgb(0x12, 0x34, 0x56));
            let background = Some(Colour::Rgb(0x65, 0x43, 0x21));
            // When / Then
            for (flags, fg, bg) in [
                (TtyFlags::WAIT_BACKGROUND | TtyFlags::HAVE_DA, foreground, None),
                (TtyFlags::HAVE_DA, foreground, background),
                (TtyFlags::HAVE_DA | TtyFlags::HAVE_SYNC, None, background),
            ] {
                decoder.reply(ReplyAction::Colours {
                    flags,
                    foreground: fg,
                    background: bg,
                });
                fixture.with_registered_tty(|tty| {
                    assert_eq!(tty.flags(), flags, "reply flags {flags:?}");
                    assert_eq!(tty.reported_colours(), (fg, bg), "reply colours {fg:?}, {bg:?}");
                });
            }
        }

        /// Given a queued clipboard query, when invalid base64 arrives, then the query remains outstanding.
        #[test]
        fn malformed_clipboard_keeps_the_query_pending() {
            // Given
            let fixture = Fixture::new();
            fixture.with_registered_tty(|tty| tty.insert_flags(TtyFlags::OSC52_QUERY));
            // When
            let parsed = tty_keys_clipboard(b"\x1b]52;c;!\x07");
            // Then
            assert_eq!(
                parsed.map(|reply| reply.size),
                Ok(b"\x1b]52;c;!\x07".len()),
                "complete malformed reply is consumed"
            );
            assert!(
                fixture.with_registered_tty(|tty| tty
                    .flags()
                    .contains(TtyFlags::OSC52_QUERY)),
                "invalid base64 cannot finish the query"
            );
        }

        /// Given two size replies, when one key is consumed, then the second reply and the input allocation survive.
        #[test]
        fn consuming_a_reply_preserves_the_remaining_input_and_capacity() {
            // Given
            let fixture = Fixture::new();
            let capacity = fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::WINSIZE_QUERY);
                tty.feed_input(b"\x1b[8;24;80t\x1b[4;480;640t");
                let (_, _, _, input) = tty.key_decoder_parts();
                input.capacity()
            });
            // When
            let consumed = TtyKeys::new(fixture.core(), fixture.client_key()).next();
            // Then
            assert!(consumed, "complete character size reply");
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.input(), b"\x1b[4;480;640t", "only the first reply is drained");
                let (_, _, _, input) = tty.key_decoder_parts();
                assert_eq!(input.capacity(), capacity, "input capacity is reused");
                assert_eq!(
                    tty.size(),
                    crate::geometry::Size {
                        width: 80,
                        height: 24
                    },
                    "reported size committed"
                );
            });
        }
    }

    mod reported_state {
        use super::*;

        /// Given a size query, when its character and pixel replies arrive, then only the pixel reply ends it.
        #[test]
        fn pixel_reply_finishes_the_size_query() {
            // Given
            let mut terminal = Tty::new();
            terminal.insert_flags(TtyFlags::WINSIZE_QUERY);
            // When
            apply_window_size_report(&mut terminal, b"\x1b[8;24;80t", b"size-test").unwrap();
            // Then
            assert_eq!(
                terminal.size(),
                crate::geometry::Size {
                    width: 80,
                    height: 24
                }
            );
            assert!(
                terminal
                    .flags()
                    .contains(TtyFlags::WINSIZE_QUERY)
            );
            // When
            apply_window_size_report(&mut terminal, b"\x1b[4;600;800t", b"size-test").unwrap();
            // Then
            assert_eq!(
                terminal.cell_pixels(),
                crate::geometry::Size {
                    width: 10,
                    height: 25
                }
            );
            assert!(
                !terminal
                    .flags()
                    .contains(TtyFlags::WINSIZE_QUERY)
            );
        }

        /// Given pending colour queries, when a report is partial or invalid, then the colours and waits survive.
        #[test]
        fn incomplete_colours_do_not_finish_queries() {
            // Given
            let mut flags = TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND;
            let (mut foreground, mut background) = (None, None);
            // When / Then
            for (input, expected) in [
                (b"\x1b]10;rgb:ff/".as_slice(), Err(Unparsed::Partial)),
                (b"".as_slice(), Err(Unparsed::NoMatch)),
                (
                    b"\x1b]10;invalid\x07".as_slice(),
                    Ok(Parsed {
                        size: 13,
                        value: (),
                    }),
                ),
            ] {
                assert_eq!(
                    tty_keys_colours(&mut flags, input, &mut foreground, &mut background, None),
                    expected,
                    "report {input:?}"
                );
                assert_eq!((foreground, background), (None, None), "report {input:?}");
                assert_eq!(flags, TtyFlags::WAIT_FOREGROUND | TtyFlags::WAIT_BACKGROUND);
            }
        }
    }

    #[test]
    fn key_event_keeps_its_own_terminal_bytes() {
        let mut terminal_input = vec![0x1b, b'[', b'A'];
        let event = KeyEvent {
            bytes: terminal_input
                .as_slice()
                .into(),
            ..KeyEvent::default()
        };

        terminal_input.fill(0);

        assert_eq!(
            event
                .bytes
                .as_ref(),
            b"\x1b[A"
        );
    }

    mod feature_replies {
        use super::*;
        use crate::terminal::tty::test_support::Fixture;
        use crate::terminal::tty_features::tty_get_features;

        /// Given a primary report, when client features are committed, then terminal output is left to dispatch.
        #[test]
        fn primary_features_commit_without_a_terminal_borrow() {
            // Given
            let fixture = Fixture::new();
            let client = TtyClientHandle::new(fixture.core(), fixture.client_key());
            // When
            let reply = tty_keys_device_attributes(TtyFlags::empty(), client, b"\x1b[?64;21;28;52c");
            // Then
            assert_eq!(reply.map(|reply| reply.size), Ok(15), "primary report {reply:?}");
            let features = client.read(|client| tty_get_features(client.term_features()));
            for name in [b"margins".as_slice(), b"rectfill", b"clipboard"] {
                assert!(
                    features
                        .to_bytes()
                        .split(|byte| *byte == b',')
                        .any(|feature| feature == name),
                    "missing {name:?} in {features:?}"
                );
            }
            assert!(
                !fixture
                    .tty()
                    .flags()
                    .contains(TtyFlags::HAVE_DA),
                "dispatch owns the received flag"
            );
        }

        /// Given a fragmented sync report, when parsed, then no feature is committed before its final byte.
        #[test]
        fn partial_sync_reports_do_not_enable_the_feature() {
            // Given
            let fixture = Fixture::new();
            let client = TtyClientHandle::new(fixture.core(), fixture.client_key());
            // When
            let partial = tty_keys_sync(TtyFlags::empty(), client, b"\x1b[?2026;2$");
            // Then
            assert_eq!(partial, Err(Unparsed::Partial), "partial report {partial:?}");
            assert!(
                client.read(|client| client
                    .term_features()
                    .is_empty()),
                "partial sync must not add features"
            );
            let supported = tty_keys_sync(TtyFlags::empty(), client, b"\x1b[?2026;2$y").unwrap();
            assert!(supported.value, "status 2 requires feature output");
            assert_eq!(
                client
                    .read(|client| tty_get_features(client.term_features()))
                    .to_bytes(),
                b"sync"
            );
        }

        /// Given an unsupported or already received sync report, when parsed, then feature output is not requested.
        #[test]
        fn unsupported_and_duplicate_sync_reports_do_not_reapply_features() {
            // Given
            let fixture = Fixture::new();
            let client = TtyClientHandle::new(fixture.core(), fixture.client_key());
            // When
            let unsupported = tty_keys_sync(TtyFlags::empty(), client, b"\x1b[?2026;0$y").unwrap();
            let duplicate = tty_keys_sync(TtyFlags::HAVE_SYNC, client, b"\x1b[?2026;2$y");
            // Then
            assert!(!unsupported.value, "status 0 must not request feature output");
            assert_eq!(duplicate, Err(Unparsed::NoMatch), "duplicate report {duplicate:?}");
            assert!(
                client.read(|client| client
                    .term_features()
                    .is_empty()),
                "neither report enables sync"
            );
        }

        /// Given a terminal version containing non-UTF-8 bytes, when its reply is committed, then every byte survives.
        #[test]
        fn extended_versions_keep_non_utf8_bytes() {
            // Given
            let fixture = Fixture::new();
            let client = TtyClientHandle::new(fixture.core(), fixture.client_key());
            // When
            let reply =
                tty_keys_extended_device_attributes(TtyFlags::empty(), client, b"\x1bP>|tmux \xff\x1b\\");
            // Then
            assert!(reply.is_ok(), "extended report {reply:?}");
            assert_eq!(
                client.read(|client| client
                    .term_type()
                    .map(BString::from)),
                Some(BString::from(b"tmux \xff"))
            );
        }
    }

    /// DIFF.md: an empty `user-keys` entry adds nothing, where C read past its
    /// terminator.
    #[test]
    fn an_empty_key_sequence_is_not_stored() {
        let utf8 = Utf8State::default();
        let mut keys = KeyTrie::default();
        keys.add(&utf8, b"", Key::USER);
        assert!(
            keys.roots
                .is_empty()
        );
        keys.add(&utf8, b"zz", Key::USER);
        assert_eq!(
            keys.roots
                .len(),
            1
        );
    }

    /// Run `tty_keys_mouse` on `bytes` for a terminal whose previous report was
    /// button 1 pressed at (4,7).
    fn parse_mouse_event(bytes: &[u8]) -> ParseResult<Option<MouseEvent>> {
        let (mut last_x, mut last_y, mut last_button) = (4, 7, 0);
        let report = parse_mouse(bytes)?;
        let result =
            Ok(tty_keys_mouse(&mut last_x, &mut last_y, &mut last_button, bytes, b"mouse-test", report));
        if let Ok(Parsed {
            value: Some(event),
            ..
        }) = result
        {
            assert_eq!((last_x, last_y), (event.x, event.y), "the report becomes the terminal's last position");
        }
        result
    }

    /// Registers a named client and binds the standalone terminal to its identity.
    fn register_test_client(terminal: &mut Tty, core: &CoreState, name: &[u8]) -> crate::mux::model::ClientKey {
        let key = crate::app::server_client::test_support::register_test_client(core, name);
        terminal.set_client_identity(core.handle(), key);
        key
    }

    mod mouse_encoding {
        use super::*;

        /// Given raw button bits, when decoded from SGR, then all button and modifier bits survive unchanged.
        #[test]
        fn sgr_press_preserves_every_raw_button_byte() {
            // Given
            for button in 0..=255 {
                let bytes = format!("\x1b[<{button};11;6M").into_bytes();
                // When
                let event = parse_mouse_event(&bytes)
                    .unwrap()
                    .value
                    .unwrap();
                // Then
                assert_eq!((event.button, event.sgr_button), (button, button), "report {bytes:?}");
                assert_eq!(event.sgr_type, Some(b'M'), "report {bytes:?}");
            }
        }
    }

    #[test]
    fn default_event_is_the_zeroed_c_event() {
        let zeroed = MouseEvent::default();
        assert_eq!(
            zeroed,
            MouseEvent {
                valid: false,
                ignore: false,
                key: Key::from(0),
                status_at: Some(0),
                status_lines: 0,
                x: 0,
                y: 0,
                button: 0,
                last_x: 0,
                last_y: 0,
                last_button: 0,
                offset_x: 0,
                offset_y: 0,
                pane_id: Some(PaneId::new(0)),
                session_id: Some(SessionId::new(0)),
                window_id: Some(WindowId::new(0)),
                sgr_type: Some(0),
                sgr_button: 0,
            }
        );
        assert!(!zeroed.valid);
        assert_eq!(zeroed.pane_id, Some(PaneId::new(0)));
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
            sgr_type: None,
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
            sgr_type: Some(b'm'),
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

        /// Given a four-byte character, when reported as an extended key, then it matches its Unicode name.
        #[test]
        fn extended_unicode_key_matches_its_name() {
            // Given
            let ctype = crate::terminal::utf8::tests::utf8_fixture();

            // When
            let key = extended_key(ctype.utf8(), 0x1f600, 1, None);

            // Then
            assert_eq!(key, Key::from_name(ctype.utf8(), "😀".as_bytes()));
            assert!(key.is_some_and(Key::is_unicode), "{key:?}");
        }

        #[test]
        fn extended_keys_keep_the_c_rules() {
            let core = crate::app::core::test_support::test_core();
            let control_a = Key::from_char('a') | KeyModifiers::CTRL;
            assert_eq!(extended_key(core.utf8(), 97, 5, None), Some(control_a));
            assert_eq!(extended_key(core.utf8(), 9, 2, None), Some(Key::BTAB));
            assert_eq!(extended_key(core.utf8(), 65, 2, None), Some(Key::from_char('A')));
            assert_eq!(extended_key(core.utf8(), 0x7f, 1, Some(0x7f)), Some(Key::BSPACE));
            // UTF-8 as tmux selects it encodes code points past U+10FFFF, so the key is the packed four-byte
            // character `F4 90 80 80`, as the C build gives under its UTF-8 LC_CTYPE.
            assert_eq!(extended_key(core.utf8(), 0x11_0000, 1, None), Some(Key::from(1_140_850_688_u64)));
            let mut terminal = Tty::new();
            super::register_test_client(&mut terminal, &core, b"extended");
            // The key number keeps its low 32 bits: 2^32 + 97 is `a`.
            assert_eq!(
                tty_keys_extended_key(core.utf8(), &terminal, b"\x1b[27;5;4294967393~", b"extended"),
                complete(18, control_a)
            );
            assert_eq!(
                tty_keys_extended_key(core.utf8(), &terminal, b"\x1b[97;5x", b"extended"),
                Err(Unparsed::NoMatch)
            );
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
            type ReplyParser = fn(&[u8]) -> Result<usize, Unparsed>;
            let parsers: [(&[u8], ReplyParser); 9] = [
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
        use std::ffi::{CStr, CString};
        use std::fmt::Write as _;

        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::OptionDef;
        use crate::terminal::tty_term::tty_term_create;

        use super::super::*;

        /// The FNV-1a hash of the transcript the C-shaped `tty_key` tree produced under the UTF-8 `LC_CTYPE`
        /// tmux selects.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 12_034_886_683_035_502_304;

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
            tty: Box<Tty>,
        }

        impl Terminal {
            /// A client terminal with the description `name` has, and its keys built.
            fn open(core: &crate::app::core::CoreState, name: &CStr, keys: &[&[u8]]) -> Self {
                let mut tty = Box::new(Tty::new());
                let capabilities: Vec<BString> = [b"clear=\x1b[H\x1b[2J".as_slice(), b"cup=\x1b[%i%p1%d;%p2%dH"]
                    .iter()
                    .chain(keys)
                    .map(|value| BString::from(*value))
                    .collect();
                let client = super::register_test_client(&mut tty, core, b"keys");
                let term = tty_term_create(core, client, name.to_bytes(), &capabilities)
                    .expect("the corpus terminal supports clear and cup");
                tty.install_term(term);
                tty_keys_build(core, &mut tty);
                Self {
                    tty,
                }
            }

            fn tty(&mut self) -> &mut Tty {
                &mut self.tty
            }
        }

        impl Drop for Terminal {
            fn drop(&mut self) {
                drop(
                    self.tty
                        .take_term(),
                );
            }
        }

        /// Every sequence the table stores a key for, in byte order.
        fn stored_keys(terminal: &mut Tty) -> Vec<(Vec<u8>, Key)> {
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
            let (trie, _, _, _) = terminal.key_decoder_parts();
            walk(&trie.roots, &mut Vec::new(), &mut out);
            out.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
            });
            out
        }

        /// The table lookup `tty_keys_lookup` starts from: the bytes matched,
        /// whether longer sequences continue, and the keys its "keys in list"
        /// log line walks.
        fn describe_find(terminal: &mut Tty, bytes: &[u8]) -> String {
            let (trie, _, _, _) = terminal.key_decoder_parts();
            let Some((node, size)) = trie.find(bytes) else {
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
        fn describe_next(utf8: &Utf8State, tty: &mut Tty, bytes: &[u8], expired: bool, pasting: bool) -> String {
            if pasting {
                tty.insert_flags(TtyFlags::BRACKET_PASTE);
            } else {
                tty.remove_flags(TtyFlags::BRACKET_PASTE);
            }
            let (trie, flags, _, _) = tty.key_decoder_parts();
            let result = tty_keys_lookup(utf8, trie, flags, bytes, expired, b"keys");
            let pasting = tty
                .flags()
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

        fn render(utf8: &Utf8State, out: &mut String, label: &str, terminal: &mut Terminal, extra: &[&[u8]]) {
            let tty = terminal.tty();
            let stored = stored_keys(tty);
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
                let _ = writeln!(
                    out,
                    "{}: find {} | live {} | expired {}",
                    escaped(probe),
                    describe_find(tty, probe),
                    describe_next(utf8, tty, probe, false, false),
                    describe_next(utf8, tty, probe, true, true),
                );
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
            let core = crate::app::core::test_support::test_core();
            let mut transcript = String::new();
            {
                let mut global_options = core
                    .global_options()
                    .borrow_mut();
                for name in [c"terminal-overrides", c"terminal-features"] {
                    let definition = OptionDef::find(name.to_bytes()).expect("terminal option is in the schema");
                    global_options.set_default(&core, definition);
                }
            }

            let cases: [(&CStr, &[&[u8]]); 3] = [
                (c"xterm-256color", XTERM_KEYS),
                (c"rxvt-unicode-256color", RXVT_KEYS),
                (c"snap-colliding", COLLIDING_KEYS),
            ];
            let mut terminals = Vec::new();
            for (name, keys) in cases {
                let mut terminal = Terminal::open(&core, name, keys);
                render(
                    core.utf8(),
                    &mut transcript,
                    name.to_str()
                        .unwrap(),
                    &mut terminal,
                    &[],
                );
                terminals.push(terminal);
            }

            // `user-keys` changes rebuild the table of an open terminal.
            {
                let mut global_options = core
                    .global_options()
                    .borrow_mut();
                let definition = OptionDef::find(b"user-keys").expect("user-keys is in the schema");
                let user_keys = global_options.set_default(&core, definition);
                for (index, value) in USER_KEYS
                    .iter()
                    .enumerate()
                {
                    let index = CString::new(index.to_string()).unwrap();
                    user_keys
                        .array_set(&core, index.as_bytes(), value.to_bytes(), false)
                        .unwrap();
                }
            }
            let user_probes: Vec<&[u8]> = USER_KEYS
                .iter()
                .map(|value| value.to_bytes())
                .collect();
            let terminal = &mut terminals[0];
            tty_keys_build(&core, &mut terminal.tty);
            render(core.utf8(), &mut transcript, "xterm-256color with user-keys", terminal, &user_probes);

            drop(terminals);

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
