use super::PromptBorrow;
use super::PromptIdentity;
use crate::client::ClientPins;
use crate::emulator::screen::CursorStyle;
use crate::emulator::screen::ScreenMode;
use crate::format::FormatTree;
use crate::format::{FormatBorrow, FormatFlags, FormatTag};
use crate::kernel::cell::Cell;
use crate::kernel::colour::Colour;
use crate::kernel::option_choices::ModeKeys;
use crate::kernel::packed_char::PackedUtf8Char;
use crate::kernel::style::Style;
use crate::kernel::target::ResolvedTarget;
use crate::language::catalogue::registration::visit_command_names;
use crate::queue::QueueStore;
use bstr::BString;
use std::borrow::Cow;
use std::rc::Rc;

use crate::ui::prompt::history_view::PromptHistoryView;
use crate::ui::prompt::options::{PromptOptions, prompt_option_bytes};

use crate::platform::text_diagnostics::{Utf8CharExt, WidthTableExt};
use crate::text::utf8::Utf8Char;
use crate::text::utf8::Utf8DecodeStatus;
use crate::text::width::WidthTable;

use super::PromptFlags;
use super::PromptKind;
use super::prompt_drawing::PromptDrawing;
use super::prompt_input::{PromptCallbackAction, PromptFire, PromptKeyAction};
use super::prompt_layout_data::{PromptLayout, PromptLayoutData};
use crate::platform::log::LogBytes;

use crate::kernel::error::bytes::build_bytes;
use crate::kernel::key::Key;
use crate::kernel::key::KeyModifiers;
use crate::platform::bytes::c_string_bytes;

/// Result of local prompt editing, separating completed edits from operations requiring owner orchestration.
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

/// Prompt editing key family selected by `status-keys`; vi additionally tracks command mode in flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKeys {
    Emacs,
    Vi,
}

/// Vi translation outcome: consume a mode key, apply an editing key, or insert the original character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptTranslation {
    Ignore,
    Edit,
    Insert,
}

impl From<i32> for PromptKeys {
    /// Selects vi only for its exact option value; all other values use Emacs editing.
    fn from(value: i32) -> Self {
        if value == ModeKeys::Vi as i32 {
            Self::Vi
        } else {
            Self::Emacs
        }
    }
}
/// Owner-held editable prompt with its target, history cursors, appearance and callback lifetime.
/// Mirrors `struct prompt`. The character buffer always ends with an empty sentinel and the cursor
/// stays at or before that sentinel; callbacks are temporarily removed while owner borrows are released.
pub struct Prompt {
    string: BString,
    buffer: Vec<Utf8Char>,
    state: ResolvedTarget,
    last: Option<BString>,
    index: usize,
    alive: Rc<PromptIdentity>,
    input_ready: bool,
    message_format: BString,
    keys: PromptKeys,
    word_separators: BString,
    style: Cell,
    command_style: Cell,
    style_str: BString,
    command_style_str: BString,
    cstyle: CursorStyle,
    command_cstyle: CursorStyle,
    ccolour: Colour,
    command_ccolour: Colour,
    cmode: ScreenMode,
    command_cmode: ScreenMode,
    r#type: PromptKind,
    flags: PromptFlags,
    closed: bool,
    hindex: [u32; 2],
    copied: Option<Vec<Utf8Char>>,
    completions: Completions,
}

/// Word-motion policy: configured separator classes or whitespace-only vi big words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WordClass {
    Separated,
    SpaceDelimited,
}

impl WordClass {
    /// Chooses the borrowed separator set; space-delimited words deliberately use no extra separators.
    fn separators(self, configured: &[u8]) -> &[u8] {
        match self {
            Self::Separated => configured,
            Self::SpaceDelimited => b"",
        }
    }
}

/// Owned, deduplicated command-completion candidates and their optional space-prefixed display text.
/// Replaces tmux's completion array; candidates retain raw bytes and display is cleared on ordinary key input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Completions {
    items: Vec<BString>,
    display: Option<BString>,
}

impl Completions {
    /// Adds a candidate only if its first-NUL byte prefix is not already stored.
    /// Port of `prompt_complete_add()`; comparison is byte-exact rather than Unicode-normalized.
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

    /// Collects command names and configured aliases matching a byte prefix, deduplicated and sorted.
    /// Port of `prompt_complete_commands()`; aliases contribute only the name before their first equals sign.
    fn commands(input: PromptBorrow<'_>, prefix: &[u8]) -> Self {
        let mut matches = Self::default();
        visit_command_names(|name| {
            if name.starts_with(prefix) {
                matches.add(name);
            }
        });
        let globals = input.globals();
        let aliases = globals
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

    /// Computes candidates' longest common byte prefix, or `None` when there are no candidates.
    /// Port of `prompt_complete_prefix()`; the common prefix may itself be empty.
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

    /// Replaces the display cache with one leading space per candidate, in candidate order.
    /// Port of `prompt_store_complete()`'s display construction.
    fn show(&mut self) {
        let mut display = BString::default();
        for item in &self.items {
            display.push(b' ');
            display.extend_from_slice(item);
        }
        self.display = Some(display);
    }

    /// Maps a display-relative column to a candidate's half-open text area, excluding separating spaces.
    /// Returns `None` outside candidate text; widths use the role's current width table.
    fn hit_test(&self, utf8: &WidthTable, column: u32) -> Option<&[u8]> {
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
    /// Borrows the lifetime identity shared with in-flight prompt input.
    pub(crate) fn alive(&self) -> &Rc<PromptIdentity> {
        &self.alive
    }

    /// Updates callback readiness after the original prompt's input is restored.
    pub(crate) fn set_input_ready(&mut self, input_ready: bool) {
        self.input_ready = input_ready;
    }

    /// Updates closure state after input finishes for the original prompt.
    pub(crate) fn set_closed(&mut self, closed: bool) {
        self.closed = closed;
    }

    /// Transfers callback ownership into a newly initialized prompt.
    /// Port of `prompt_create()`; requires a callback container and expands initial input unless `NO_FORMAT`.
    /// Incremental prompts retain that input as the last search while starting with an empty editable buffer.
    pub fn new(input: PromptBorrow<'_>, options: PromptOptions) -> Box<Self> {
        let widths = input.widths();
        let (style, style_str, cstyle, ccolour, cmode) = options
            .normal
            .into_parts();
        let (command_style, command_style_str, command_cstyle, command_ccolour, command_cmode) = options
            .command
            .into_parts();
        let continuation = options
            .continuation
            .expect("prompt continuation missing");
        let mut prompt = Box::new(Prompt {
            string: prompt_option_bytes(options.prompt),
            buffer: widths.characters(b""),
            state: ResolvedTarget::ZEROED,
            last: None,
            index: 0,
            alive: Rc::new(PromptIdentity::new(continuation, options.waiting_item, options.client)),
            input_ready: true,
            message_format: options
                .message_format
                .unwrap_or_default(),
            keys: if options.vi_keys {
                PromptKeys::Vi
            } else {
                PromptKeys::Emacs
            },
            word_separators: options.word_separators,
            style,
            command_style,
            style_str,
            command_style_str,
            cstyle,
            command_cstyle,
            ccolour,
            command_ccolour,
            cmode,
            command_cmode,
            r#type: options.kind,
            flags: options.flags,
            closed: false,
            hindex: [0; 2],
            copied: None,
            completions: Completions::default(),
        });
        let mut formats = FormatTree::new(input.formats(), None, None, FormatTag::None, FormatFlags::empty());
        if let Some(target) = options
            .target
            .as_ref()
        {
            formats.defaults_by_key(None, target.session, target.winlink, target.pane);
            prompt.state = *target;
        } else {
            // Clearing the absent target leaves its index unset, unlike zero initialization.
            prompt
                .state
                .index = None;
            formats.defaults_by_key(None, None, None, None);
        }
        let input_bytes = crate::platform::bytes::c_string_bytes(&options.input);
        let input = if options
            .flags
            .contains(PromptFlags::NO_FORMAT)
        {
            BString::from(input_bytes)
        } else {
            formats.expand_time(input_bytes)
        };
        if options
            .flags
            .contains(PromptFlags::INCREMENTAL)
        {
            prompt.last = Some(prompt_option_bytes(input));
        } else {
            prompt.buffer = widths.characters(&input);
        }
        prompt.index = prompt.len();
        prompt
    }

    // Retaining the empty final cell keeps the same boundary semantics for word motions.
    /// Counts editable characters, excluding the required trailing empty sentinel.
    fn len(&self) -> usize {
        self.buffer
            .len()
            - 1
    }

    /// Copies editable characters' raw encodings without the trailing sentinel or C-string truncation.
    fn input_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for character in &self.buffer[..self.len()] {
            bytes.extend_from_slice(character.as_bytes());
        }
        bytes
    }

    /// Builds owned incremental-search input with its direction/action prefix before the current text.
    fn incremental_input(&self, prefix: u8) -> Vec<u8> {
        build_bytes(|input| {
            input.bytes(&[prefix]);
            for character in &self.buffer[..self.len()] {
                input.bytes(character.as_bytes());
            }
        })
    }

    /// Measures the first `count` buffer characters in terminal columns; `count` must be within the buffer.
    fn columns(&self, count: usize) -> u32 {
        self.buffer[..count]
            .iter()
            .map(|character| u32::from(character.width()))
            .sum()
    }

    /// Decodes replacement input with its trailing empty sentinel and places the cursor at the end.
    fn set_input(&mut self, utf8: &WidthTable, input: &[u8]) {
        self.buffer = utf8.characters(input);
        self.index = self.len();
    }

    /// Inserts editable characters at the cursor and advances it, retaining the existing end sentinel.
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

    /// Deletes the character before the cursor; returns `false` without mutation at the start.
    fn backspace(&mut self) -> bool {
        if self.index == 0 {
            return false;
        }
        self.index -= 1;
        self.buffer
            .remove(self.index);
        true
    }

    /// Deletes the character at the cursor, but never its end sentinel; returns `false` at the end.
    fn delete(&mut self) -> bool {
        if self.index == self.len() {
            return false;
        }
        self.buffer
            .remove(self.index);
        true
    }

    /// Empties editable input, restoring the sentinel and resetting the cursor to zero.
    fn clear(&mut self) {
        self.buffer
            .clear();
        self.buffer
            .push(Utf8Char::EMPTY);
        self.index = 0;
    }

    /// Deletes input from the cursor onward and restores its sentinel; returns `false` at the end.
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

    /// Swaps the two characters ending just beyond the cursor, or ending at the input end.
    /// Advances to that pair's end; returns `false` when fewer than two characters precede it.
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

    /// Moves across one whitespace/separator class without crossing the end sentinel.
    /// Port of `prompt_forward_word()`; vi skips following spaces, while Emacs skips leading spaces.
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

    /// Moves to the last character of the next word class, or the sentinel when no word remains.
    /// Port of `prompt_end_word()` using the selected separator policy.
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

    /// Moves to the start of the preceding whitespace-delimited separator class, stopping at input start.
    /// Port of `prompt_backward_word()`; uses configured separators only for separated words.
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

    /// Deletes the preceding separated word into the prompt's private paste buffer and retreats the cursor.
    /// Word-delete portion of `prompt_key()`; even an empty deletion replaces the private paste buffer.
    fn delete_word(&mut self) {
        let end = self.index;
        self.backward_word(WordClass::Separated);
        self.copied = Some(
            self.buffer
                .drain(self.index..end)
                .collect(),
        );
    }

    /// Finds the space-delimited character range around the position before the cursor.
    /// Returns `None` when the computed endpoints are reversed; ranges exclude the sentinel.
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

    /// Replaces the current completion word with explicit bytes or command-name completion.
    /// Port of `prompt_replace_complete()`; inserts bytes individually and moves the cursor past them.
    /// Returns `false` for a missing range, a word of at least 64 bytes, or no automatic replacement;
    /// automatic completion may still update the candidate display without replacing input.
    fn replace_complete(&mut self, input: PromptBorrow<'_>, replacement: Option<&[u8]>) -> bool {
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
                let Some(bytes) = self.complete(input, &word, range.start) else {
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

    /// Completes a nonempty first command word, adding a space for a unique candidate.
    /// Port of `prompt_complete()`; returns `None` for other prompt kinds/offsets, no matches, or no extension.
    /// Multiple matches with an unchanged common prefix replace the displayed candidate list instead.
    fn complete(&mut self, input: PromptBorrow<'_>, word: &[u8], offset: usize) -> Option<Vec<u8>> {
        if self.r#type != PromptKind::PROMPT_TYPE_COMMAND || offset != 0 || word.is_empty() {
            return None;
        }
        let mut matches = Completions::commands(input, word);
        for (index, item) in matches
            .items
            .iter()
            .enumerate()
        {
            crate::log_debug!("complete {index}: {}", LogBytes::new(item));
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

    /// Applies local cursor/text edits and classifies operations needing history, paste or callbacks.
    /// Editing portion of `prompt_key()`; never invokes user input callbacks itself.
    fn edit_key(&mut self, key: Key) -> PromptEdit {
        // Step 1: word motions all use the changed-input continuation, even when clamped.
        if self.edit_word_key(key) {
            return PromptEdit::Changed;
        }
        // Step 2: classify local edits and operations that need live history, paste or callbacks.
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
                if self
                    .flags
                    .contains(PromptFlags::BACKSPACE_EXIT)
                    && self.len() == 0
                {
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
            8589934619 | 35184372088944 => return PromptEdit::HistoryUp,
            8589934620 | 35184372088942 => return PromptEdit::HistoryDown,
            35184372088953 => return PromptEdit::Paste,
            35184372088948 => self.transpose(),
            13 | 10 => return PromptEdit::Accept,
            27 | 35184372088923 | 35184372088931 | 35184372088935 => return PromptEdit::Cancel,
            35184372088946
                if self
                    .flags
                    .contains(PromptFlags::INCREMENTAL) =>
            {
                return PromptEdit::Search(b'-');
            }
            35184372088947
                if self
                    .flags
                    .contains(PromptFlags::INCREMENTAL) =>
            {
                return PromptEdit::Search(b'+');
            }
            35184372088946 | 35184372088947 => false,
            35184372088950 => {
                self.flags
                    .insert(PromptFlags::QUOTE_NEXT);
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

    /// Applies the word-motion cases of `prompt_key()` with their distinct vi/emacs separator rules.
    /// Reports recognition, not cursor movement: recognized motions always follow the changed path in C.
    fn edit_word_key(&mut self, key: Key) -> bool {
        match u64::from(key) {
            35192962023454 | 17592186044518 => self.forward_word(false, WordClass::Separated),
            9007199254741061 => self.end_word(WordClass::SpaceDelimited),
            9007199254741093 => self.end_word(WordClass::Separated),
            9007199254741079 => self.forward_word(true, WordClass::SpaceDelimited),
            9007199254741111 => self.forward_word(true, WordClass::Separated),
            9007199254741058 => self.backward_word(WordClass::SpaceDelimited),
            35192962023453 | 17592186044514 => self.backward_word(WordClass::Separated),
            _ => return false,
        }
        true
    }
    /// Edits one key and prepares an owned action for the input adapter to finish outside owner borrows.
    /// Port of `prompt_key()`'s editing stage: updates history, paste, quote/vi state and redraw requests,
    /// but defers user callbacks. Accepted nonempty C-string input is stored in history before callback delivery.
    pub(super) fn handle_key(
        &mut self,
        input: PromptBorrow<'_>,
        mut key: Key,
        redraw: &mut i32,
    ) -> PromptKeyAction {
        // Step 1: clear transient state and handle raw key/numeric/literal-input policies first.
        self.closed = false;
        self.completions = Completions::default();
        let flags = self.flags;
        if flags.contains(PromptFlags::KEY) {
            let name = key.name(input.characters(), false);
            return self.callback_action(
                Some(name.into()),
                PromptKeyResult::PROMPT_KEY_CLOSE,
                PromptCallbackAction::Key,
            );
        }
        key = prompt_keypad_key(key.without_flags());
        let mut prefix = b'=';
        let result = PromptKeyResult::PROMPT_KEY_HANDLED;
        let mut insert = true;
        if flags.contains(PromptFlags::NUMERIC) {
            if !(key >= Key::from_char('0') && key <= Key::from_char('9')) {
                let input = self.input_bytes();
                return self.callback_action(
                    Some(input),
                    PromptKeyResult::PROMPT_KEY_CLOSE,
                    PromptCallbackAction::Numeric,
                );
            }
        } else if flags.intersects(PromptFlags::SINGLE | PromptFlags::QUOTE_NEXT) {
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
            self.flags
                .remove(PromptFlags::QUOTE_NEXT);
        } else {
            // Step 2: translate vi keys, then execute editing rules without firing user callbacks.
            if let Some(action) = self.handle_edit_key(input, &mut key, redraw, &mut prefix, &mut insert) {
                return action;
            }
        }
        // Step 3: insertion shares the single-character closure rule before incremental delivery.
        if insert {
            return self.insert_key(input, key, result, prefix);
        }
        PromptKeyAction::Changed(result, prefix)
    }

    /// Translates the editable portion of `prompt_key()` and checks incremental movement before mutation.
    /// `None` continues to insertion/changed handling; returned actions must run outside the owner borrow.
    fn handle_edit_key(
        &mut self,
        input: PromptBorrow<'_>,
        key: &mut Key,
        redraw: &mut i32,
        prefix: &mut u8,
        insert: &mut bool,
    ) -> Option<PromptKeyAction> {
        let translation = if self.keys == PromptKeys::Vi {
            self.translate_key(*key, key, redraw)
        } else {
            PromptTranslation::Edit
        };
        if translation == PromptTranslation::Ignore {
            return Some(PromptKeyAction::Finished(PromptKeyResult::PROMPT_KEY_HANDLED));
        }
        if translation != PromptTranslation::Insert {
            if self.is_move_key(*key) {
                let input = self.input_bytes();
                return Some(self.callback_action(
                    Some(input),
                    PromptKeyResult::PROMPT_KEY_MOVE,
                    PromptCallbackAction::Move,
                ));
            }
            let edit = self.edit_key(*key);
            *insert = false;
            return self.apply_edit(input, edit, redraw, prefix, insert);
        }
        None
    }

    /// Finishes classified local edits using live history/paste inputs, leaving callbacks owned by the action.
    /// Port of `prompt_key()`'s process-key cases; `None` continues to the shared changed-input path.
    ///
    /// # Panics
    /// Panics if an incremental prompt lacks its initialized saved input.
    fn apply_edit(
        &mut self,
        input: PromptBorrow<'_>,
        edit: PromptEdit,
        redraw: &mut i32,
        prefix: &mut u8,
        insert: &mut bool,
    ) -> Option<PromptKeyAction> {
        let result = PromptKeyResult::PROMPT_KEY_HANDLED;
        match edit {
            PromptEdit::Unchanged => {
                *redraw = 1;
                return Some(PromptKeyAction::Finished(result));
            }
            PromptEdit::Changed => {}
            PromptEdit::Complete => {
                if !self.replace_complete(input, None) {
                    *redraw = 1;
                    return Some(PromptKeyAction::Finished(result));
                }
            }
            PromptEdit::HistoryUp | PromptEdit::HistoryDown => {
                if !self.edit_history(input, edit) {
                    *redraw = 1;
                    return Some(PromptKeyAction::Finished(result));
                }
            }
            PromptEdit::Paste => {
                if !self.edit_paste(input) {
                    *redraw = 1;
                    return Some(PromptKeyAction::Finished(result));
                }
            }
            PromptEdit::Accept => {
                return Some(self.accept_input(input));
            }
            PromptEdit::Cancel => {
                return Some(self.callback_action(
                    None,
                    PromptKeyResult::PROMPT_KEY_CLOSE,
                    PromptCallbackAction::Done,
                ));
            }
            PromptEdit::Search(direction) => {
                if self.len() == 0 {
                    let last = self
                        .last
                        .as_deref()
                        .expect("incremental prompt has its initial input");
                    self.buffer = input
                        .widths()
                        .characters(last);
                    self.index = self.len();
                } else {
                    *prefix = direction;
                }
            }
            PromptEdit::Insert => *insert = true,
        }
        None
    }

    /// Replaces input with owned history bytes while keeping navigation cursors local to this prompt.
    /// History-up at its boundary reports no edit; history-down retains its empty-input sentinel.
    fn edit_history(&mut self, input: PromptBorrow<'_>, edit: PromptEdit) -> bool {
        let mut indices = self.hindex;
        let history = if edit == PromptEdit::HistoryUp {
            input
                .history()
                .up(&mut indices, self.r#type)
        } else {
            Some(
                input
                    .history()
                    .down(&mut indices, self.r#type),
            )
        };
        self.hindex = indices;
        let Some(history) = history else { return false };
        self.set_input(input.widths(), &history);
        true
    }

    /// Pastes the private copied text when present, otherwise the printable prefix of the live top buffer.
    /// An empty private copy still wins over the buffer; only an absent source reports no edit.
    fn edit_paste(&mut self, input: PromptBorrow<'_>) -> bool {
        let copied = self
            .copied
            .clone();
        let characters = match copied {
            Some(copied) => copied,
            None => {
                let Some(paste) = input
                    .buffers()
                    .get_top()
                else {
                    return false;
                };
                prompt_paste_characters(input.widths(), paste.data())
            }
        };
        self.insert(&characters);
        true
    }

    /// Stores accepted nonempty C-string history before preparing `prompt_key()`'s completion callback.
    ///
    /// # Panics
    /// Panics if global history-limit options have not been initialized.
    fn accept_input(&mut self, input: PromptBorrow<'_>) -> PromptKeyAction {
        let bytes = self.input_bytes();
        let history_bytes = c_string_bytes(&bytes);
        if !history_bytes.is_empty() {
            let limit = {
                let options = input
                    .globals()
                    .global_options()
                    .borrow();
                options
                    .get_only(b"prompt-history-limit")
                    .expect("global prompt history limit is initialized")
                    .required_number(b"prompt-history-limit") as usize
            };
            PromptHistoryView::new(input.history()).add(history_bytes, self.r#type, limit);
        }
        self.callback_action(Some(bytes), PromptKeyResult::PROMPT_KEY_CLOSE, PromptCallbackAction::Done)
    }

    /// Runs `prompt_key()`'s append-key phase without callbacks, preserving control-byte display widths.
    /// Single input prepares a callback only when exactly one character remains after insertion.
    fn insert_key(
        &mut self,
        input: PromptBorrow<'_>,
        key: Key,
        mut result: PromptKeyResult,
        prefix: u8,
    ) -> PromptKeyAction {
        let bits = u64::from(key);
        let mut character = if bits <= 0x7f {
            Utf8Char::from_byte(bits as u8)
        } else if key.is_unicode() {
            input
                .characters()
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
        if self
            .flags
            .contains(PromptFlags::SINGLE)
        {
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
        PromptKeyAction::Changed(result, prefix)
    }
    /// Shares this prompt's lifetime identity without keeping the prompt itself alive.
    pub(crate) fn identity(&self) -> Rc<PromptIdentity> {
        Rc::clone(&self.alive)
    }

    /// Tests allocation identity rather than the liveness boolean, distinguishing replacement prompts.
    pub(crate) fn has_identity(&self, identity: &Rc<PromptIdentity>) -> bool {
        Rc::ptr_eq(&self.alive, identity)
    }

    /// Takes exclusive callback ownership for later execution, retaining owned input and prompt identity.
    /// Requires an installed, inactive input callback; nested preparation before restoration panics.
    fn prepare_callback(&mut self, input: Option<Vec<u8>>, key: PromptKeyResult) -> PromptFire {
        assert!(self.input_ready, "prompt input callback already active");
        self.input_ready = false;
        PromptFire {
            identity: Rc::clone(&self.alive),
            continuation: self
                .alive
                .continuation_mut()
                .take()
                .expect("prompt input callback already active"),
            input,
            key,
        }
    }

    /// Packages a prepared callback with the rule to apply after it runs outside the prompt borrow.
    fn callback_action(
        &mut self,
        input: Option<Vec<u8>>,
        key: PromptKeyResult,
        action: PromptCallbackAction,
    ) -> PromptKeyAction {
        PromptKeyAction::Callback(self.prepare_callback(input, key), action)
    }

    /// Prepares prefixed incremental input, taking the callback; non-incremental prompts return `None`.
    pub(super) fn incremental_callback(&mut self, prefix: u8) -> Option<PromptFire> {
        if !self
            .flags
            .contains(PromptFlags::INCREMENTAL)
        {
            return None;
        }
        let input = self.incremental_input(prefix);
        Some(self.prepare_callback(Some(input), PromptKeyResult::PROMPT_KEY_HANDLED))
    }
    /// Replaces the prompt message and input using its original format target and input policy.
    /// Port of `prompt_update()`; format expansion can reenter the root and input replacement resets editing state.
    pub fn update(&mut self, input: PromptBorrow<'_>, message: &[u8], bytes: &[u8]) {
        let (target, no_format) = self.update_target();
        self.set_message(message);
        let bytes = prompt_update_input(input.formats(), &target, no_format, bytes);
        self.update_input(input.widths(), &bytes);
    }
    /// Whether input has closed this prompt, before its owner takes it away.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Copies the original format target and literal-input policy so expansion can run without this borrow.
    pub(crate) fn update_target(&self) -> (ResolvedTarget, bool) {
        (
            self.state,
            self.flags
                .contains(PromptFlags::NO_FORMAT),
        )
    }

    /// Replaces raw label bytes up to their first NUL, deferring label format expansion until layout.
    pub(crate) fn set_message(&mut self, message: &[u8]) {
        self.string = prompt_option_bytes(BString::from(message));
    }

    /// Replaces decoded input, moves to its end, and resets history cursors, closure and completion display.
    pub(crate) fn update_input(&mut self, utf8: &WidthTable, input: &[u8]) {
        self.set_input(utf8, input);
        self.hindex = [0; 2];
        self.closed = false;
        self.completions = Completions::default();
    }
    /// Selects a clicked completion when input is at its end and the display fits the supplied area.
    /// Port of `prompt_mouse_complete()`; a candidate replaces the word with raw bytes and a trailing space.
    /// Returns not-handled outside the display; clicks in its separating spaces are handled without replacement.
    fn mouse_complete(
        &mut self,
        input: PromptBorrow<'_>,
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
        let widths = input.widths();
        if clicked
            >= widths
                .width(display)
                .min(aw - (cx - ax))
        {
            return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
        }
        if let Some(item) = self
            .completions
            .hit_test(widths, clicked)
        {
            let mut replacement = item.to_vec();
            replacement.push(b' ');
            if self.replace_complete(input, Some(&replacement)) {
                self.completions = Completions::default();
                if let Some(redraw) = redraw {
                    *redraw = 1;
                }
            }
        }
        PromptKeyResult::PROMPT_KEY_HANDLED
    }
    /// Borrows a drawing projection, choosing normal/vi appearance and completions only at input end.
    fn draw_data(&self, utf8: &WidthTable) -> PromptDrawing<'_> {
        let cursor = if self
            .flags
            .contains(PromptFlags::COMMAND_MODE)
        {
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
        PromptDrawing::new(self.layout_data(utf8), Cow::Borrowed(&self.buffer[..self.len()]), completion, cursor)
    }

    /// Copies all drawing data so later format expansion and screen writes do not retain an owner borrow.
    pub(crate) fn drawing(&self, utf8: &WidthTable) -> PromptDrawing<'static> {
        self.draw_data(utf8)
            .into_owned()
    }

    /// Captures layout inputs using current command-mode appearance and column widths without expanding formats.
    pub(super) fn layout_data(&self, utf8: &WidthTable) -> PromptLayoutData<'_> {
        let (style, style_text) = if self
            .flags
            .contains(PromptFlags::COMMAND_MODE)
        {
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
    /// Applies an already-measured click, preferring completion selection before input cursor movement.
    /// Mouse-edit portion of `prompt_mouse()`; clamps to input, clears completions on movement, and sets redraw.
    pub(super) fn apply_mouse(
        &mut self,
        input: PromptBorrow<'_>,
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
        if prompt
            .flags
            .contains(PromptFlags::QUOTE_NEXT)
        {
            input_width += 1;
        }
        let result = prompt.mouse_complete(
            input,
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
    /// Translates vi insertion/command-mode keys into shared editing operations or consumes mode changes.
    /// Port of `prompt_translate_key()`; mutates command-mode flags, cursor and redraw as keys switch modes.
    /// `new_key` is meaningful only for edit/insert outcomes; ignored keys need no translated value.
    fn translate_key(&mut self, key: Key, new_key: &mut Key, redraw: &mut i32) -> PromptTranslation {
        if !self
            .flags
            .contains(PromptFlags::COMMAND_MODE)
        {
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
                    self.flags
                        .insert(PromptFlags::COMMAND_MODE);
                    if self.index != 0 {
                        self.index -= 1;
                    }
                    *redraw = 1;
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
                self.flags
                    .remove(PromptFlags::COMMAND_MODE);
                *redraw = 1;
            }
            83 => {
                self.flags
                    .remove(PromptFlags::COMMAND_MODE);
                *redraw = 1;
                *new_key = Key::from_char('u') | KeyModifiers::CTRL;
                return PromptTranslation::Edit;
            }
            105 => {
                self.flags
                    .remove(PromptFlags::COMMAND_MODE);
                *redraw = 1;
                return PromptTranslation::Ignore;
            }
            27 | 35184372088923 => return PromptTranslation::Ignore,
            _ => {}
        }
        *new_key = match u64::from(key) {
            65 | 36 => Key::END,
            73 | 48 | 94 => Key::HOME,
            67 | 68 => Key::from_char('k') | KeyModifiers::CTRL,
            8589934599 | 88 => Key::BSPACE,
            98 => Key::from_char('b') | KeyModifiers::META,
            66 => Key::from_char('B') | KeyModifiers::VI,
            100 => Key::from_char('u') | KeyModifiers::CTRL,
            101 => Key::from_char('e') | KeyModifiers::VI,
            69 => Key::from_char('E') | KeyModifiers::VI,
            119 => Key::from_char('w') | KeyModifiers::VI,
            87 => Key::from_char('W') | KeyModifiers::VI,
            112 => Key::from_char('y') | KeyModifiers::CTRL,
            113 => Key::from_char('c') | KeyModifiers::CTRL,
            115 | 8589934613 | 120 => Key::DC,
            8589934620 | 106 => Key::DOWN,
            8589934621 | 104 => Key::LEFT,
            97 | 8589934622 | 108 => Key::RIGHT,
            8589934619 | 107 => Key::UP,
            35184372088936 | 35184372088931 | 10 | 13 => return PromptTranslation::Edit,
            _ => return PromptTranslation::Ignore,
        };
        PromptTranslation::Edit
    }
    /// Identifies incremental-search navigation keys delegated to the input callback rather than local editing.
    /// Port of `prompt_check_move()`; `EDIT_ARROWS` keeps left/right arrows as editing keys.
    fn is_move_key(&self, key: Key) -> bool {
        if !self
            .flags
            .contains(PromptFlags::INCREMENTAL)
        {
            return false;
        }
        match u64::from(key) {
            8589934619 | 8589934620 | 8589934617 | 8589934616 => {}
            8589934621 | 8589934622 => {
                if self
                    .flags
                    .contains(PromptFlags::EDIT_ARROWS)
                {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
}

impl Prompt {
    /// Releases the prompt at its owner's explicit release point, after the owner has detached it.
    /// Port of `prompt_free()`'s callback lifecycle: marks the identity dead, runs the one-shot free
    /// callback (which may reenter prompt owners), then drops the input callback; captured input calls
    /// can observe destruction afterward.
    pub fn free(self: Box<Self>) -> PromptFreed {
        self.alive
            .free();
        PromptFreed {
            prompt: self,
        }
    }
}

/// Detached prompt retained until its original release point has settled the waiting item and data.
pub struct PromptFreed {
    prompt: Box<Prompt>,
}

impl PromptFreed {
    /// Continues the item before releasing prepared resources; in-flight input owns its deferred release.
    pub fn release(
        self,
        queue: &QueueStore,
        pins: ClientPins<'_>,
        panes: &crate::ui::pane_ui_state::PaneUiState,
    ) {
        if let super::continuation::PromptClient::Pane {
            pane,
            data,
        } = self
            .prompt
            .alive
            .client()
            && let Some(ui) = panes
                .records()
                .borrow_mut()
                .get_mut(*pane)
        {
            ui.forget_prompt_data(data);
        }
        if let Some(item) = self
            .prompt
            .alive
            .take_waiting_item()
        {
            queue.continue_item(item);
        }
        let continuation = self
            .prompt
            .alive
            .continuation_mut()
            .take();
        if let Some(continuation) = continuation {
            continuation.release(pins);
        }
    }
}

impl Drop for Prompt {
    /// Bare drop only marks the identity dead and runs no callback. It is reserved for whole-repository
    /// shutdown disposal and for mode-local prompts, which never carry `on_free`; owners release through `free`.
    fn drop(&mut self) {
        self.alive
            .discard();
    }
}

/// Input-dispatch outcome mirroring `enum prompt_key_result`: ignored, consumed, close, or navigation.
/// A close result is distinct from the prompt's closed state, which its owner checks after callbacks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PromptKeyResult(u32);
impl PromptKeyResult {
    pub const PROMPT_KEY_NOT_HANDLED: Self = Self(0);
    pub const PROMPT_KEY_HANDLED: Self = Self(1);
    pub const PROMPT_KEY_CLOSE: Self = Self(2);
    pub const PROMPT_KEY_MOVE: Self = Self(3);
}
/// User callback's choice to retain or close the originating prompt, mirroring `enum prompt_result`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PromptResult(u32);
impl PromptResult {
    pub const PROMPT_CONTINUE: Self = Self(0);
    pub const PROMPT_CLOSE: Self = Self(1);
}

/// Builds replacement input with its first-NUL boundary, expanding time/formats unless literal input is requested.
/// Input-expansion portion of `prompt_update()`; format callbacks run without an owner borrow in callers.
pub(crate) fn prompt_update_input(
    formats: FormatBorrow<'_>,
    target: &ResolvedTarget,
    no_format: bool,
    input: &[u8],
) -> BString {
    let mut formats = prompt_target_formats(formats, target);
    let input = c_string_bytes(input);
    if no_format {
        BString::from(input)
    } else {
        formats.expand_time(input)
    }
}

/// Builds live target defaults for prompt expansion, falling back to empty defaults for a stale target.
/// Call outside prompt-owner borrows because default construction can query other presentation state.
pub(super) fn prompt_target_formats<'a>(
    formats: FormatBorrow<'a>,
    target: &ResolvedTarget,
) -> Box<FormatTree<'a>> {
    let mut tree = FormatTree::new(formats, None, None, FormatTag::None, FormatFlags::empty());
    if formats.with_registry(|registry| registry.target_is_live(target)) {
        tree.defaults_by_key(None, target.session, target.winlink, target.pane);
    } else {
        tree.defaults_by_key(None, None, None, None);
    }
    tree
}

/// Applies a column click to an exclusively borrowed prompt after resolving its layout.
/// Port of `prompt_mouse()`; outside-area clicks return not-handled, otherwise cursor/completion edits may redraw.
/// Layout expands formats, so callers must not keep a registry owner borrow around this entry point.
pub fn prompt_mouse(
    input: PromptBorrow<'_>,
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
        .layout_data(input.widths())
        .layout(
            input.widths(),
            |target| prompt_target_formats(input.formats(), target),
            area_x,
            area_width,
            &mut style,
        );
    prompt.apply_mouse(input, x, &layout, redraw)
}

/// Matches only single-byte, single-column separators; multibyte or wide characters never form separators.
/// Port of `prompt_in_list()`.
fn prompt_in_list(word_separators: &[u8], character: &Utf8Char) -> bool {
    character.len() == 1 && character.width() == 1 && word_separators.contains(&character.first_byte())
}
/// Recognizes only the one-column ASCII space used by prompt word motions, not other whitespace.
/// Port of `prompt_space()`.
fn prompt_space(character: &Utf8Char) -> bool {
    character.len() == 1 && character.width() == 1 && character.first_byte() == b' '
}

/// Decodes the paste prefix containing printable ASCII and complete valid UTF-8 characters.
/// Port of `prompt_paste()`'s decoding; stops at control, invalid or truncated input rather than inserting it.
fn prompt_paste_characters(utf8: &WidthTable, bytes: &[u8]) -> Vec<Utf8Char> {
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
/// Converts unmodified keypad keys into their text/Enter equivalents, leaving all other keys unchanged.
/// Port of `prompt_keypad_key()`.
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
    key
}

#[cfg(test)]
mod tests {
    use crate::app::core::CoreState;
    use crate::app::test_support::inert_prompt_continuation;
    use crate::command::prompt::dispatch;
    use crate::ui::prompt::PromptContinuation;
    use crate::ui::prompt::continuation::probe::{self, PromptProbe};
    mod input_restoration {
        use super::*;
        use std::cell::RefCell;

        #[test]
        fn single_input_restores_before_the_extra_incremental_call_even_when_closed() {
            let core = crate::app::core::test_support::test_core();
            for first_result in [PromptResult::PROMPT_CONTINUE, PromptResult::PROMPT_CLOSE] {
                let owner = Rc::new(RefCell::new(None::<Box<Prompt>>));
                let callback_owner = Rc::clone(&owner);
                let trace = Rc::new(RefCell::new(Vec::new()));
                let callback_trace = Rc::clone(&trace);
                let prompt = Prompt::new(
                    core.ui_borrow()
                        .prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT | PromptFlags::SINGLE | PromptFlags::INCREMENTAL,
                        continuation: Some(probe::input(move |_, _, bytes, key| {
                            let mut slot = callback_owner.borrow_mut();
                            let prompt = slot
                                .as_deref_mut()
                                .unwrap();
                            assert!(!prompt.input_ready);
                            let mut trace = callback_trace.borrow_mut();
                            let first = trace.is_empty();
                            assert!(
                                key == if first {
                                    PromptKeyResult::PROMPT_KEY_CLOSE
                                } else {
                                    PromptKeyResult::PROMPT_KEY_HANDLED
                                }
                            );
                            trace.push((
                                bytes
                                    .unwrap()
                                    .to_vec(),
                                prompt.is_closed(),
                            ));
                            if first {
                                first_result
                            } else {
                                PromptResult::PROMPT_CONTINUE
                            }
                        })),
                        ..Default::default()
                    },
                );
                *owner.borrow_mut() = Some(prompt);
                let mut input = PromptInput::new(
                    core.ui_borrow()
                        .prompt(),
                    |edit| {
                        let mut slot = owner.borrow_mut();
                        edit(
                            slot.as_deref_mut()
                                .unwrap(),
                        );
                    },
                );
                let mut redraw = 0;

                let result = crate::command::prompt::dispatch::key(
                    core.command_borrow(),
                    None,
                    &mut input,
                    Key::from_char('x'),
                    &mut redraw,
                );

                let closed = first_result == PromptResult::PROMPT_CLOSE;
                let expected = if closed {
                    PromptKeyResult::PROMPT_KEY_CLOSE
                } else {
                    PromptKeyResult::PROMPT_KEY_HANDLED
                };
                assert!(result == expected);
                assert_eq!(redraw, 1);
                assert_eq!(*trace.borrow(), [(b"x".to_vec(), false), (b"=x".to_vec(), closed)]);
                let prompt = owner
                    .borrow_mut()
                    .take()
                    .unwrap();
                assert_eq!(prompt.is_closed(), closed);
                assert!(prompt.input_ready);
            }
        }

        #[test]
        fn a_live_original_never_restores_its_callback_or_close_state_into_a_replacement() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let ui = core.ui_borrow();
            for (flags, key, expected) in [
                (PromptFlags::empty(), Key::from_char('\r'), PromptKeyResult::PROMPT_KEY_CLOSE),
                (PromptFlags::KEY, Key::UP, PromptKeyResult::PROMPT_KEY_CLOSE),
                (PromptFlags::NUMERIC, Key::from_char('x'), PromptKeyResult::PROMPT_KEY_NOT_HANDLED),
            ] {
                let owner = Rc::new(RefCell::new(None::<Box<Prompt>>));
                let retained = Rc::new(RefCell::new(Vec::new()));
                let trace = Rc::new(RefCell::new(Vec::new()));
                let callback_owner = Rc::clone(&owner);
                let callback_retained = Rc::clone(&retained);
                let callback_trace = Rc::clone(&trace);
                let free_trace = Rc::clone(&trace);
                let original = Prompt::new(
                    ui.prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT | flags,
                        continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                            Box::new(move |command, _, _, result| {
                                assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
                                callback_trace
                                    .borrow_mut()
                                    .push("original-input");
                                let replacement_trace = Rc::clone(&callback_trace);
                                let replacement = Prompt::new(
                                    command
                                        .ui()
                                        .prompt(),
                                    PromptOptions {
                                        input: b"replacement"
                                            .as_slice()
                                            .into(),
                                        flags: PromptFlags::NO_FORMAT,
                                        continuation: Some(probe::input(move |_, _, input, _| {
                                            assert_eq!(input, Some(b"replacement".as_slice()));
                                            replacement_trace
                                                .borrow_mut()
                                                .push("replacement-input");
                                            PromptResult::PROMPT_CONTINUE
                                        })),
                                        ..Default::default()
                                    },
                                );
                                let original = callback_owner
                                    .borrow_mut()
                                    .replace(replacement)
                                    .unwrap();
                                // Both identities remain live, so liveness alone cannot authorize restoration.
                                callback_retained
                                    .borrow_mut()
                                    .push(original);
                                callback_trace
                                    .borrow_mut()
                                    .push("replacement-installed");
                                PromptResult::PROMPT_CLOSE
                            }),
                            Some(Box::new(move || {
                                free_trace
                                    .borrow_mut()
                                    .push("original-free")
                            })),
                        ))),
                        ..Default::default()
                    },
                );
                let identity = original.identity();
                *owner.borrow_mut() = Some(original);
                let mut input = PromptInput::new(ui.prompt(), |edit| {
                    let mut slot = owner.borrow_mut();
                    if let Some(prompt) = slot.as_deref_mut() {
                        edit(prompt);
                    }
                });
                let mut redraw = 0;

                let result = crate::command::prompt::dispatch::key(
                    core.command_borrow(),
                    None,
                    &mut input,
                    key,
                    &mut redraw,
                );
                trace
                    .borrow_mut()
                    .push("dispatch-returned");

                assert!(result == expected, "{flags:?}");
                assert_eq!(redraw, 0);
                assert!(identity.get());
                {
                    let slot = owner.borrow();
                    let replacement = slot
                        .as_ref()
                        .unwrap();
                    assert!(!replacement.has_identity(&identity));
                    assert!(!replacement.is_closed());
                    assert!(replacement.input_ready);
                }
                {
                    let retained = retained.borrow();
                    assert!(retained[0].has_identity(&identity));
                    assert!(!retained[0].input_ready);
                    assert!(!retained[0].is_closed());
                }
                assert!(
                    crate::command::prompt::dispatch::key(
                        core.command_borrow(),
                        None,
                        &mut input,
                        Key::from_char('\r'),
                        &mut redraw
                    ) == PromptKeyResult::PROMPT_KEY_HANDLED
                );
                assert_eq!(redraw, 1);
                let retained = std::mem::take(&mut *retained.borrow_mut());
                for prompt in retained {
                    prompt
                        .free()
                        .release(
                            core.client_borrow()
                                .queue(),
                            core.client_borrow()
                                .pins(),
                            ui.prompt()
                                .panes(),
                        );
                }
                assert!(!identity.get());
                assert_eq!(
                    *trace.borrow(),
                    [
                        "original-input",
                        "replacement-installed",
                        "dispatch-returned",
                        "replacement-input",
                        "original-free"
                    ]
                );
            }
        }
    }

    mod completions {
        use super::super::{Completions, WidthTable};

        #[test]
        fn completions_deduplicate_in_order_and_hit_test_display_columns() {
            let utf8 = WidthTable::default();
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
    }

    use crate::emulator::screen_write::ScreenWriter;
    use crate::kernel::attributes::CellAttributes;
    use crate::ui::prompt::PromptDrawContext;
    use crate::ui::prompt::PromptInput;
    mod lifecycle {
        use super::super::*;

        /// Given literal input with NUL, when created and updated, then text stops at NUL without format expansion.
        #[test]
        fn literal_input_preserves_format_text_and_nul_boundaries() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let options = PromptOptions {
                flags: PromptFlags::NO_FORMAT,
                input: BString::from(b"#{session_name}\0ignored".as_slice()),
                continuation: Some(crate::app::test_support::inert_prompt_continuation()),
                ..PromptOptions::default()
            };
            // When
            let mut prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                options,
            );
            // Then
            assert_eq!(prompt.len(), b"#{session_name}".len());
            assert_eq!(prompt.index, prompt.len());
            // When
            prompt.update(
                core.ui_borrow()
                    .prompt(),
                b"new\0ignored",
                b"#{window_name}\0ignored",
            );
            // Then
            assert_eq!(prompt.string, b"new");
            assert_eq!(prompt.len(), b"#{window_name}".len());
            assert_eq!(prompt.index, prompt.len());
        }
    }
    use super::*;
    use crate::emulator::test_support::screen_write::ScreenOptions;

    mod callback_results {
        use super::*;

        /// Given an ordinary prompt, when accepted or cancelled, then its result follows the callback's closure choice.
        #[test]
        fn callback_results_control_closure_and_the_returned_key_result() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            for callback_result in [PromptResult::PROMPT_CONTINUE, PromptResult::PROMPT_CLOSE] {
                for (key, expected_input) in
                    [(Key::from_char('\r'), Some(b"value".as_slice())), (Key::from_char('\u{1b}'), None)]
                {
                    // Given
                    let mut prompt = Prompt::new(
                        core.ui_borrow()
                            .prompt(),
                        PromptOptions {
                            input: BString::from("value"),
                            flags: PromptFlags::NO_FORMAT,
                            continuation: Some(inert_prompt_continuation()),
                            ..Default::default()
                        },
                    );
                    let mut redraw = 0;
                    // When
                    let mut input = PromptInput::new(
                        core.ui_borrow()
                            .prompt(),
                        |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
                    );
                    let PromptKeyAction::Callback(call, action) = input.handle_key(key, &mut redraw) else {
                        panic!("acceptance and cancellation deliver input");
                    };
                    assert_eq!(
                        call.input
                            .as_deref(),
                        expected_input
                    );
                    assert!(call.key == PromptKeyResult::PROMPT_KEY_CLOSE);
                    let identity = Rc::clone(&call.identity);
                    let (close, released) = input.finish_input(call, callback_result);
                    assert!(released.is_none());
                    let result = input.finish_callback(action, &identity, close, &mut redraw);
                    // Then
                    let expected = if callback_result == PromptResult::PROMPT_CLOSE {
                        PromptKeyResult::PROMPT_KEY_CLOSE
                    } else {
                        PromptKeyResult::PROMPT_KEY_HANDLED
                    };
                    assert!(result == expected);
                    assert_eq!(prompt.is_closed(), callback_result == PromptResult::PROMPT_CLOSE);
                }
            }
        }
    }

    mod vi_translation {
        use super::*;

        /// Given insertion mode, when Escape is followed by i, then the cursor retreats only on Escape.
        #[test]
        fn mode_switch_retreats_without_crossing_the_start() {
            // Given
            let core = crate::app::core::test_support::test_core();
            for (start, expected) in [(0, 0), (2, 1)] {
                let mut prompt = prompt_fixture(&core);
                prompt.set_input(
                    core.mux_borrow()
                        .widths(),
                    b"abc",
                );
                prompt.index = start;
                let mut translated = Key::NONE;
                let mut redraw = 0;

                // When / Then
                assert_eq!(
                    prompt.translate_key(Key::from_char('\u{1b}'), &mut translated, &mut redraw),
                    PromptTranslation::Ignore
                );
                assert_eq!(prompt.index, expected, "starting cursor {start}");
                assert!(
                    prompt
                        .flags
                        .contains(PromptFlags::COMMAND_MODE)
                );
                assert_eq!(redraw, 1);
                redraw = 0;
                assert_eq!(
                    prompt.translate_key(Key::from_char('i'), &mut translated, &mut redraw),
                    PromptTranslation::Ignore
                );
                assert_eq!(prompt.index, expected);
                assert!(
                    !prompt
                        .flags
                        .contains(PromptFlags::COMMAND_MODE)
                );
                assert_eq!(redraw, 1);
            }
        }
    }

    mod drawing {
        use super::*;
        use crate::emulator::screen::Screen;
        use crate::emulator::test_support::screen_write::ScreenOptions;
        use crate::format::FormatDrawInputs;

        /// Given distinct prompt looks, when command mode toggles, then the drawing selects one complete look.
        #[test]
        fn mode_switch_selects_style_text_and_cursor_together() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let mut prompt = prompt_fixture(core);
            prompt.style = Cell::ZEROED;
            prompt.style_str = BString::from(b"fg=red\xff".as_slice());
            prompt.cstyle = CursorStyle::Underline;
            prompt.cmode = ScreenMode::CURSOR_BLINKING;
            prompt.ccolour = Colour::Unset;
            prompt.command_style = Cell::default();
            prompt.command_style_str = BString::from("fg=blue");
            prompt.command_cstyle = CursorStyle::Bar;
            prompt.command_cmode = ScreenMode::empty();
            prompt.command_ccolour = Colour::Default;

            let drawn_cursor = |drawing: &PromptDrawing<'_>| {
                let ui = core.ui_borrow();
                let mut screen = Screen::default();
                screen.init(ui.screen_resources(), 10, 1, 0);
                let mut context = PromptDrawContext {
                    cursor_x: 0,
                    area_x: 0,
                    area_width: 10,
                    prompt_line: 0,
                };
                let prepared = drawing.prepare(
                    core.format_borrow(),
                    ui.mux()
                        .widths(),
                    &context,
                );
                ui.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    drawing.draw(
                        &FormatDrawInputs {
                            style_links: ui
                                .formats()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        &mut writer,
                        &mut context,
                        prepared,
                    );
                    writer.finish();
                });
                (screen.default_cursor_style(), screen.default_mode(), screen.default_cursor_colour())
            };

            // When / Then
            let normal = prompt.drawing(
                core.mux_borrow()
                    .widths(),
            );
            let normal_layout = prompt.layout_data(
                core.mux_borrow()
                    .widths(),
            );
            assert_eq!(normal_layout.style, Cell::ZEROED);
            assert_eq!(
                normal_layout
                    .style_text
                    .as_ref(),
                b"fg=red\xff"
            );
            assert_eq!(
                drawn_cursor(&normal),
                (CursorStyle::Underline, ScreenMode::CURSOR_BLINKING, Colour::Unset)
            );
            prompt
                .flags
                .insert(PromptFlags::COMMAND_MODE);
            let command = prompt.drawing(
                core.mux_borrow()
                    .widths(),
            );
            let command_layout = prompt.layout_data(
                core.mux_borrow()
                    .widths(),
            );
            assert_eq!(command_layout.style, Cell::default());
            assert_eq!(
                command_layout
                    .style_text
                    .as_ref(),
                b"fg=blue"
            );
            assert_eq!(drawn_cursor(&command), (CursorStyle::Bar, ScreenMode::empty(), Colour::Default));
        }

        /// Given a wide input and a clipped prompt area, when drawn, then the cursor and cursor look survive.
        #[test]
        fn clipped_wide_input_keeps_command_cursor_and_label() {
            // Given
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let mut prompt = prompt_fixture(core);
            prompt.string = BString::from("x:");
            prompt.message_format = BString::from("#{message}");
            prompt.set_input(mux.widths(), "a界b".as_bytes());
            prompt.flags = PromptFlags::COMMAND_MODE;
            prompt.command_cstyle = CursorStyle::Bar;
            prompt.command_cmode = ScreenMode::CURSOR_BLINKING;
            prompt.command_ccolour = Colour::Palette(6);
            let mut screen = Screen::default();
            screen.init(ui.screen_resources(), 10, 1, 0);
            let mut context = PromptDrawContext {
                cursor_x: 0,
                area_x: 2,
                area_width: 5,
                prompt_line: 0,
            };

            // When
            ui.with_writer(|borrow| {
                let mut writer = ScreenWriter::start(borrow, &mut screen);
                let drawing = prompt.draw_data(mux.widths());
                let prepared = drawing.prepare(core.format_borrow(), mux.widths(), &context);
                drawing.draw(
                    &FormatDrawInputs {
                        style_links: core
                            .format_borrow()
                            .style_links(),
                        screen_resources: ui.screen_resources(),
                    },
                    &mut writer,
                    &mut context,
                    prepared,
                );
                writer.finish();
            });

            // Then
            assert_eq!(context.cursor_x, 6);
            assert_eq!(screen.default_cursor_style(), CursorStyle::Bar);
            assert_eq!(screen.default_mode(), ScreenMode::CURSOR_BLINKING);
            assert_eq!(screen.default_cursor_colour(), Colour::Palette(6));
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

        /// Given a captured live target, preparation rechecks liveness while drawing keeps the prepared result.
        #[test]
        fn target_liveness_is_read_at_prepare_time() {
            let options = ScreenOptions::install();
            let core = options.core();
            let ui = core.ui_borrow();
            let mux = core.mux_borrow();
            let session = mux.with_registry_mut(|registry| {
                crate::command::test_support::insert_session(registry, b"target", 0, 0)
            });
            let winlink = crate::command::test_support::link_window(core, session, 0, b"window");
            let mut prompt = prompt_fixture(core);
            prompt.state = mux.with_registry(|registry| {
                let link = registry
                    .winlink(winlink)
                    .unwrap();
                let window = link
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(window)
                    .unwrap()
                    .active_key();
                ResolvedTarget {
                    session: Some(session),
                    winlink: Some(winlink),
                    window: Some(window),
                    pane,
                    index: Some(0),
                }
            });
            prompt.message_format = BString::from("#{?session_name,L,D}#{?window_name,L,D}#{?pane_id,L,D}");
            let drawing = prompt.drawing(mux.widths());
            let formats = core.format_borrow();
            let mut context = PromptDrawContext {
                cursor_x: 0,
                area_x: 0,
                area_width: 10,
                prompt_line: 0,
            };
            let live = drawing.prepare(formats, mux.widths(), &context);

            // Retain all owners, but invalidate the target relationship after capturing drawing inputs.
            mux.with_registry_mut(|registry| registry.detach_session_indices(session));
            let dead = drawing.prepare(formats, mux.widths(), &context);

            for (prepared, expected) in [(live, b'L'), (dead, b'D')] {
                let mut screen = Screen::default();
                screen.init(ui.screen_resources(), 10, 1, 0);
                ui.with_writer(|borrow| {
                    let mut writer = ScreenWriter::start(borrow, &mut screen);
                    drawing.draw(
                        &FormatDrawInputs {
                            style_links: core
                                .format_borrow()
                                .style_links(),
                            screen_resources: ui.screen_resources(),
                        },
                        &mut writer,
                        &mut context,
                        prepared,
                    );
                    writer.finish();
                });
                for column in 0..3 {
                    let cell = screen
                        .grid()
                        .cell(column, 0);
                    assert_eq!(
                        cell.character
                            .as_bytes(),
                        &[expected]
                    );
                }
            }
        }
    }

    mod creation_options {
        use super::*;
        use crate::config::options::{OptionDef, OptionOwner};
        use crate::kernel::colour::AnsiColour;

        /// Given zero prompt data, when inspected, then cursor colour is black rather than SGR default.
        #[test]
        fn zero_defaults_keep_black_cursors_and_empty_cells() {
            // Given / When
            let options = PromptOptions::default();
            let (normal_style, _, normal_cursor, normal_colour, normal_mode) = options
                .normal
                .clone()
                .into_parts();
            let (command_style, _, command_cursor, command_colour, command_mode) = options
                .command
                .clone()
                .into_parts();
            // Then
            assert_eq!((normal_style, command_style), (Cell::ZEROED, Cell::ZEROED));
            assert_eq!(normal_colour, Colour::Basic(AnsiColour::Black));
            assert_eq!(command_colour, Colour::Basic(AnsiColour::Black));
            assert_eq!((normal_cursor, command_cursor), (CursorStyle::Default, CursorStyle::Default));
            assert_eq!((normal_mode, command_mode), (ScreenMode::empty(), ScreenMode::empty()));
            assert_eq!(options.kind, PromptKind::PROMPT_TYPE_COMMAND);
            assert_eq!((options.flags, options.vi_keys), (PromptFlags::empty(), false));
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
                    .continuation
                    .is_none(),
                "empty options do not own callbacks"
            );
        }

        /// Given configured global options, when creating a prompt, then paired looks and raw byte values survive.
        #[test]
        fn option_values_keep_styles_cursor_modes_and_raw_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            {
                let mut store = globals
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
                    store.set_default(OptionDef::find(name).expect("known prompt option"), None);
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
                continuation: Some(inert_prompt_continuation()),
                ..PromptOptions::from_options(core.format_borrow(), OptionOwner::GlobalSession)
            };
            // When
            let prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                options,
            );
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
                .mux_borrow()
                .widths()
                .characters(b""),
            state: ResolvedTarget::ZEROED,
            last: None,
            index: 0,
            alive: Rc::new(PromptIdentity::new(inert_prompt_continuation(), None, Default::default())),
            input_ready: true,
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
            flags: PromptFlags::empty(),
            closed: false,
            hindex: [0; 2],
            copied: None,
            completions: Completions::default(),
        }
    }

    #[test]
    fn editing_moves_complete_utf8_cells_and_preserves_the_terminator() {
        let _options = ScreenOptions::install();
        let core = CoreState::new();
        let mut prompt = prompt_fixture(&core);
        prompt.set_input(
            core.mux_borrow()
                .widths(),
            "a界b".as_bytes(),
        );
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
        prompt.set_input(
            core.mux_borrow()
                .widths(),
            b"  one--two three",
        );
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
        prompt.set_input(
            core.mux_borrow()
                .widths(),
            b"lis  tail",
        );
        prompt.index = 3;
        assert!(
            prompt.replace_complete(
                core.ui_borrow()
                    .prompt(),
                Some(b"list ")
            )
        );
        assert_eq!(prompt.input_bytes(), b"list   tail");
        assert_eq!(prompt.index, 5);
        assert_eq!(prompt.completion_range(), None);
        prompt.set_input(
            core.mux_borrow()
                .widths(),
            b"list-",
        );
        assert!(
            !prompt.replace_complete(
                core.ui_borrow()
                    .prompt(),
                None
            )
        );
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

    mod live_edit_inputs {
        use super::*;

        #[test]
        fn bundle_does_not_borrow_options_and_completions_read_current_aliases() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            let input = core
                .ui_borrow()
                .prompt();
            let aliases = options
                .get_only_mut(b"command-alias")
                .unwrap();
            aliases.array_clear();
            aliases
                .array_assign(b"zz-prompt-beta=x,zz-prompt-alpha=x,zz-prompt-alpha=y")
                .unwrap();
            drop(options);

            let first = Completions::commands(input, b"zz-prompt-");
            assert_eq!(first.items, [BString::from("zz-prompt-alpha"), BString::from("zz-prompt-beta")]);

            let mut options = globals
                .global_options()
                .borrow_mut();
            let aliases = options
                .get_only_mut(b"command-alias")
                .unwrap();
            aliases.array_clear();
            aliases
                .array_assign(b"zz-prompt-gamma=x")
                .unwrap();
            drop(options);
            let second = Completions::commands(input, b"zz-prompt-");
            assert_eq!(second.items, [BString::from("zz-prompt-gamma")]);
        }

        #[test]
        fn acceptance_reads_current_limit_and_stores_c_string_history_before_callback() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let input = core
                .ui_borrow()
                .prompt();
            PromptHistoryView::new(input.history()).add(b"old", PromptKind::PROMPT_TYPE_COMMAND, 10);
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_number(b"prompt-history-limit", 1);
            let mut prompt = prompt_fixture(&core);
            for byte in b"new\0ignored" {
                prompt.insert(&[Utf8Char::from_byte(*byte)]);
            }
            let called = Rc::new(std::cell::Cell::new(false));
            let callback_called = Rc::clone(&called);
            *prompt
                .alive
                .continuation_mut() = Some(probe::input(move |command, _, bytes, result| {
                assert_eq!(bytes, Some(b"new".as_slice()));
                assert!(result == PromptKeyResult::PROMPT_KEY_CLOSE);
                let history = PromptHistoryView::new(
                    command
                        .ui()
                        .history(),
                );
                assert_eq!(history.entries(PromptKind::PROMPT_TYPE_COMMAND), [BString::from("new")]);
                let globals = command
                    .mux()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"prompt-history-limit", 2);
                callback_called.set(true);
                PromptResult::PROMPT_CONTINUE
            }));

            let mut redraw = 0;
            let PromptKeyAction::Callback(call, PromptCallbackAction::Done) =
                prompt.handle_key(input, Key::from_char('\r'), &mut redraw)
            else {
                panic!("acceptance must prepare its callback");
            };
            assert!(!called.get());
            assert_eq!(
                call.input
                    .as_deref(),
                Some(b"new\0ignored".as_slice())
            );
            let mut adapter = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
            );
            assert!(!dispatch::fire(core.command_borrow(), None, &mut adapter, call));
            assert!(called.get());
        }

        #[test]
        fn private_copied_text_even_when_empty_precedes_the_live_top_buffer() {
            let core = crate::app::core::test_support::test_core();
            crate::command::test_support::initialize_options(&core);
            let input = core
                .ui_borrow()
                .prompt();
            let _ = core
                .format_borrow()
                .buffers()
                .add_deferred(1, b"global\nignored".to_vec());
            let mut prompt = prompt_fixture(&core);
            let paste = Key::from_char('y') | KeyModifiers::CTRL;
            for (copied, expected) in [
                (Some(b"local".as_slice()), b"local".as_slice()),
                (Some(b"".as_slice()), b"".as_slice()),
                (None, b"global".as_slice()),
            ] {
                prompt.clear();
                prompt.copied = copied.map(|bytes| {
                    bytes
                        .iter()
                        .map(|byte| Utf8Char::from_byte(*byte))
                        .collect()
                });
                let mut redraw = 0;
                assert!(matches!(prompt.handle_key(input, paste, &mut redraw), PromptKeyAction::Changed(_, _)));
                assert_eq!(prompt.input_bytes(), expected);
            }
        }
    }

    #[test]
    fn paste_stops_at_controls_and_invalid_or_truncated_utf8() {
        let _options = ScreenOptions::install();
        let core = _options.core();
        for input in [b"ab\ncd".as_slice(), b"ab\xffcd".as_slice(), b"ab\xe7\x95".as_slice()] {
            let pasted = prompt_paste_characters(
                core.mux_borrow()
                    .widths(),
                input,
            );
            let bytes: Vec<_> = pasted
                .iter()
                .map(Utf8Char::first_byte)
                .collect();
            assert_eq!(bytes, b"ab");
        }
        let pasted = prompt_paste_characters(
            core.mux_borrow()
                .widths(),
            "界x".as_bytes(),
        );
        assert_eq!(pasted.len(), 2);
        assert_eq!(pasted[0].as_bytes(), "界".as_bytes());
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
        use super::PromptInput;
        use std::cell::Cell as StdCell;
        use std::rc::Rc;

        use crate::app::core::CoreState;

        use super::super::*;
        use super::{dispatch, probe};

        /// Given key and numeric prompts, when finishing, then callbacks close the prompt even if they continue.
        #[test]
        fn key_and_numeric_callbacks_keep_their_distinct_results() {
            // Given
            let core = crate::app::core::test_support::test_core();
            for (flags, input, key, expected, bytes) in [
                (PromptFlags::KEY, b"".as_slice(), Key::UP, PromptKeyResult::PROMPT_KEY_CLOSE, b"Up".as_slice()),
                (
                    PromptFlags::NUMERIC,
                    b"12".as_slice(),
                    Key::from_char('x'),
                    PromptKeyResult::PROMPT_KEY_NOT_HANDLED,
                    b"12".as_slice(),
                ),
            ] {
                let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
                let mut prompt = super::prompt_fixture(&core);
                prompt.flags = flags;
                prompt.set_input(
                    core.mux_borrow()
                        .widths(),
                    input,
                );
                let mut redraw = 0;
                // When
                let mut input = PromptInput::new(
                    core.ui_borrow()
                        .prompt(),
                    |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
                );
                let PromptKeyAction::Callback(call, action) = input.handle_key(key, &mut redraw) else {
                    panic!("key and numeric prompts deliver input");
                };
                assert!(call.key == PromptKeyResult::PROMPT_KEY_CLOSE);
                *observed.borrow_mut() = call
                    .input
                    .clone()
                    .unwrap();
                let identity = Rc::clone(&call.identity);
                let (close, released) = input.finish_input(call, PromptResult::PROMPT_CONTINUE);
                assert!(released.is_none());
                let result = input.finish_callback(action, &identity, close, &mut redraw);
                // Then
                assert!(result == expected, "flags {flags:?}");
                assert_eq!(*observed.borrow(), bytes, "flags {flags:?}");
                assert!(prompt.closed, "flags {flags:?}");
                assert_eq!(redraw, 0, "flags {flags:?}");
            }
        }

        /// Given an incremental prompt, when inserting and moving, then callback inputs and redraw order stay distinct.
        #[test]
        fn incremental_edits_and_moves_keep_their_callback_protocol() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
            let mut prompt = super::prompt_fixture(&core);
            prompt.flags = PromptFlags::INCREMENTAL;
            prompt.last = Some(BString::from("initial"));
            let mut redraw = 0;
            // When
            let mut input = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
            );
            let call = input
                .incremental_start()
                .unwrap();
            observed
                .borrow_mut()
                .push((
                    call.input
                        .clone()
                        .unwrap(),
                    call.key
                        .0,
                ));
            input.finish_input(call, PromptResult::PROMPT_CONTINUE);
            let PromptKeyAction::Changed(result, prefix) = input.handle_key(Key::from_char('x'), &mut redraw)
            else {
                panic!("insert changes incremental input");
            };
            redraw = 1;
            let call = input
                .incremental(prefix)
                .unwrap();
            observed
                .borrow_mut()
                .push((
                    call.input
                        .clone()
                        .unwrap(),
                    call.key
                        .0,
                ));
            input.finish_input(call, PromptResult::PROMPT_CONTINUE);
            assert!(result == PromptKeyResult::PROMPT_KEY_HANDLED);
            assert_eq!(redraw, 1);
            redraw = 0;
            let PromptKeyAction::Callback(call, action) = input.handle_key(Key::UP, &mut redraw) else {
                panic!("incremental navigation delivers input");
            };
            observed
                .borrow_mut()
                .push((
                    call.input
                        .clone()
                        .unwrap(),
                    call.key
                        .0,
                ));
            let identity = Rc::clone(&call.identity);
            let (close, released) = input.finish_input(call, PromptResult::PROMPT_CONTINUE);
            assert!(released.is_none());
            let moved = input.finish_callback(action, &identity, close, &mut redraw);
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
            let core = crate::app::core::test_support::test_core();
            let owner = Rc::new(std::cell::RefCell::new(Some(Box::new(super::prompt_fixture(&core)))));
            let capture = Rc::clone(&owner);
            let freed = Rc::new(StdCell::new(false));
            let on_free = Rc::clone(&freed);
            {
                let mut slot = owner.borrow_mut();
                let prompt = slot
                    .as_mut()
                    .unwrap();
                prompt.flags = PromptFlags::KEY;
                *prompt
                    .alive
                    .continuation_mut() = Some(probe::input(move |command, _, _, _| {
                    assert!(
                        capture
                            .borrow()
                            .is_some(),
                        "callbacks still see their owner"
                    );
                    let removed = capture
                        .borrow_mut()
                        .take();
                    let removed = removed.unwrap();
                    let identity = removed.identity();
                    removed
                        .free()
                        .release(
                            command
                                .clients()
                                .queue(),
                            command
                                .clients()
                                .pins(),
                            command
                                .ui()
                                .prompt()
                                .panes(),
                        );
                    on_free.set(!identity.get());
                    PromptResult::PROMPT_CONTINUE
                }));
            }
            let mut redraw = 0;
            // When
            let mut input = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| {
                    if let Some(prompt) = owner
                        .borrow_mut()
                        .as_deref_mut()
                    {
                        edit(prompt);
                    }
                },
            );
            let result = dispatch::key(core.command_borrow(), None, &mut input, Key::UP, &mut redraw);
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
            let mut prompt = super::prompt_fixture(&core);
            // When
            let call = prompt.prepare_callback(Some(Vec::new()), PromptKeyResult::PROMPT_KEY_CLOSE);
            observed
                .borrow_mut()
                .push(
                    call.input
                        .clone(),
                );
            PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
            )
            .finish_input(call, PromptResult::PROMPT_CONTINUE);
            let call = prompt.prepare_callback(None, PromptKeyResult::PROMPT_KEY_CLOSE);
            observed
                .borrow_mut()
                .push(
                    call.input
                        .clone(),
                );
            PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
            )
            .finish_input(call, PromptResult::PROMPT_CONTINUE);
            // Then
            assert_eq!(*observed.borrow(), [Some(Vec::new()), None]);
        }

        /// Given non-UTF-8 callback bytes, when dispatched, then no text conversion changes them.
        #[test]
        fn callback_input_preserves_non_utf8_bytes() {
            // Given
            let core = CoreState::new();
            let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
            let mut prompt = super::prompt_fixture(&core);
            let input = b"\xffx";
            // When
            let call = prompt.prepare_callback(Some(input.to_vec()), PromptKeyResult::PROMPT_KEY_HANDLED);
            *observed.borrow_mut() = call
                .input
                .clone()
                .unwrap();
            PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| edit(&mut prompt),
            )
            .finish_input(call, PromptResult::PROMPT_CONTINUE);
            // Then
            assert_eq!(*observed.borrow(), b"\xffx");
        }

        #[test]
        fn callback_can_drop_its_prompt_without_dropping_the_active_closure() {
            let core = CoreState::new();
            let slot = Rc::new(std::cell::RefCell::new(None));
            let callback_slot = Rc::clone(&slot);
            let callback = probe::input(move |_, _, _, _| {
                drop(
                    callback_slot
                        .borrow_mut()
                        .take(),
                );
                PromptResult::PROMPT_CLOSE
            });
            let mut owner = Box::new(super::prompt_fixture(&core));
            *owner
                .alive
                .continuation_mut() = Some(callback);
            let alive = Rc::clone(&owner.alive);
            let call = owner.prepare_callback(Some(b"ignored".to_vec()), PromptKeyResult::PROMPT_KEY_HANDLED);
            *slot.borrow_mut() = Some(owner);
            let mut input = PromptInput::new(
                core.ui_borrow()
                    .prompt(),
                |edit: &mut dyn FnMut(&mut Prompt)| {
                    if let Some(prompt) = slot
                        .borrow_mut()
                        .as_deref_mut()
                    {
                        edit(prompt);
                    }
                },
            );
            let dropped = dispatch::fire(core.command_borrow(), None, &mut input, call);

            assert!(dropped);
            assert!(!alive.get());
            assert!(
                slot.borrow()
                    .is_none()
            );
        }
    }

    #[test]
    fn on_free_observes_a_dead_identity_before_the_input_capture_is_released() {
        let core = crate::app::core::test_support::test_core();
        let trace = Rc::new(std::cell::RefCell::new(Vec::new()));
        let prompt = prompt_fixture(&core);
        let identity = prompt.identity();
        let free_identity = Rc::clone(&identity);
        let input_capture = Rc::new(());
        let pending_capture = Rc::downgrade(&input_capture);
        let input = Box::new(move |_: crate::command::CommandBorrow<'_>, _, _: Option<&[u8]>, _| {
            assert_eq!(Rc::strong_count(&input_capture), 1);
            PromptResult::PROMPT_CONTINUE
        });
        let free_trace = Rc::clone(&trace);
        let capture_at_free = pending_capture.clone();
        *prompt
            .alive
            .continuation_mut() = Some(PromptContinuation::Probe(PromptProbe::new(
            input,
            Some(Box::new(move || {
                assert!(!free_identity.get(), "on_free sees destruction before reentry");
                assert_eq!(capture_at_free.strong_count(), 1, "input capture still belongs to the prompt");
                free_trace
                    .borrow_mut()
                    .push("on-free");
            })),
        )));

        assert!(identity.get());
        assert!(
            trace
                .borrow()
                .is_empty()
        );
        Box::new(prompt)
            .free()
            .release(
                core.client_borrow()
                    .queue(),
                core.client_borrow()
                    .pins(),
                core.ui_borrow()
                    .prompt()
                    .panes(),
            );
        trace
            .borrow_mut()
            .push("drop-returned");

        assert!(!identity.get());
        assert!(
            pending_capture
                .upgrade()
                .is_none(),
            "input capture is released after on_free"
        );
        assert_eq!(*trace.borrow(), ["on-free", "drop-returned"]);
    }

    /// Bare drop, as at whole-repository shutdown, marks the identity dead without running `on_free`.
    #[test]
    fn bare_drop_marks_the_identity_dead_without_running_on_free() {
        let core = crate::app::core::test_support::test_core();
        let prompt = prompt_fixture(&core);
        let identity = prompt.identity();
        let input_capture = Rc::new(());
        let pending_capture = Rc::downgrade(&input_capture);
        *prompt
            .alive
            .continuation_mut() = Some(PromptContinuation::Probe(PromptProbe::new(
            Box::new(move |_, _, _, _| {
                let _ = &input_capture;
                PromptResult::PROMPT_CONTINUE
            }),
            Some(Box::new(|| panic!("bare drop must not run on_free"))),
        )));

        drop(prompt);

        assert!(!identity.get());
        assert!(
            pending_capture
                .upgrade()
                .is_none()
        );
    }
}
