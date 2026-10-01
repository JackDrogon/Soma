use crate::app::core::CoreState;
use crate::app::paste::paste_get_top;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_copy_state};
pub use crate::format::FormatTree;
use crate::format::draw::{format_draw, format_width};
use crate::mux::model::ClientKey;
use crate::terminal::colour::Colour;
use crate::terminal::grid::{Cell, CellAttributes, PackedUtf8Char, grid_default_cell};
pub use crate::terminal::screen::CursorStyle;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::style::{Align, Style};
use bstr::BString;
use core::ffi::CStr;
use std::borrow::Cow;
use std::ffi::CString;
use std::rc::Rc;

pub use crate::ui::prompt_options::PromptOptions;
use crate::ui::prompt_options::prompt_option_bytes;

pub use crate::terminal::utf8::Utf8DecodeStatus;
use crate::terminal::utf8::{Utf8Char, Utf8State};

use crate::app::log::LogBytes;
use crate::command::cmd::CMD_TABLE;

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::platform::bytes::{c_string_bytes, try_build_bytes};
pub struct Prompt {
    string: BString,
    buffer: Vec<Utf8Char>,
    pub state: FindState,
    last: Option<BString>,
    pub index: usize,
    pub callbacks: PromptCallbacks,
    alive: Rc<std::cell::Cell<bool>>,
    pub message_format: BString,
    keys: PromptKeys,
    pub word_separators: BString,
    pub style: Cell,
    pub command_style: Cell,
    pub style_str: BString,
    pub command_style_str: BString,
    pub cstyle: CursorStyle,
    pub command_cstyle: CursorStyle,
    pub ccolour: Colour,
    pub command_ccolour: Colour,
    pub cmode: ScreenMode,
    pub command_cmode: ScreenMode,
    pub r#type: PromptKind,
    pub flags: i32,
    closed: bool,
    pub hindex: [u32; 2],
    copied: Option<Vec<Utf8Char>>,
    completions: Completions,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Completions {
    items: Vec<BString>,
    display: Option<BString>,
}

impl Completions {
    fn add(&mut self, name: &[u8]) {
        // Alias completion historically crossed a C-string boundary.
        let end = name
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(name.len());
        let name = &name[..end];
        if !self
            .items
            .iter()
            .any(|item| item.as_slice() == name)
        {
            self.items
                .push(BString::from(name));
        }
    }

    fn commands(core: &CoreState, prefix: &[u8]) -> Self {
        let mut matches = Self::default();
        for command in CMD_TABLE {
            let name = command
                .name
                .to_bytes();
            if name.starts_with(prefix) {
                matches.add(name);
            }
        }
        let aliases = core
            .global_options()
            .borrow()
            .array_items(b"command-alias");
        for (_, value) in aliases {
            if let Some(end) = value
                .iter()
                .position(|byte| *byte == b'=')
            {
                let name = &value[..end];
                if name.starts_with(prefix) {
                    matches.add(name);
                }
            }
        }
        matches
            .items
            .sort();
        matches
    }

    fn prefix(&self) -> Option<Vec<u8>> {
        let first = self
            .items
            .first()?;
        let mut prefix = first.to_vec();
        for item in &self.items[1..] {
            let shared = prefix
                .iter()
                .zip(item.iter())
                .take_while(|(a, b)| a == b)
                .count();
            prefix.truncate(shared);
        }
        Some(prefix)
    }

    fn show(&mut self) {
        let mut display = BString::default();
        for item in &self.items {
            display.push(b' ');
            display.extend_from_slice(item);
        }
        self.display = Some(display);
    }

    fn hit_test(&self, utf8: &Utf8State, column: u32) -> Option<&[u8]> {
        let mut end = 0;
        for item in &self.items {
            let start = end + 1;
            end = start + utf8.width(item);
            if column >= start && column < end {
                return Some(item);
            }
        }
        None
    }
}

impl Prompt {
    // Retaining the empty final cell keeps the same boundary semantics for word motions.
    fn len(&self) -> usize {
        self.buffer
            .len()
            - 1
    }

    fn input_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for character in &self.buffer[..self.len()] {
            bytes.extend_from_slice(character.as_bytes());
        }
        bytes
    }

    fn incremental_input(&self, prefix: u8) -> Vec<u8> {
        try_build_bytes(|input| {
            input.bytes(&[prefix]);
            for character in &self.buffer[..self.len()] {
                input.bytes(character.as_bytes());
            }
        })
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"))
    }

    fn columns(&self, count: usize) -> u32 {
        self.buffer[..count]
            .iter()
            .map(|character| u32::from(character.width()))
            .sum()
    }

    fn set_input(&mut self, utf8: &Utf8State, input: &[u8]) {
        self.buffer = utf8.characters(input);
        self.index = self.len();
    }

    fn insert(&mut self, characters: &[Utf8Char]) {
        self.buffer
            .splice(
                self.index..self.index,
                characters
                    .iter()
                    .copied(),
            );
        self.index += characters.len();
    }

    fn backspace(&mut self) -> bool {
        if self.index == 0 {
            return false;
        }
        self.index -= 1;
        self.buffer
            .remove(self.index);
        true
    }

    fn delete(&mut self) -> bool {
        if self.index == self.len() {
            return false;
        }
        self.buffer
            .remove(self.index);
        true
    }

    fn clear(&mut self) {
        self.buffer
            .clear();
        self.buffer
            .push(Utf8Char::EMPTY);
        self.index = 0;
    }

    fn truncate(&mut self) -> bool {
        if self.index == self.len() {
            return false;
        }
        self.buffer
            .truncate(self.index);
        self.buffer
            .push(Utf8Char::EMPTY);
        true
    }

    fn transpose(&mut self) -> bool {
        let next = if self.index < self.len() {
            self.index + 1
        } else {
            self.index
        };
        if next < 2 {
            return false;
        }
        self.buffer
            .swap(next - 2, next - 1);
        self.index = next;
        true
    }

    fn forward_word(&mut self, vi: bool, word: WordClass) {
        let separators = word.separators(&self.word_separators);
        let size = self.len();
        let mut index = self.index;
        if !vi {
            while index != size && prompt_space(&self.buffer[index]) {
                index += 1;
            }
        }
        if index == size {
            self.index = index;
            return;
        }
        let separator = prompt_in_list(separators, &self.buffer[index]) && !prompt_space(&self.buffer[index]);
        loop {
            index += 1;
            if prompt_space(&self.buffer[index]) {
                if vi {
                    while index != size && prompt_space(&self.buffer[index]) {
                        index += 1;
                    }
                }
                break;
            }
            if index == size || separator != prompt_in_list(separators, &self.buffer[index]) {
                break;
            }
        }
        self.index = index;
    }

    fn end_word(&mut self, word: WordClass) {
        let separators = word.separators(&self.word_separators);
        let size = self.len();
        let mut index = self.index;
        if index == size {
            return;
        }
        loop {
            index += 1;
            if index == size {
                self.index = index;
                return;
            }
            if !prompt_space(&self.buffer[index]) {
                break;
            }
        }
        let separator = prompt_in_list(separators, &self.buffer[index]);
        loop {
            index += 1;
            if index == size
                || prompt_space(&self.buffer[index])
                || separator != prompt_in_list(separators, &self.buffer[index])
            {
                break;
            }
        }
        self.index = index - 1;
    }

    fn backward_word(&mut self, word: WordClass) {
        let separators = word.separators(&self.word_separators);
        let mut index = self.index;
        while index != 0 {
            index -= 1;
            if !prompt_space(&self.buffer[index]) {
                break;
            }
        }
        let separator = prompt_in_list(separators, &self.buffer[index]);
        while index != 0 {
            index -= 1;
            if prompt_space(&self.buffer[index]) || separator != prompt_in_list(separators, &self.buffer[index])
            {
                index += 1;
                break;
            }
        }
        self.index = index;
    }

    fn delete_word(&mut self) {
        let end = self.index;
        self.backward_word(WordClass::Separated);
        self.copied = Some(
            self.buffer
                .drain(self.index..end)
                .collect(),
        );
    }

    fn completion_range(&self) -> Option<std::ops::Range<usize>> {
        let index = self
            .index
            .saturating_sub(1);
        let mut first = index;
        while first > 0 && !prompt_space(&self.buffer[first]) {
            first -= 1;
        }
        while first < self.len() && prompt_space(&self.buffer[first]) {
            first += 1;
        }
        let mut last = index;
        while last < self.len() && !prompt_space(&self.buffer[last]) {
            last += 1;
        }
        while last > 0 && prompt_space(&self.buffer[last]) {
            last -= 1;
        }
        if last < self.len() {
            last += 1;
        }
        (last >= first).then_some(first..last)
    }

    fn replace_complete(&mut self, core: &CoreState, replacement: Option<&[u8]>) -> bool {
        let Some(range) = self.completion_range() else {
            return false;
        };
        let replacement = match replacement {
            Some(bytes) => bytes.to_vec(),
            None => {
                let mut word = Vec::new();
                for character in &self.buffer[range.clone()] {
                    word.extend_from_slice(character.as_bytes());
                }
                if word.len() >= 64 {
                    return false;
                }
                if let Some(nul) = word
                    .iter()
                    .position(|byte| *byte == 0)
                {
                    word.truncate(nul);
                }
                let Some(bytes) = self.complete(core, &word, range.start) else {
                    return false;
                };
                bytes
            }
        };
        // tmux inserts completion bytes individually, rather than decoding UTF-8.
        self.index = range.start + replacement.len();
        self.buffer
            .splice(
                range,
                replacement
                    .into_iter()
                    .map(Utf8Char::from_byte),
            );
        true
    }

    fn complete(&mut self, core: &CoreState, word: &[u8], offset: usize) -> Option<Vec<u8>> {
        if self.r#type != PromptKind::PROMPT_TYPE_COMMAND || offset != 0 || word.is_empty() {
            return None;
        }
        let mut matches = Completions::commands(core, word);
        for (index, item) in matches
            .items
            .iter()
            .enumerate()
        {
            crate::log_debug!("complete {index}: {}", LogBytes(item));
        }
        let mut replacement = matches.prefix()?;
        if matches
            .items
            .len()
            == 1
        {
            replacement.push(b' ');
        }
        if replacement != word {
            return Some(replacement);
        }
        if matches
            .items
            .len()
            > 1
        {
            matches.show();
            self.completions = matches;
        }
        None
    }

    fn edit_key(&mut self, key: Key) -> PromptEdit {
        let changed = match u64::from(key) {
            8589934621 | 35184372088930 => {
                self.index = self
                    .index
                    .saturating_sub(1);
                false
            }
            8589934622 | 35184372088934 => {
                self.index = (self.index + 1).min(self.len());
                false
            }
            8589934614 | 35184372088929 => {
                self.index = 0;
                false
            }
            8589934615 | 35184372088933 => {
                self.index = self.len();
                false
            }
            9 => return PromptEdit::Complete,
            8589934599 | 35184372088936 => {
                if self.flags & PROMPT_BSPACE_EXIT != 0 && self.len() == 0 {
                    return PromptEdit::Cancel;
                }
                self.backspace()
            }
            8589934613 | 35184372088932 => self.delete(),
            35184372088949 => {
                self.clear();
                true
            }
            35184372088939 => self.truncate(),
            35184372088951 => {
                self.delete_word();
                true
            }
            35192962023454 | 17592186044518 => {
                self.forward_word(false, WordClass::Separated);
                true
            }
            9007199254741061 => {
                self.end_word(WordClass::SpaceDelimited);
                true
            }
            9007199254741093 => {
                self.end_word(WordClass::Separated);
                true
            }
            9007199254741079 => {
                self.forward_word(true, WordClass::SpaceDelimited);
                true
            }
            9007199254741111 => {
                self.forward_word(true, WordClass::Separated);
                true
            }
            9007199254741058 => {
                self.backward_word(WordClass::SpaceDelimited);
                true
            }
            35192962023453 | 17592186044514 => {
                self.backward_word(WordClass::Separated);
                true
            }
            8589934619 | 35184372088944 => return PromptEdit::HistoryUp,
            8589934620 | 35184372088942 => return PromptEdit::HistoryDown,
            35184372088953 => return PromptEdit::Paste,
            35184372088948 => self.transpose(),
            13 | 10 => return PromptEdit::Accept,
            27 | 35184372088923 | 35184372088931 | 35184372088935 => return PromptEdit::Cancel,
            35184372088946 if self.flags & PROMPT_INCREMENTAL != 0 => return PromptEdit::Search(b'-'),
            35184372088947 if self.flags & PROMPT_INCREMENTAL != 0 => return PromptEdit::Search(b'+'),
            35184372088946 | 35184372088947 => false,
            35184372088950 => {
                self.flags |= PROMPT_QUOTENEXT;
                false
            }
            _ => return PromptEdit::Insert,
        };
        if changed {
            PromptEdit::Changed
        } else {
            PromptEdit::Unchanged
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptEdit {
    Unchanged,
    Changed,
    Complete,
    HistoryUp,
    HistoryDown,
    Paste,
    Accept,
    Cancel,
    Search(u8),
    Insert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WordClass {
    Separated,
    SpaceDelimited,
}

impl WordClass {
    fn separators(self, configured: &[u8]) -> &[u8] {
        match self {
            Self::Separated => configured,
            Self::SpaceDelimited => b"",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKeys {
    Emacs,
    Vi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptTranslation {
    Ignore,
    Edit,
    Insert,
}

impl From<i32> for PromptKeys {
    fn from(value: i32) -> Self {
        if value == MODEKEY_VI { Self::Vi } else { Self::Emacs }
    }
}

impl Prompt {
    fn handle_key(&mut self, core: &CoreState, mut key: Key, redraw: &mut i32) -> PromptKeyAction {
        self.closed = false;
        self.completions = Completions::default();
        let flags = self.flags;
        let history_type = self.r#type;
        if flags & PROMPT_KEY != 0 {
            let name = key.name(core.utf8(), false);
            return self.callback_action(
                Some(name.into()),
                PromptKeyResult::PROMPT_KEY_CLOSE,
                PromptCallbackAction::Key,
            );
        }
        key = prompt_keypad_key(key.without_flags());
        let mut prefix = b'=';
        let mut result = PromptKeyResult::PROMPT_KEY_HANDLED;
        let mut insert = true;
        if flags & PROMPT_NUMERIC != 0 {
            if !(key >= Key::from_char('0') && key <= Key::from_char('9')) {
                let input = self.input_bytes();
                return self.callback_action(
                    Some(input),
                    PromptKeyResult::PROMPT_KEY_CLOSE,
                    PromptCallbackAction::Numeric,
                );
            }
        } else if flags & (PROMPT_SINGLE | PROMPT_QUOTENEXT) != 0 {
            if key.base() == Key::BSPACE {
                key = Key::from(0x7f);
            } else if u64::from(key.base()) > 0x7f {
                if !key.is_unicode() {
                    return PromptKeyAction::Finished(result);
                }
                key = key.base();
            } else {
                key = if key.has(KeyModifiers::CTRL) {
                    Key::from(u64::from(key) & 0x1f)
                } else {
                    key.base()
                };
            }
            self.flags &= !PROMPT_QUOTENEXT;
        } else {
            let translation = if self.keys == PromptKeys::Vi {
                self.translate_key(key, &mut key, redraw)
            } else {
                PromptTranslation::Edit
            };
            if translation == PromptTranslation::Ignore {
                return PromptKeyAction::Finished(result);
            }
            if translation != PromptTranslation::Insert {
                if self.is_move_key(key) {
                    let input = self.input_bytes();
                    return self.callback_action(
                        Some(input),
                        PromptKeyResult::PROMPT_KEY_MOVE,
                        PromptCallbackAction::Move,
                    );
                }
                result = PromptKeyResult::PROMPT_KEY_HANDLED;
                let edit = self.edit_key(key);
                insert = false;
                match edit {
                    PromptEdit::Unchanged => {
                        *redraw = 1;
                        return PromptKeyAction::Finished(result);
                    }
                    PromptEdit::Changed => {}
                    PromptEdit::Complete => {
                        if !self.replace_complete(core, None) {
                            *redraw = 1;
                            return PromptKeyAction::Finished(result);
                        }
                    }
                    PromptEdit::HistoryUp | PromptEdit::HistoryDown => {
                        // Copy the cursor before consulting the root; a registry borrow never owns the prompt.
                        let mut indices = self.hindex;
                        let history = if edit == PromptEdit::HistoryUp {
                            core.with_prompt_history(|history| history.up(&mut indices, history_type))
                        } else {
                            Some(core.with_prompt_history(|history| history.down(&mut indices, history_type)))
                        };
                        self.hindex = indices;
                        let Some(history) = history else {
                            *redraw = 1;
                            return PromptKeyAction::Finished(result);
                        };
                        self.set_input(core.utf8(), &history);
                    }
                    PromptEdit::Paste => {
                        let copied = self
                            .copied
                            .clone();
                        let characters = match copied {
                            Some(copied) => copied,
                            None => {
                                let Some(paste) = paste_get_top(core) else {
                                    *redraw = 1;
                                    return PromptKeyAction::Finished(result);
                                };
                                prompt_paste_characters(core.utf8(), paste.data())
                            }
                        };
                        self.insert(&characters);
                    }
                    PromptEdit::Accept => {
                        let input = self.input_bytes();
                        let bytes = c_string_bytes(&input);
                        if !bytes.is_empty() {
                            core.prompt_history()
                                .add(bytes, history_type);
                        }
                        return self.callback_action(
                            Some(input),
                            PromptKeyResult::PROMPT_KEY_CLOSE,
                            PromptCallbackAction::Done,
                        );
                    }
                    PromptEdit::Cancel => {
                        return self.callback_action(
                            None,
                            PromptKeyResult::PROMPT_KEY_CLOSE,
                            PromptCallbackAction::Done,
                        );
                    }
                    PromptEdit::Search(direction) => {
                        if self.len() == 0 {
                            let last = self
                                .last
                                .as_deref()
                                .expect("incremental prompt has its initial input");
                            self.buffer = core
                                .utf8()
                                .characters(last);
                            self.index = self.len();
                        } else {
                            prefix = direction;
                        }
                    }
                    PromptEdit::Insert => insert = true,
                }
            }
        }
        if insert {
            let bits = u64::from(key);
            let mut character = if bits <= 0x7f {
                Utf8Char::from_byte(bits as u8)
            } else if key.is_unicode() {
                core.utf8()
                    .unpack(bits as PackedUtf8Char)
            } else {
                return PromptKeyAction::Finished(result);
            };
            if character.is_empty() {
                return PromptKeyAction::Finished(result);
            }
            if bits <= 0x1f || bits == 0x7f {
                character.set_width(2);
            }
            self.insert(&[character]);
            if self.flags & PROMPT_SINGLE != 0 {
                if self.len() != 1 {
                    self.closed = true;
                    result = PromptKeyResult::PROMPT_KEY_CLOSE;
                } else {
                    let input = self.input_bytes();
                    return self.callback_action(
                        Some(input),
                        PromptKeyResult::PROMPT_KEY_CLOSE,
                        PromptCallbackAction::Single,
                    );
                }
            }
        }
        PromptKeyAction::Changed(result, prefix)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct PromptKind(pub u32);
impl PromptKind {
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    pub const PROMPT_TYPE_INVALID: Self = Self(255);

    pub(crate) fn name(self) -> &'static CStr {
        match self {
            Self::PROMPT_TYPE_COMMAND => c"command",
            Self::PROMPT_TYPE_SEARCH => c"search",
            Self::PROMPT_TYPE_INVALID => c"invalid",
            _ => c"unknown",
        }
    }

    pub(crate) fn from_name(name: &[u8]) -> Self {
        match name {
            b"command" => Self::PROMPT_TYPE_COMMAND,
            b"search" => Self::PROMPT_TYPE_SEARCH,
            _ => Self::PROMPT_TYPE_INVALID,
        }
    }
}
/// Owner-aware input shared by status-line and pane prompts.
pub(crate) type PromptInputCallback =
    Box<dyn FnMut(&CoreState, Option<ClientKey>, Option<&[u8]>, PromptKeyResult) -> PromptResult>;

/// Input may fire again for each edit of an incremental prompt.
/// `None` cancels; `Some(b"")` accepts empty input. Bytes are borrowed only for this callback.
type PromptCallback = Box<dyn FnMut(&CoreState, Option<&[u8]>, PromptKeyResult) -> PromptResult>;
/// Callback state belongs to the prompt and is released after its free callback fires.
pub struct PromptCallbacks {
    pub input: Option<PromptCallback>,
    pub on_free: Option<Box<dyn FnOnce()>>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct PromptKeyResult(pub u32);
impl PromptKeyResult {
    pub const PROMPT_KEY_NOT_HANDLED: Self = Self(0);
    pub const PROMPT_KEY_HANDLED: Self = Self(1);
    pub const PROMPT_KEY_CLOSE: Self = Self(2);
    pub const PROMPT_KEY_MOVE: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct PromptResult(pub u32);
impl PromptResult {
    pub const PROMPT_CONTINUE: Self = Self(0);
    pub const PROMPT_CLOSE: Self = Self(1);
}

#[derive(Copy, Clone)]
pub struct PromptDrawContext {
    pub cursor_x: u32,
    pub area_x: u32,
    pub area_width: u32,
    pub prompt_line: u32,
}
#[derive(Copy, Clone, Default)]
pub struct PromptLayout {
    pub content_x: u32,
    pub content_width: u32,
    pub label_width: u32,
    pub input_x: u32,
    pub cursor_x: u32,
    pub input_offset: u32,
    pub input_width: u32,
}
pub const MODEKEY_VI: i32 = 1 as i32;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NUMERIC: i32 = 0x2 as i32;
pub const PROMPT_INCREMENTAL: i32 = 0x4 as i32;
pub const PROMPT_NOFORMAT: i32 = 0x8 as i32;
pub const PROMPT_KEY: i32 = 0x10 as i32;
pub const PROMPT_ACCEPT: i32 = 0x20 as i32;
pub const PROMPT_QUOTENEXT: i32 = 0x40 as i32;
pub const PROMPT_BSPACE_EXIT: i32 = 0x80 as i32;
pub const PROMPT_NOFREEZE: i32 = 0x100 as i32;
pub const PROMPT_COMMANDMODE: i32 = 0x200 as i32;
pub const PROMPT_ISPANE: i32 = 0x400 as i32;
pub const PROMPT_ISMODE: i32 = 0x800 as i32;
pub const PROMPT_EDITARROWS: i32 = 0x1000 as i32;
fn prompt_flags_to_string(flags: i32) -> CString {
    let mut names = Vec::new();
    for (flag, name) in [
        (PROMPT_SINGLE, "SINGLE"),
        (PROMPT_NUMERIC, "NUMERIC"),
        (PROMPT_INCREMENTAL, "INCREMENTAL"),
        (PROMPT_NOFORMAT, "NOFORMAT"),
        (PROMPT_KEY, "KEY"),
        (PROMPT_ACCEPT, "ACCEPT"),
        (PROMPT_QUOTENEXT, "QUOTENEXT"),
        (PROMPT_BSPACE_EXIT, "BSPACE_EXIT"),
        (PROMPT_NOFREEZE, "NOFREEZE"),
        (PROMPT_COMMANDMODE, "COMMANDMODE"),
        (PROMPT_ISPANE, "ISPANE"),
        (PROMPT_ISMODE, "ISMODE"),
        (PROMPT_EDITARROWS, "EDITARROWS"),
    ] {
        if flags & flag != 0 {
            names.push(name);
        }
    }
    CString::new(names.join(",")).expect("prompt flag names contain no NUL")
}

/// Transfers callback ownership into the prompt.
pub(crate) fn prompt_create(core: &CoreState, options: PromptOptions) -> Box<Prompt> {
    let utf8 = core.utf8();
    let mut prompt = Box::new(Prompt {
        string: prompt_option_bytes(options.prompt),
        buffer: utf8.characters(b""),
        state: FindState::default(),
        last: None,
        index: 0,
        callbacks: options
            .callbacks
            .expect("prompt callback missing"),
        alive: Rc::new(std::cell::Cell::new(true)),
        message_format: options
            .message_format
            .unwrap_or_default(),
        keys: if options.vi_keys {
            PromptKeys::Vi
        } else {
            PromptKeys::Emacs
        },
        word_separators: options.word_separators,
        style: options
            .normal
            .style,
        command_style: options
            .command
            .style,
        style_str: options
            .normal
            .style_text,
        command_style_str: options
            .command
            .style_text,
        cstyle: options
            .normal
            .cursor,
        command_cstyle: options
            .command
            .cursor,
        ccolour: options
            .normal
            .cursor_colour,
        command_ccolour: options
            .command
            .cursor_colour,
        cmode: options
            .normal
            .cursor_mode,
        command_cmode: options
            .command
            .cursor_mode,
        r#type: options.kind,
        flags: options.flags,
        closed: false,
        hindex: [0; 2],
        copied: None,
        completions: Completions::default(),
    });
    let mut formats = FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
    if let Some(target) = options
        .target
        .as_ref()
    {
        formats.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
        cmd_find_copy_state(&mut prompt.state, target);
    } else {
        cmd_find_clear_state(&mut prompt.state, FindFlags::empty());
        formats.defaults_by_key(None, None, None, None);
    }
    let input_bytes = crate::platform::bytes::c_string_bytes(&options.input);
    let input = if options.flags & PROMPT_NOFORMAT != 0 {
        BString::from(input_bytes)
    } else {
        formats.expand_time(input_bytes)
    };
    if options.flags & PROMPT_INCREMENTAL != 0 {
        prompt.last = Some(prompt_option_bytes(input));
    } else {
        prompt.buffer = utf8.characters(&input);
    }
    prompt.index = prompt.len();
    prompt
}
impl Drop for Prompt {
    fn drop(&mut self) {
        self.alive
            .set(false);
        if let Some(on_free) = self
            .callbacks
            .on_free
            .take()
        {
            on_free();
        }
    }
}

enum PromptKeyAction {
    Finished(PromptKeyResult),
    Changed(PromptKeyResult, u8),
    Callback(PromptCall, PromptCallbackAction),
}

enum PromptCallbackAction {
    Key,
    Numeric,
    Done,
    Single,
    Move,
}

struct PromptCall {
    alive: Rc<std::cell::Cell<bool>>,
    callback: PromptCallback,
    input: Option<Vec<u8>>,
    key: PromptKeyResult,
}

impl Prompt {
    pub(crate) fn identity(&self) -> Rc<std::cell::Cell<bool>> {
        Rc::clone(&self.alive)
    }

    pub(crate) fn has_identity(&self, identity: &Rc<std::cell::Cell<bool>>) -> bool {
        Rc::ptr_eq(&self.alive, identity)
    }

    fn prepare_callback(&mut self, input: Option<Vec<u8>>, key: PromptKeyResult) -> PromptCall {
        PromptCall {
            alive: Rc::clone(&self.alive),
            callback: self
                .callbacks
                .input
                .take()
                .expect("prompt input callback already active"),
            input,
            key,
        }
    }

    fn callback_action(
        &mut self,
        input: Option<Vec<u8>>,
        key: PromptKeyResult,
        action: PromptCallbackAction,
    ) -> PromptKeyAction {
        PromptKeyAction::Callback(self.prepare_callback(input, key), action)
    }

    fn incremental_callback(&mut self, prefix: u8) -> Option<PromptCall> {
        if self.flags & PROMPT_INCREMENTAL == 0 {
            return None;
        }
        let input = self.incremental_input(prefix);
        Some(self.prepare_callback(Some(input), PromptKeyResult::PROMPT_KEY_HANDLED))
    }
}

/// Short access to an owner-visible prompt. Each access must finish before callbacks run.
pub(crate) struct PromptInput<'a, F> {
    core: &'a CoreState,
    access: F,
}

impl<'a, F: FnMut(&mut dyn FnMut(&mut Prompt))> PromptInput<'a, F> {
    pub(crate) fn new(core: &'a CoreState, access: F) -> Self {
        Self {
            core,
            access,
        }
    }

    fn edit<R>(&mut self, edit: impl FnOnce(&mut Prompt) -> R) -> Option<R> {
        let mut edit = Some(edit);
        let mut result = None;
        (self.access)(&mut |prompt| {
            result = Some(edit
                .take()
                .expect("prompt access runs once")(prompt));
        });
        result
    }

    fn fire_callback(&mut self, mut call: PromptCall) -> bool {
        let input = call
            .input
            .as_deref()
            .map(c_string_bytes);
        let result = (call.callback)(self.core, input, call.key);
        if !call
            .alive
            .get()
        {
            return true;
        }
        let close = result == PromptResult::PROMPT_CLOSE;
        self.edit(|prompt| {
            if Rc::ptr_eq(&prompt.alive, &call.alive) {
                prompt
                    .callbacks
                    .input = Some(call.callback);
                if close {
                    prompt.closed = true;
                }
            }
        });
        close
    }

    pub(crate) fn incremental_start(&mut self) {
        self.incremental(b'=');
    }

    pub(crate) fn mouse(&mut self, x: u32, area_x: u32, area_width: u32, redraw: &mut i32) -> PromptKeyResult {
        if x < area_x || x >= area_x + area_width {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        }
        let core = self.core;
        let Some((identity, data)) = self.edit(|prompt| {
            (
                prompt.identity(),
                prompt
                    .layout_data(core.utf8())
                    .into_owned(),
            )
        }) else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        let mut style = Style::default();
        let (_, layout) = data.layout(self.core, area_x, area_width, &mut style);
        self.edit(|prompt| {
            if prompt.has_identity(&identity) {
                prompt.apply_mouse(core, x, &layout, redraw)
            } else {
                PromptKeyResult::PROMPT_KEY_NOT_HANDLED
            }
        })
        .unwrap_or(PromptKeyResult::PROMPT_KEY_NOT_HANDLED)
    }

    fn incremental(&mut self, prefix: u8) {
        if let Some(Some(call)) = self.edit(|prompt| prompt.incremental_callback(prefix)) {
            self.fire_callback(call);
        }
    }

    pub(crate) fn handle_key(&mut self, key: Key, redraw: &mut i32) -> PromptKeyResult {
        let core = self.core;
        let Some(action) = self.edit(|prompt| prompt.handle_key(core, key, redraw)) else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        match action {
            PromptKeyAction::Finished(result) => result,
            PromptKeyAction::Changed(result, prefix) => {
                *redraw = 1;
                self.incremental(prefix);
                result
            }
            PromptKeyAction::Callback(call, action) => {
                let alive = Rc::clone(&call.alive);
                let close = self.fire_callback(call);
                match action {
                    PromptCallbackAction::Key | PromptCallbackAction::Numeric => {
                        if alive.get() {
                            self.edit(|prompt| {
                                if Rc::ptr_eq(&prompt.alive, &alive) {
                                    prompt.closed = true;
                                }
                            });
                        }
                        if matches!(action, PromptCallbackAction::Key) {
                            PromptKeyResult::PROMPT_KEY_CLOSE
                        } else {
                            PromptKeyResult::PROMPT_KEY_NOT_HANDLED
                        }
                    }
                    PromptCallbackAction::Move => {
                        if close {
                            PromptKeyResult::PROMPT_KEY_CLOSE
                        } else {
                            PromptKeyResult::PROMPT_KEY_MOVE
                        }
                    }
                    PromptCallbackAction::Done | PromptCallbackAction::Single => {
                        let result = if close {
                            PromptKeyResult::PROMPT_KEY_CLOSE
                        } else {
                            PromptKeyResult::PROMPT_KEY_HANDLED
                        };
                        if !close {
                            *redraw = 1;
                        }
                        if matches!(action, PromptCallbackAction::Single) && alive.get() {
                            *redraw = 1;
                            self.incremental(b'=');
                        }
                        result
                    }
                }
            }
        }
    }
}
pub fn prompt_update(core: &CoreState, prompt: &mut Prompt, message: &[u8], input: &[u8]) {
    let (target, no_format) = prompt.update_target();
    prompt.set_message(message);
    let input = prompt_update_input(core, &target, no_format, input);
    prompt.update_input(core.utf8(), &input);
}

pub(crate) fn prompt_update_input(
    core: &CoreState,
    target: &FindState,
    no_format: bool,
    input: &[u8],
) -> BString {
    let mut formats = prompt_target_formats(core, target);
    let input = c_string_bytes(input);
    if no_format {
        BString::from(input)
    } else {
        formats.expand_time(input)
    }
}

impl Prompt {
    pub(crate) fn update_target(&self) -> (FindState, bool) {
        (self.state, self.flags & PROMPT_NOFORMAT != 0)
    }

    pub(crate) fn set_message(&mut self, message: &[u8]) {
        self.string = prompt_option_bytes(BString::from(message));
    }

    pub(crate) fn update_input(&mut self, utf8: &Utf8State, input: &[u8]) {
        self.set_input(utf8, input);
        self.hindex = [0; 2];
        self.closed = false;
        self.completions = Completions::default();
    }
}
pub fn prompt_closed(prompt: &Prompt) -> bool {
    prompt.closed
}
fn prompt_redraw_character(
    writer: &mut ScreenWriter<'_>,
    offset: u32,
    visible_width: u32,
    width: &mut u32,
    cell: &mut Cell,
    character: &Utf8Char,
) -> bool {
    if *width < offset {
        *width += u32::from(character.width());
        return true;
    }
    if *width >= offset + visible_width {
        return false;
    }
    *width += u32::from(character.width());
    if *width > offset + visible_width {
        return false;
    }
    let byte = character.first_byte();
    if character.len() == 1 && (byte <= 0x1f || byte == 0x7f) {
        let caret = if byte == 0x7f { b'?' } else { byte | 0x40 };
        cell.character
            .set_bytes(&[b'^', caret]);
        cell.character
            .set_width(2);
    } else {
        cell.character
            .copy_from(character);
    }
    writer.write_cell(cell);
    true
}
fn prompt_redraw_quote(
    quoted: bool,
    cursor: u32,
    input_x: u32,
    writer: &mut ScreenWriter<'_>,
    offset: u32,
    visible_width: u32,
    width: &mut u32,
    cell: &mut Cell,
) -> bool {
    if quoted
        && cursor >= offset
        && writer
            .screen
            .cursor_x
            == input_x + cursor - offset
    {
        return prompt_redraw_character(writer, offset, visible_width, width, cell, &Utf8Char::from_byte(b'^'));
    }
    true
}

fn prompt_draw_complete(
    display: Option<&[u8]>,
    ctx: &mut ScreenWriter<'_>,
    ax: u32,
    aw: u32,
    cx: u32,
    py: u32,
    base: &Cell,
) {
    let Some(display) = display else {
        return;
    };
    if cx < ax || cx - ax >= aw {
        return;
    }
    let available = aw - (cx - ax);
    let mut cell = *base;
    cell.attributes
        .insert(CellAttributes::UNDERSCORE);
    ctx.cursor_move(Some(cx), Some(py), false);
    let mut width = 0;
    for character in ctx
        .core()
        .utf8()
        .characters(display)
    {
        if character.is_empty() || width + u32::from(character.width()) > available {
            break;
        }
        cell.character = character;
        ctx.write_cell(&cell);
        width += u32::from(character.width());
    }
}

impl Prompt {
    fn mouse_complete(
        &mut self,
        core: &CoreState,
        x: u32,
        cx: u32,
        ax: u32,
        aw: u32,
        redraw: Option<&mut i32>,
    ) -> PromptKeyResult {
        let Some(display) = &self
            .completions
            .display
        else {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        };
        if self
            .completions
            .items
            .is_empty()
            || self.index != self.len()
            || cx < ax
            || cx - ax >= aw
            || x < cx
        {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        }
        let clicked = x - cx;
        let utf8 = core.utf8();
        if clicked
            >= utf8
                .width(display)
                .min(aw - (cx - ax))
        {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        }
        if let Some(item) = self
            .completions
            .hit_test(utf8, clicked)
        {
            let mut replacement = item.to_vec();
            replacement.push(b' ');
            if self.replace_complete(core, Some(&replacement)) {
                self.completions = Completions::default();
                if let Some(redraw) = redraw {
                    *redraw = 1;
                }
            }
        }
        PromptKeyResult::PROMPT_KEY_HANDLED
    }
}

fn prompt_target_formats<'core>(core: &'core CoreState, target: &FindState) -> Box<FormatTree<'core>> {
    let mut tree = FormatTree::new_for_keys(core, crate::format::FormatContext::Jobs, None, None, 0, 0);
    if target.is_valid(core) {
        tree.defaults_by_key(None, target.session_key(), target.winlink_key(), target.pane_key());
    } else {
        tree.defaults_by_key(None, None, None, None);
    }
    tree
}

fn prompt_format_tree<'core>(core: &'core CoreState, prompt: &PromptLayoutData<'_>) -> Box<FormatTree<'core>> {
    let mut tree = prompt_target_formats(core, &prompt.state);
    tree.add(b"prompt_input", |message| message.bytes(&prompt.input));
    let flag_names = prompt_flags_to_string(prompt.flags);
    tree.add(b"prompt_flags", |message| message.bytes(flag_names.as_bytes()));
    tree.add(b"prompt_type", |message| {
        message.bytes(
            prompt
                .r#type
                .name()
                .to_bytes(),
        )
    });
    if prompt.flags & PROMPT_COMMANDMODE != 0 {
        tree.add(b"command_prompt", |message| message.bytes(b"1"));
    } else {
        tree.add(b"command_prompt", |message| message.bytes(b"0"));
    }
    tree
}
struct PromptLayoutData<'a> {
    state: FindState,
    input: Vec<u8>,
    flags: i32,
    r#type: PromptKind,
    style: Cell,
    style_text: Cow<'a, [u8]>,
    string: Cow<'a, [u8]>,
    message_format: Cow<'a, [u8]>,
    cursor: u32,
    input_width: u32,
    completion_width: Option<u32>,
}

/// Read-only prompt data that can outlive its owner's borrow during format expansion.
pub(crate) struct PromptDrawing<'a> {
    layout: PromptLayoutData<'a>,
    buffer: Cow<'a, [Utf8Char]>,
    completion: Option<Cow<'a, [u8]>>,
    cursor: (CursorStyle, ScreenMode, Colour),
}

pub(crate) struct PreparedPrompt {
    expanded: BString,
    layout: PromptLayout,
    style: Style,
}

impl Prompt {
    fn draw_data(&self, utf8: &Utf8State) -> PromptDrawing<'_> {
        let cursor = if self.flags & PROMPT_COMMANDMODE != 0 {
            (self.command_cstyle, self.command_cmode, self.command_ccolour)
        } else {
            (self.cstyle, self.cmode, self.ccolour)
        };
        let completion = if self.index == self.len() {
            self.completions
                .display
                .as_ref()
                .map(|display| Cow::Borrowed(display.as_slice()))
        } else {
            None
        };
        PromptDrawing {
            layout: self.layout_data(utf8),
            buffer: Cow::Borrowed(&self.buffer[..self.len()]),
            completion,
            cursor,
        }
    }

    pub(crate) fn drawing(&self, utf8: &Utf8State) -> PromptDrawing<'static> {
        let data = self.draw_data(utf8);
        PromptDrawing {
            layout: data
                .layout
                .into_owned(),
            buffer: Cow::Owned(
                data.buffer
                    .into_owned(),
            ),
            completion: data
                .completion
                .map(|display| Cow::Owned(display.into_owned())),
            cursor: data.cursor,
        }
    }

    fn layout_data(&self, utf8: &Utf8State) -> PromptLayoutData<'_> {
        let (style, style_text) = if self.flags & PROMPT_COMMANDMODE != 0 {
            (
                self.command_style,
                self.command_style_str
                    .as_slice(),
            )
        } else {
            (
                self.style,
                self.style_str
                    .as_slice(),
            )
        };
        let completion_width = if self.index == self.len() {
            self.completions
                .display
                .as_ref()
                .map(|display| utf8.width(display))
        } else {
            None
        };
        PromptLayoutData {
            state: self.state,
            input: self.input_bytes(),
            flags: self.flags,
            r#type: self.r#type,
            style,
            style_text: Cow::Borrowed(style_text),
            string: Cow::Borrowed(&self.string),
            message_format: Cow::Borrowed(&self.message_format),
            cursor: self.columns(self.index),
            input_width: self.columns(self.len()),
            completion_width,
        }
    }
}

impl PromptLayoutData<'_> {
    fn into_owned(self) -> PromptLayoutData<'static> {
        let style_text = self
            .style_text
            .into_owned();
        let string = self
            .string
            .into_owned();
        let message_format = self
            .message_format
            .into_owned();
        PromptLayoutData {
            style_text: Cow::Owned(style_text),
            string: Cow::Owned(string),
            message_format: Cow::Owned(message_format),
            state: self.state,
            input: self.input,
            flags: self.flags,
            r#type: self.r#type,
            style: self.style,
            cursor: self.cursor,
            input_width: self.input_width,
            completion_width: self.completion_width,
        }
    }

    fn effective_style(&self, core: &CoreState, style: &mut Style, tree: &mut FormatTree) {
        let cell = self.style;
        *style = Style::from(cell);
        let expanded = tree.expand_time(&self.style_text);
        if core
            .with_style_hyperlinks(|links| style.parse(links, grid_default_cell, &expanded))
            .is_err()
        {
            *style = Style::from(cell);
        }
    }
    fn layout(
        &self,
        core: &CoreState,
        area_x: u32,
        area_width: u32,
        style: &mut Style,
    ) -> (BString, PromptLayout) {
        let prompt = self;
        let mut layout = PromptLayout::default();
        let mut tree = prompt_format_tree(core, prompt);
        prompt.effective_style(core, style, &mut tree);
        let message = tree.expand_time(&prompt.string);
        tree.add(b"message", |formatted| formatted.bytes(&message));
        let expanded = tree.expand_time(&prompt.message_format);
        if area_width == 0 {
            return (expanded, layout);
        }
        layout.label_width = format_width(core.utf8(), &expanded).min(area_width);
        let cursor = prompt.cursor;
        let mut input_width = prompt.input_width;
        if prompt.flags & PROMPT_QUOTENEXT != 0 {
            input_width += 1;
        }
        let available = area_width - layout.label_width;
        if available == 0 {
            layout.cursor_x = layout.label_width;
        } else {
            let (offset, width) = if cursor >= available {
                (cursor - available + 1, available)
            } else {
                (0, input_width.min(available))
            };
            layout.input_offset = offset;
            layout.input_width = width;
            layout.cursor_x = layout.label_width + cursor - offset;
        }
        layout.content_width = layout.label_width + layout.input_width;
        if layout.cursor_x < area_width
            && let Some(completion_width) = prompt.completion_width
        {
            let width = completion_width.min(area_width - layout.cursor_x);
            layout.content_width = layout
                .content_width
                .max(layout.cursor_x + width);
        }
        layout.content_width = layout
            .content_width
            .min(area_width);
        let slack = area_width - layout.content_width;
        layout.content_x = area_x
            + match style.align {
                Align::Centre | Align::AbsoluteCentre => slack / 2,
                Align::Right => slack,
                _ => 0,
            };
        layout.input_x = layout.content_x + layout.label_width;
        layout.cursor_x += layout.content_x;
        (expanded, layout)
    }
}

impl PromptDrawing<'_> {
    pub(crate) fn draw(&self, core: &CoreState, writer: &mut ScreenWriter<'_>, drawing: &mut PromptDrawContext) {
        let prepared = self.prepare(core, drawing);
        self.draw_prepared(writer, drawing, prepared);
    }

    pub(crate) fn prepare(&self, core: &CoreState, drawing: &PromptDrawContext) -> PreparedPrompt {
        let mut style = Style::default();
        let (expanded, layout) = self
            .layout
            .layout(core, drawing.area_x, drawing.area_width, &mut style);
        PreparedPrompt {
            expanded,
            layout,
            style,
        }
    }

    pub(crate) fn draw_prepared(
        &self,
        writer: &mut ScreenWriter<'_>,
        drawing: &mut PromptDrawContext,
        prepared: PreparedPrompt,
    ) {
        let area_x = drawing.area_x;
        let row = drawing.prompt_line;
        let area_width = drawing.area_width;
        writer
            .screen
            .default_cursor_style = self
            .cursor
            .0;
        writer
            .screen
            .default_mode = self
            .cursor
            .1;
        writer
            .screen
            .default_cursor_colour = self
            .cursor
            .2;
        let PreparedPrompt {
            expanded,
            layout,
            style,
        } = prepared;
        let mut cell = style.cell;
        drawing.cursor_x = layout.cursor_x;
        writer.cursor_move(Some(area_x), Some(row), false);
        if style.fill != Colour::Default {
            writer.clear_character(area_width, style.fill);
        }
        if layout.content_width != 0 {
            writer.cursor_move(Some(layout.content_x), Some(row), false);
            if layout.label_width != 0 {
                format_draw(writer, &cell, layout.label_width, &expanded, None, false);
            }
            writer.cursor_move(Some(layout.input_x), Some(row), false);
            let mut width = 0;
            let cursor = self
                .layout
                .cursor;
            for character in self
                .buffer
                .as_ref()
            {
                if !prompt_redraw_quote(
                    self.layout
                        .flags
                        & PROMPT_QUOTENEXT
                        != 0,
                    cursor,
                    layout.input_x,
                    writer,
                    layout.input_offset,
                    layout.input_width,
                    &mut width,
                    &mut cell,
                ) {
                    break;
                }
                if !prompt_redraw_character(
                    writer,
                    layout.input_offset,
                    layout.input_width,
                    &mut width,
                    &mut cell,
                    character,
                ) {
                    break;
                }
            }
            prompt_redraw_quote(
                self.layout
                    .flags
                    & PROMPT_QUOTENEXT
                    != 0,
                cursor,
                layout.input_x,
                writer,
                layout.input_offset,
                layout.input_width,
                &mut width,
                &mut cell,
            );
            prompt_draw_complete(
                self.completion
                    .as_deref(),
                writer,
                layout.content_x,
                layout.content_width,
                layout.cursor_x,
                row,
                &cell,
            );
        }
    }
}
pub fn prompt_mouse(
    core: &CoreState,
    prompt: &mut Prompt,
    x: u32,
    area_x: u32,
    area_width: u32,
    redraw: &mut i32,
) -> PromptKeyResult {
    if x < area_x || x >= area_x + area_width {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    let mut style = Style::default();
    let (_, layout) = prompt
        .layout_data(core.utf8())
        .layout(core, area_x, area_width, &mut style);
    prompt.apply_mouse(core, x, &layout, redraw)
}

impl Prompt {
    fn apply_mouse(
        &mut self,
        core: &CoreState,
        x: u32,
        layout: &PromptLayout,
        redraw: &mut i32,
    ) -> PromptKeyResult {
        let prompt = self;
        if layout.input_width == 0 {
            return PromptKeyResult::PROMPT_KEY_HANDLED;
        }
        // C's -1 means the whole buffer.
        let mut input_width = prompt.columns(prompt.len());
        if prompt.flags & PROMPT_QUOTENEXT != 0 {
            input_width += 1;
        }
        let result = prompt.mouse_complete(
            core,
            x,
            layout.cursor_x,
            layout.content_x,
            layout.content_width,
            Some(redraw),
        );
        if result != PromptKeyResult::PROMPT_KEY_NOT_HANDLED {
            return result;
        }
        let target = if x <= layout.input_x {
            layout.input_offset
        } else {
            layout.input_offset + x - layout.input_x
        }
        .min(input_width);
        let mut width = 0;
        let mut index = 0;
        for character in &prompt.buffer[..prompt.len()] {
            if width >= target {
                break;
            }
            width += u32::from(character.width());
            index += 1;
        }
        if index == prompt.index {
            return PromptKeyResult::PROMPT_KEY_HANDLED;
        }
        prompt.index = index;
        prompt.completions = Completions::default();
        *redraw = 1;
        PromptKeyResult::PROMPT_KEY_HANDLED
    }
}
fn prompt_in_list(word_separators: &[u8], character: &Utf8Char) -> bool {
    character.len() == 1 && character.width() == 1 && word_separators.contains(&character.first_byte())
}
fn prompt_space(character: &Utf8Char) -> bool {
    character.len() == 1 && character.width() == 1 && character.first_byte() == b' '
}

fn prompt_paste_characters(utf8: &Utf8State, bytes: &[u8]) -> Vec<Utf8Char> {
    let mut characters = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let mut character = Utf8Char::EMPTY;
        let mut status = character.open(bytes[index]);
        if status == Utf8DecodeStatus::UTF8_MORE {
            loop {
                index += 1;
                if index == bytes.len() || status != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
                status = character.append(utf8, bytes[index]);
            }
            if status == Utf8DecodeStatus::UTF8_DONE {
                characters.push(character);
                continue;
            }
            index -= character.decoded_len();
        }
        if bytes[index] <= 31 || bytes[index] >= 127 {
            break;
        }
        characters.push(Utf8Char::from_byte(bytes[index]));
        index += 1;
    }
    characters
}
fn prompt_keypad_key(key: Key) -> Key {
    if !key
        .modifiers()
        .is_empty()
    {
        return key;
    }
    match u64::from(key) {
        8589934623 => return Key::from_char('/'),
        8589934624 => return Key::from_char('*'),
        8589934625 => return Key::from_char('-'),
        8589934626 => return Key::from_char('7'),
        8589934627 => return Key::from_char('8'),
        8589934628 => return Key::from_char('9'),
        8589934629 => return Key::from_char('+'),
        8589934630 => return Key::from_char('4'),
        8589934631 => return Key::from_char('5'),
        8589934632 => return Key::from_char('6'),
        8589934633 => return Key::from_char('1'),
        8589934634 => return Key::from_char('2'),
        8589934635 => return Key::from_char('3'),
        8589934636 => return Key::from_char('\r'),
        8589934637 => return Key::from_char('0'),
        8589934638 => return Key::from_char('.'),
        _ => {}
    }
    return key;
}
impl Prompt {
    fn translate_key(&mut self, key: Key, new_key: &mut Key, redraw: &mut i32) -> PromptTranslation {
        let pr = self;
        if !(*pr).flags & PROMPT_COMMANDMODE != 0 {
            match u64::from(key) {
                35184372088929 | 35184372088931 | 35184372088933 | 35184372088935 | 35184372088936 | 9
                | 35184372088939 | 35184372088942 | 35184372088944 | 35184372088948 | 35184372088949
                | 35184372088950 | 35184372088951 | 35184372088953 | 10 | 13 | 35192962023453
                | 35192962023454 | 8589934599 | 8589934613 | 8589934620 | 8589934615 | 8589934614
                | 8589934621 | 8589934622 | 8589934619 => {
                    *new_key = key;
                    return PromptTranslation::Edit;
                }
                27 | 35184372088923 => {
                    (*pr).flags |= PROMPT_COMMANDMODE;
                    if (*pr).index != 0 as usize {
                        (*pr).index = (*pr).index - (1);
                    }
                    *redraw = 1 as i32;
                    return PromptTranslation::Ignore;
                }
                _ => {}
            }
            *new_key = key;
            return PromptTranslation::Insert;
        }
        match u64::from(key) {
            8589934599 => {
                *new_key = Key::LEFT;
                return PromptTranslation::Edit;
            }
            65 | 73 | 67 | 115 | 97 => {
                (*pr).flags &= !PROMPT_COMMANDMODE;
                *redraw = 1 as i32;
            }
            83 => {
                (*pr).flags &= !PROMPT_COMMANDMODE;
                *redraw = 1 as i32;
                *new_key = Key::from_char('u') | KeyModifiers::CTRL;
                return PromptTranslation::Edit;
            }
            105 => {
                (*pr).flags &= !PROMPT_COMMANDMODE;
                *redraw = 1 as i32;
                return PromptTranslation::Ignore;
            }
            27 | 35184372088923 => return PromptTranslation::Ignore,
            _ => {}
        }
        match u64::from(key) {
            65 | 36 => {
                *new_key = Key::END;
                return PromptTranslation::Edit;
            }
            73 | 48 | 94 => {
                *new_key = Key::HOME;
                return PromptTranslation::Edit;
            }
            67 | 68 => {
                *new_key = Key::from_char('k') | KeyModifiers::CTRL;
                return PromptTranslation::Edit;
            }
            8589934599 | 88 => {
                *new_key = Key::BSPACE;
                return PromptTranslation::Edit;
            }
            98 => {
                *new_key = Key::from_char('b') | KeyModifiers::META;
                return PromptTranslation::Edit;
            }
            66 => {
                *new_key = Key::from_char('B') | KeyModifiers::VI;
                return PromptTranslation::Edit;
            }
            100 => {
                *new_key = Key::from_char('u') | KeyModifiers::CTRL;
                return PromptTranslation::Edit;
            }
            101 => {
                *new_key = Key::from_char('e') | KeyModifiers::VI;
                return PromptTranslation::Edit;
            }
            69 => {
                *new_key = Key::from_char('E') | KeyModifiers::VI;
                return PromptTranslation::Edit;
            }
            119 => {
                *new_key = Key::from_char('w') | KeyModifiers::VI;
                return PromptTranslation::Edit;
            }
            87 => {
                *new_key = Key::from_char('W') | KeyModifiers::VI;
                return PromptTranslation::Edit;
            }
            112 => {
                *new_key = Key::from_char('y') | KeyModifiers::CTRL;
                return PromptTranslation::Edit;
            }
            113 => {
                *new_key = Key::from_char('c') | KeyModifiers::CTRL;
                return PromptTranslation::Edit;
            }
            115 | 8589934613 | 120 => {
                *new_key = Key::DC;
                return PromptTranslation::Edit;
            }
            8589934620 | 106 => {
                *new_key = Key::DOWN;
                return PromptTranslation::Edit;
            }
            8589934621 | 104 => {
                *new_key = Key::LEFT;
                return PromptTranslation::Edit;
            }
            97 | 8589934622 | 108 => {
                *new_key = Key::RIGHT;
                return PromptTranslation::Edit;
            }
            8589934619 | 107 => {
                *new_key = Key::UP;
                return PromptTranslation::Edit;
            }
            35184372088936 | 35184372088931 | 10 | 13 => return PromptTranslation::Edit,
            _ => {}
        }
        return PromptTranslation::Ignore;
    }
}
impl Prompt {
    fn is_move_key(&self, key: Key) -> bool {
        if self.flags & PROMPT_INCREMENTAL == 0 {
            return false;
        }
        match u64::from(key) {
            8589934619 | 8589934620 | 8589934617 | 8589934616 => {}
            8589934621 | 8589934622 => {
                if self.flags & PROMPT_EDITARROWS != 0 {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod drawing {
        use super::*;
        use crate::terminal::screen::Screen;

        /// Given a wide input and a clipped prompt area, when drawn, then the cursor and cursor look survive.
        #[test]
        fn clipped_wide_input_keeps_command_cursor_and_label() {
            // Given
            let options = crate::terminal::screen_write::test_support::ScreenOptions::install();
            let core = options.core();
            let mut prompt = prompt_fixture(core);
            prompt.string = BString::from("x:");
            prompt.message_format = BString::from("#{message}");
            prompt.set_input(core.utf8(), "a界b".as_bytes());
            prompt.flags = PROMPT_COMMANDMODE;
            prompt.command_cstyle = CursorStyle::Bar;
            prompt.command_cmode = ScreenMode::CURSOR_BLINKING;
            let mut screen = Screen::default();
            screen.init(core, 10, 1, 0);
            let mut context = PromptDrawContext {
                cursor_x: 0,
                area_x: 2,
                area_width: 5,
                prompt_line: 0,
            };

            // When
            let mut writer = ScreenWriter::start(core, &mut screen);
            prompt
                .draw_data(core.utf8())
                .draw(core, &mut writer, &mut context);
            writer.finish();

            // Then
            assert_eq!(context.cursor_x, 6);
            assert_eq!(screen.default_cursor_style, CursorStyle::Bar);
            assert_eq!(screen.default_mode, ScreenMode::CURSOR_BLINKING);
            assert_eq!(
                screen
                    .grid()
                    .cell(2, 0)
                    .character
                    .as_bytes(),
                b"x"
            );
            assert_eq!(
                screen
                    .grid()
                    .cell(3, 0)
                    .character
                    .as_bytes(),
                b":"
            );
        }
    }

    mod creation_options {
        use super::*;
        use crate::config::options::{OptionDef, OptionOwner};
        use crate::terminal::colour::AnsiColour;

        /// Given zero prompt data, when inspected, then cursor colour is black rather than SGR default.
        #[test]
        fn zero_defaults_keep_black_cursors_and_empty_cells() {
            // Given / When
            let options = PromptOptions::default();
            // Then
            assert_eq!(
                (
                    options
                        .normal
                        .style,
                    options
                        .command
                        .style
                ),
                (Cell::ZEROED, Cell::ZEROED)
            );
            assert_eq!(
                options
                    .normal
                    .cursor_colour,
                Colour::Basic(AnsiColour::Black)
            );
            assert_eq!(
                options
                    .command
                    .cursor_colour,
                Colour::Basic(AnsiColour::Black)
            );
            assert_eq!(
                (
                    options
                        .normal
                        .cursor,
                    options
                        .command
                        .cursor
                ),
                (CursorStyle::Default, CursorStyle::Default)
            );
            assert_eq!(
                (
                    options
                        .normal
                        .cursor_mode,
                    options
                        .command
                        .cursor_mode
                ),
                (ScreenMode::empty(), ScreenMode::empty())
            );
            assert_eq!(options.kind, PromptKind::PROMPT_TYPE_COMMAND);
            assert_eq!((options.flags, options.vi_keys), (0, false));
            assert!(
                options
                    .target
                    .is_none()
                    && options
                        .message_format
                        .is_none(),
                "no target or message override"
            );
            assert!(
                options
                    .callbacks
                    .is_none(),
                "empty options do not own callbacks"
            );
        }

        /// Given configured global options, when creating a prompt, then paired looks and raw byte values survive.
        #[test]
        fn option_values_keep_styles_cursor_modes_and_raw_bytes() {
            // Given
            let core = crate::app::core::test_core();
            {
                let mut store = core
                    .global_session_options()
                    .borrow_mut();
                for name in [
                    b"message-style".as_slice(),
                    b"message-command-style",
                    b"prompt-cursor-style",
                    b"prompt-command-cursor-style",
                    b"prompt-cursor-colour",
                    b"prompt-command-cursor-colour",
                    b"message-format",
                    b"status-keys",
                    b"word-separators",
                ] {
                    store.set_default(&core, OptionDef::find(name).expect("known prompt option"));
                }
                store.set_string(b"message-style", b"fg=red,bg=blue,bold", false);
                store.set_string(b"message-command-style", b"fg=green,underscore", false);
                store.set_number(b"prompt-cursor-style", 3);
                store.set_number(b"prompt-command-cursor-style", 6);
                store.set_string(b"prompt-cursor-colour", b"yellow", false);
                store.set_string(b"prompt-command-cursor-colour", b"", false);
                store.set_number(b"status-keys", 1);
                store.set_string(b"message-format", b"#{message}\xff", false);
                store.set_string(b"word-separators", b"_-\xfe", false);
            }
            let options = PromptOptions {
                callbacks: Some(PromptCallbacks {
                    input: Some(Box::new(|_, _, _| PromptResult::PROMPT_CONTINUE)),
                    on_free: None,
                }),
                ..PromptOptions::from_options(&core, OptionOwner::GlobalSession)
            };
            // When
            let prompt = prompt_create(&core, options);
            // Then
            assert_eq!(
                prompt
                    .style
                    .foreground,
                Colour::Basic(AnsiColour::Red)
            );
            assert_eq!(
                prompt
                    .style
                    .background,
                Colour::Basic(AnsiColour::Blue)
            );
            assert!(
                prompt
                    .style
                    .attributes
                    .contains(CellAttributes::BRIGHT),
                "normal style is bold"
            );
            assert_eq!(
                prompt
                    .command_style
                    .foreground,
                Colour::Basic(AnsiColour::Green)
            );
            assert!(
                prompt
                    .command_style
                    .attributes
                    .contains(CellAttributes::UNDERSCORE),
                "command style is underlined"
            );
            assert_eq!(prompt.cstyle, CursorStyle::Underline);
            assert_eq!(prompt.command_cstyle, CursorStyle::Bar);
            assert_eq!(prompt.ccolour, Colour::Basic(AnsiColour::Yellow));
            assert_eq!(prompt.command_ccolour, Colour::Unset);
            assert_eq!(prompt.cmode, ScreenMode::CURSOR_BLINKING);
            assert_eq!(prompt.command_cmode, ScreenMode::empty());
            assert_eq!(prompt.keys, PromptKeys::Vi);
            assert_eq!(prompt.style_str, b"fg=red,bg=blue,bold");
            assert_eq!(prompt.command_style_str, b"fg=green,underscore");
            assert_eq!(prompt.message_format, b"#{message}\xff");
            assert_eq!(prompt.word_separators, b"_-\xfe");
        }
    }

    fn prompt_fixture(core: &CoreState) -> Prompt {
        Prompt {
            string: BString::default(),
            buffer: core
                .utf8()
                .characters(b""),
            state: FindState::default(),
            last: None,
            index: 0,
            callbacks: PromptCallbacks {
                input: Some(Box::new(|_, _, _| PromptResult::PROMPT_CONTINUE)),
                on_free: None,
            },
            alive: Rc::new(std::cell::Cell::new(true)),
            message_format: BString::default(),
            keys: PromptKeys::Emacs,
            word_separators: BString::from("_-"),
            style: Cell::default(),
            command_style: Cell::default(),
            style_str: BString::default(),
            command_style_str: BString::default(),
            cstyle: CursorStyle::Default,
            command_cstyle: CursorStyle::Default,
            ccolour: Colour::Default,
            command_ccolour: Colour::Default,
            cmode: ScreenMode::empty(),
            command_cmode: ScreenMode::empty(),
            r#type: PromptKind::PROMPT_TYPE_COMMAND,
            flags: 0,
            closed: false,
            hindex: [0; 2],
            copied: None,
            completions: Completions::default(),
        }
    }

    #[test]
    fn editing_moves_complete_utf8_cells_and_preserves_the_terminator() {
        let _options = crate::terminal::screen_write::test_support::ScreenOptions::install();
        let core = CoreState::new();
        let mut prompt = prompt_fixture(&core);
        prompt.set_input(core.utf8(), "a界b".as_bytes());
        prompt.index = 1;
        prompt.insert(&[Utf8Char::from_byte(b'x')]);
        assert_eq!(prompt.input_bytes(), "ax界b".as_bytes());
        assert!(prompt.backspace());
        assert!(prompt.delete());
        assert_eq!(prompt.input_bytes(), b"ab");
        assert!(prompt.transpose());
        assert_eq!(prompt.input_bytes(), b"ba");
        prompt.index = 1;
        assert!(prompt.truncate());
        assert_eq!(prompt.input_bytes(), b"b");
        prompt.clear();
        assert_eq!(
            prompt
                .buffer
                .len(),
            1
        );
        assert!(prompt.buffer[0].is_empty());
        assert!(!prompt.backspace());
        assert!(!prompt.delete());
    }

    #[test]
    fn word_motions_distinguish_emacs_vi_and_separator_classes() {
        let core = CoreState::new();
        let mut prompt = prompt_fixture(&core);
        prompt.set_input(core.utf8(), b"  one--two three");
        prompt.index = 0;
        prompt.forward_word(false, WordClass::Separated);
        assert_eq!(prompt.index, 5);
        prompt.forward_word(true, WordClass::Separated);
        assert_eq!(prompt.index, 7);
        prompt.forward_word(true, WordClass::Separated);
        assert_eq!(prompt.index, 11);
        prompt.backward_word(WordClass::Separated);
        assert_eq!(prompt.index, 7);
        prompt.end_word(WordClass::Separated);
        assert_eq!(prompt.index, 9);
        prompt.index = prompt.len();
        prompt.delete_word();
        assert_eq!(prompt.input_bytes(), b"  one--two ");
        let copied = prompt
            .copied
            .clone()
            .unwrap();
        prompt.insert(&copied);
        assert_eq!(prompt.input_bytes(), b"  one--two three");
    }

    #[test]
    fn completion_keeps_following_spaces_and_inserts_bytes_individually() {
        let core = CoreState::new();
        let mut prompt = prompt_fixture(&core);
        prompt.set_input(core.utf8(), b"lis  tail");
        prompt.index = 3;
        assert!(prompt.replace_complete(&core, Some(b"list ")));
        assert_eq!(prompt.input_bytes(), b"list   tail");
        assert_eq!(prompt.index, 5);
        assert_eq!(prompt.completion_range(), None);
        prompt.set_input(core.utf8(), b"list-");
        assert!(!prompt.replace_complete(&core, None));
        assert!(
            prompt
                .completions
                .items
                .len()
                > 1
        );
        assert!(
            prompt
                .completions
                .display
                .as_ref()
                .unwrap()
                .starts_with(b" list-")
        );
    }

    #[test]
    fn completions_deduplicate_in_order_and_hit_test_display_columns() {
        let utf8 = Utf8State::default();
        let mut completions = Completions::default();
        for item in [b"list-a".as_slice(), b"list-b".as_slice(), b"list-a".as_slice()] {
            completions.add(item);
        }
        assert_eq!(completions.prefix(), Some(b"list-".to_vec()));
        completions.show();
        assert_eq!(
            completions
                .display
                .as_ref()
                .unwrap()
                .as_slice(),
            b" list-a list-b"
        );
        assert_eq!(completions.hit_test(&utf8, 0), None);
        assert_eq!(completions.hit_test(&utf8, 1), Some(b"list-a".as_slice()));
        assert_eq!(completions.hit_test(&utf8, 7), None);
        assert_eq!(completions.hit_test(&utf8, 8), Some(b"list-b".as_slice()));
        completions.add(b"list-a\0ignored");
        assert_eq!(
            completions
                .items
                .len(),
            2
        );
    }

    #[test]
    fn paste_stops_at_controls_and_invalid_or_truncated_utf8() {
        let _options = crate::terminal::screen_write::test_support::ScreenOptions::install();
        for input in [b"ab\ncd".as_slice(), b"ab\xffcd".as_slice(), b"ab\xe7\x95".as_slice()] {
            let pasted = prompt_paste_characters(
                _options
                    .core()
                    .utf8(),
                input,
            );
            let bytes: Vec<_> = pasted
                .iter()
                .map(Utf8Char::first_byte)
                .collect();
            assert_eq!(bytes, b"ab");
        }
        let pasted = prompt_paste_characters(
            _options
                .core()
                .utf8(),
            "界x".as_bytes(),
        );
        assert_eq!(pasted.len(), 2);
        assert_eq!(pasted[0].as_bytes(), "界".as_bytes());
    }

    #[test]
    fn flags_keep_the_upstream_order_without_a_trailing_comma() {
        assert_eq!(prompt_flags_to_string(0).as_bytes(), b"");
        assert_eq!(prompt_flags_to_string(PROMPT_SINGLE | PROMPT_COMMANDMODE).as_bytes(), b"SINGLE,COMMANDMODE");
    }

    #[test]
    fn prompt_option_transfer_preserves_raw_bytes() {
        for expected in [Vec::new(), vec![0xff, b'x']] {
            let value = BString::from(expected.clone());
            let actual = prompt_option_bytes(value);

            assert_eq!(actual, expected);
        }
    }

    mod reentrancy {
        use std::cell::Cell as StdCell;
        use std::rc::Rc;

        use crate::app::core::CoreState;

        use super::super::*;

        /// Given key and numeric prompts, when finishing, then callbacks close the prompt even if they continue.
        #[test]
        fn key_and_numeric_callbacks_keep_their_distinct_results() {
            // Given
            let core = crate::app::core::test_core();
            for (flags, input, key, expected, bytes) in [
                (PROMPT_KEY, b"".as_slice(), Key::UP, PromptKeyResult::PROMPT_KEY_CLOSE, b"Up".as_slice()),
                (
                    PROMPT_NUMERIC,
                    b"12".as_slice(),
                    Key::from_char('x'),
                    PromptKeyResult::PROMPT_KEY_NOT_HANDLED,
                    b"12".as_slice(),
                ),
            ] {
                let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
                let capture = Rc::clone(&observed);
                let mut prompt = super::prompt_fixture(&core);
                prompt.flags = flags;
                prompt.set_input(core.utf8(), input);
                prompt
                    .callbacks
                    .input = Some(Box::new(move |_, input, result| {
                    assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
                    *capture.borrow_mut() = input
                        .unwrap()
                        .to_vec();
                    PromptResult::PROMPT_CONTINUE
                }));
                let mut redraw = 0;
                // When
                let result = PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt))
                    .handle_key(key, &mut redraw);
                // Then
                assert!(result == expected, "flags {flags}");
                assert_eq!(*observed.borrow(), bytes, "flags {flags}");
                assert!(prompt.closed, "flags {flags}");
                assert_eq!(redraw, 0, "flags {flags}");
            }
        }

        /// Given an incremental prompt, when inserting and moving, then callback inputs and redraw order stay distinct.
        #[test]
        fn incremental_edits_and_moves_keep_their_callback_protocol() {
            // Given
            let core = crate::app::core::test_core();
            let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
            let capture = Rc::clone(&observed);
            let mut prompt = super::prompt_fixture(&core);
            prompt.flags = PROMPT_INCREMENTAL;
            prompt.last = Some(BString::from("initial"));
            prompt
                .callbacks
                .input = Some(Box::new(move |_, input, result| {
                capture
                    .borrow_mut()
                    .push((
                        input
                            .unwrap()
                            .to_vec(),
                        result.0,
                    ));
                PromptResult::PROMPT_CONTINUE
            }));
            let mut redraw = 0;
            // When
            let mut input = PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt));
            input.incremental_start();
            assert!(input.handle_key(Key::from_char('x'), &mut redraw) == PromptKeyResult::PROMPT_KEY_HANDLED);
            assert_eq!(redraw, 1);
            redraw = 0;
            let moved = input.handle_key(Key::UP, &mut redraw);
            // Then
            assert!(moved == PromptKeyResult::PROMPT_KEY_MOVE);
            assert_eq!(redraw, 0);
            assert_eq!(*observed.borrow(), [(b"=".to_vec(), 1), (b"=x".to_vec(), 1), (b"x".to_vec(), 3)]);
            assert_eq!(prompt.input_bytes(), b"x");
        }

        /// Given a prompt visible in its owner, when an input callback destroys it, then dispatch stops safely.
        #[test]
        fn a_key_callback_can_remove_the_visible_owner() {
            // Given
            let core = crate::app::core::test_core();
            let owner = Rc::new(std::cell::RefCell::new(Some(Box::new(super::prompt_fixture(&core)))));
            let capture = Rc::clone(&owner);
            let freed = Rc::new(StdCell::new(false));
            let on_free = Rc::clone(&freed);
            {
                let mut slot = owner.borrow_mut();
                let prompt = slot
                    .as_mut()
                    .unwrap();
                prompt.flags = PROMPT_KEY;
                prompt
                    .callbacks
                    .on_free = Some(Box::new(move || on_free.set(true)));
                prompt
                    .callbacks
                    .input = Some(Box::new(move |_, _, _| {
                    assert!(
                        capture
                            .borrow()
                            .is_some(),
                        "callbacks still see their owner"
                    );
                    drop(
                        capture
                            .borrow_mut()
                            .take(),
                    );
                    PromptResult::PROMPT_CONTINUE
                }));
            }
            let mut redraw = 0;
            // When
            let result = PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| {
                if let Some(prompt) = owner
                    .borrow_mut()
                    .as_deref_mut()
                {
                    edit(prompt);
                }
            })
            .handle_key(Key::UP, &mut redraw);
            // Then
            assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
            assert!(freed.get(), "free callback runs during input callback");
            assert!(
                owner
                    .borrow()
                    .is_none()
            );
        }

        /// Given an empty accepted input and cancellation, when callbacks run, then absence stays distinct.
        #[test]
        fn cancellation_is_distinct_from_an_empty_input() {
            // Given
            let core = CoreState::new();
            let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
            let capture = Rc::clone(&observed);
            let mut prompt = super::prompt_fixture(&core);
            prompt
                .callbacks
                .input = Some(Box::new(move |_, input, _| {
                let bytes = input.map(<[u8]>::to_vec);
                capture
                    .borrow_mut()
                    .push(bytes);
                PromptResult::PROMPT_CONTINUE
            }));
            // When
            let call = prompt.prepare_callback(Some(Vec::new()), PromptKeyResult::PROMPT_KEY_CLOSE);
            PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt)).fire_callback(call);
            let call = prompt.prepare_callback(None, PromptKeyResult::PROMPT_KEY_CLOSE);
            PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt)).fire_callback(call);
            // Then
            assert_eq!(*observed.borrow(), [Some(Vec::new()), None]);
        }

        /// Given non-UTF-8 callback bytes, when dispatched, then no text conversion changes them.
        #[test]
        fn callback_input_preserves_non_utf8_bytes() {
            // Given
            let core = CoreState::new();
            let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
            let capture = Rc::clone(&observed);
            let mut prompt = super::prompt_fixture(&core);
            prompt
                .callbacks
                .input = Some(Box::new(move |_, input, _| {
                *capture.borrow_mut() = input
                    .unwrap()
                    .to_vec();
                PromptResult::PROMPT_CONTINUE
            }));
            let input = b"\xffx";
            // When
            let call = prompt.prepare_callback(Some(input.to_vec()), PromptKeyResult::PROMPT_KEY_HANDLED);
            PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt)).fire_callback(call);
            // Then
            assert_eq!(*observed.borrow(), b"\xffx");
        }

        #[test]
        fn callback_can_drop_its_prompt_without_dropping_the_active_closure() {
            let core = CoreState::new();
            let slot = Rc::new(std::cell::RefCell::new(None));
            let callback_slot = Rc::clone(&slot);
            let callback: PromptCallback = Box::new(move |_, _, _| {
                drop(
                    callback_slot
                        .borrow_mut()
                        .take(),
                );
                PromptResult::PROMPT_CLOSE
            });
            let mut owner = Box::new(super::prompt_fixture(&core));
            owner
                .callbacks
                .input = Some(callback);
            let alive = Rc::clone(&owner.alive);
            let call = owner.prepare_callback(Some(b"ignored".to_vec()), PromptKeyResult::PROMPT_KEY_HANDLED);
            *slot.borrow_mut() = Some(owner);
            let dropped = PromptInput::new(&core, |edit: &mut dyn FnMut(&mut Prompt)| {
                if let Some(prompt) = slot
                    .borrow_mut()
                    .as_deref_mut()
                {
                    edit(prompt);
                }
            })
            .fire_callback(call);

            assert!(dropped);
            assert!(!alive.get());
            assert!(
                slot.borrow()
                    .is_none()
            );
        }
    }
}
