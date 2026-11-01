use std::array;
use std::cell::RefCell;

use bstr::BString;

use crate::prompt::prompt_kind::PromptKind;

/// Number of independently stored histories and per-prompt navigation cursors.
pub const PROMPT_NTYPES: u32 = PromptKind::HISTORY_KINDS.len() as u32;

/// Raw command and search histories owned by one role root, ordered oldest to newest per kind.
///
/// Mirrors tmux's prompt history arrays. Navigation cursors belong to individual prompts, not this storage.
pub struct PromptHistory {
    entries: [RefCell<Vec<BString>>; PROMPT_NTYPES as usize],
}

impl PromptHistory {
    /// Creates empty, independently borrowable histories for all stored prompt kinds.
    pub fn new() -> Self {
        Self {
            entries: array::from_fn(|_| RefCell::new(Vec::new())),
        }
    }

    /// Inserts raw bytes with the supplied limit; invalid kinds leave storage unchanged.
    /// Port of `prompt_add_history()`, including adjacent-duplicate suppression and limit shrinking.
    pub(super) fn add(&self, history_type: PromptKind, line: &[u8], limit: usize) {
        let Some(index) = history_type.history_index() else {
            return;
        };
        add_history(&mut self.entries[index].borrow_mut(), line, limit);
    }

    /// Moves the prompt's per-kind cursor toward older entries and returns an owned byte copy.
    /// Returns `None` for invalid kinds, empty history, or a cursor already at the oldest entry.
    /// Port of `prompt_up_history()`; cursors count backward from the end, with zero denoting live input.
    pub(crate) fn up(
        &self,
        indices: &mut [u32; PROMPT_NTYPES as usize],
        history_type: PromptKind,
    ) -> Option<BString> {
        let history_index = history_type.history_index()?;
        let entries = self.entries[history_index].borrow();
        let size = entries.len() as u32;
        let index = &mut indices[history_index];
        if size == 0 || *index == size {
            return None;
        }
        *index += 1;
        Some(entries[(size - *index) as usize].clone())
    }

    /// Moves toward newer entries, returning empty input at cursor zero or for an invalid or empty history.
    /// Port of `prompt_down_history()`; the returned bytes do not borrow history storage.
    pub(crate) fn down(&self, indices: &mut [u32; PROMPT_NTYPES as usize], history_type: PromptKind) -> BString {
        let Some(history_index) = history_type.history_index() else {
            return BString::default();
        };
        let entries = self.entries[history_index].borrow();
        let size = entries.len() as u32;
        let index = &mut indices[history_index];
        if size == 0 || *index == 0 {
            return BString::default();
        }
        *index -= 1;
        if *index == 0 {
            return BString::default();
        }
        entries[(size - *index) as usize].clone()
    }

    /// Copies a kind's oldest-to-newest entries; invalid kinds produce an empty snapshot.
    pub(super) fn snapshot(&self, history_type: PromptKind) -> Vec<BString> {
        let Some(index) = history_type.history_index() else {
            return Vec::new();
        };
        self.entries[index]
            .borrow()
            .clone()
    }

    /// Removes one kind's stored entries without touching prompt-owned navigation cursors.
    /// Invalid kinds are ignored.
    pub(super) fn clear(&self, history_type: PromptKind) {
        if let Some(index) = history_type.history_index() {
            self.entries[index]
                .borrow_mut()
                .clear();
        }
    }
}

impl Default for PromptHistory {
    fn default() -> Self {
        Self::new()
    }
}

/// Applies `prompt_add_history()`'s retention rule to one oldest-to-newest history.
/// Only the last entry is deduplicated; shrinking the limit still evicts old entries for duplicates.
/// A zero limit clears storage and does not retain the supplied line.
fn add_history(entries: &mut Vec<BString>, line: &[u8], limit: usize) {
    let adding = entries
        .last()
        .is_none_or(|last| last.as_slice() != line);
    if limit > entries.len() && !adding {
        return;
    }
    let new_size = if limit > entries.len() {
        entries.len() + 1
    } else {
        limit
    };
    let removed = (entries.len() + usize::from(adding) - new_size).min(entries.len());
    if removed == 0 && new_size <= entries.len() {
        return;
    }
    entries.drain(..removed);
    if adding && new_size > 0 {
        entries.push(BString::from(line));
    }
}

/// Decodes the first recognized `kind:` prefix without copying the remaining raw bytes.
/// Legacy lines and unknown prefixes remain intact in command history, as in `prompt_load_history()`.
pub(super) fn typed_history(line: &[u8]) -> (PromptKind, &[u8]) {
    if let Some(colon) = line
        .iter()
        .position(|byte| *byte == b':')
    {
        let kind = PromptKind::from_name(&line[..colon]);
        if kind != PromptKind::PROMPT_TYPE_INVALID {
            return (kind, &line[colon + 1..]);
        }
    }
    // Old untyped files, including unknown prefixes, belong to command history.
    (PromptKind::PROMPT_TYPE_COMMAND, line)
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::{PromptHistory, add_history, typed_history};
    use crate::prompt::prompt_kind::PromptKind;

    mod invalid_kind {
        use super::*;

        /// Given an invalid history kind, when used, then it neither reads nor mutates either real history.
        #[test]
        fn invalid_kinds_leave_histories_and_navigation_unchanged() {
            // Given
            let history = PromptHistory::new();
            history.add(PromptKind::PROMPT_TYPE_COMMAND, b"command", 10);
            history.add(PromptKind::PROMPT_TYPE_SEARCH, b"search", 10);
            let kind = PromptKind::from_name(b"unknown");
            let mut indices = [1, 1];
            // When / Then
            history.add(kind, b"ignored", 10);
            history.clear(kind);
            assert!(
                history
                    .snapshot(kind)
                    .is_empty()
            );
            assert_eq!(history.up(&mut indices, kind), None);
            assert_eq!(history.down(&mut indices, kind), BString::default());
            assert_eq!(indices, [1, 1]);
            assert_eq!(history.snapshot(PromptKind::PROMPT_TYPE_COMMAND), [BString::from("command")]);
            assert_eq!(history.snapshot(PromptKind::PROMPT_TYPE_SEARCH), [BString::from("search")]);
        }
    }

    mod view_operations {
        use super::*;
        use crate::prompt::history_view::PromptHistoryView;

        /// Given both history kinds, when one is cleared, then snapshots retain their bytes and the other kind.
        #[test]
        fn clearing_one_kind_preserves_the_other_and_existing_snapshots() {
            // Given
            let history = PromptHistory::new();
            history.add(PromptKind::PROMPT_TYPE_COMMAND, b"command-\xff", 10);
            history.add(PromptKind::PROMPT_TYPE_SEARCH, b"search-\xfe", 10);
            let view = PromptHistoryView::new(&history);
            let snapshot = view.entries(PromptKind::PROMPT_TYPE_COMMAND);
            // When
            view.clear(PromptKind::PROMPT_TYPE_COMMAND);
            // Then
            assert_eq!(snapshot, [BString::from(b"command-\xff".as_slice())]);
            assert!(
                view.entries(PromptKind::PROMPT_TYPE_COMMAND)
                    .is_empty()
            );
            assert_eq!(view.entries(PromptKind::PROMPT_TYPE_SEARCH), [BString::from(b"search-\xfe".as_slice())]);
        }
    }

    mod file_format {
        use std::os::unix::ffi::OsStrExt;

        use soma_config::options::option_owner::OptionOwner;

        use crate::prompt::history_view::PromptHistoryView;
        use crate::test_fixtures::UiFixture;

        /// Given blank, NUL-terminated and unterminated file lines, when loaded, then getline's byte boundaries persist.
        #[test]
        fn nul_and_final_line_boundaries_keep_their_c_string_semantics() {
            use std::{fs, process};

            use soma_config::options;
            use soma_test_harness::child_test;
            // Given
            let fixture = UiFixture::new();
            let ui = fixture.borrow();
            let globals = ui
                .mux()
                .globals();
            let path =
                child_test::repo_root().join(format!("_ref/tmp/prompt-history-boundaries-{}", process::id()));
            {
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                for name in [b"history-file".as_slice(), b"prompt-history-limit"] {
                    options.set_default(options::option_def::OptionDef::find(name).unwrap(), None);
                }
                options.set_string(
                    b"history-file",
                    path.as_os_str()
                        .as_bytes(),
                    false,
                );
                options.set_number(b"prompt-history-limit", 10);
            }
            fs::write(&path, b"\ncommand:one\0ignored\nsearch:\xff\r\nlast").unwrap();
            // When
            let history_file = fixture
                .options(OptionOwner::Global)
                .string(b"history-file");
            PromptHistoryView::new(ui.history()).load(
                &history_file,
                || {
                    ui.clients()
                        .home()
                        .get()
                },
                || {
                    fixture
                        .options(OptionOwner::Global)
                        .number(b"prompt-history-limit") as usize
                },
            );
            let history_file = fixture
                .options(OptionOwner::Global)
                .string(b"history-file");
            PromptHistoryView::new(ui.history()).save(&history_file, || {
                ui.clients()
                    .home()
                    .get()
            });
            let saved = fs::read(&path).unwrap();
            fs::remove_file(&path).unwrap();
            // Then
            assert_eq!(saved, b"command:\ncommand:one\ncommand:last\nsearch:\xff\r\n");
        }

        /// Given typed, legacy and non-UTF-8 lines, when loaded and saved, then type order and raw bytes persist.
        #[test]
        fn load_save_preserves_non_utf8_and_normalizes_type_prefixes() {
            use std::{fs, process};

            use soma_config::options;
            use soma_test_harness::child_test;
            // Given
            let fixture = UiFixture::new();
            let ui = fixture.borrow();
            let globals = ui
                .mux()
                .globals();
            let path = child_test::repo_root().join(format!("_ref/tmp/prompt-history-format-{}", process::id()));
            {
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                for name in [b"history-file".as_slice(), b"prompt-history-limit"] {
                    let definition = options::option_def::OptionDef::find(name).expect("known history option");
                    options.set_default(definition, None);
                }
                options.set_string(
                    b"history-file",
                    path.as_os_str()
                        .as_bytes(),
                    false,
                );
                options.set_number(b"prompt-history-limit", 10);
            }
            fs::write(&path, b"search:find:\xff\nlegacy:\xfe\ncommand:last\n").unwrap();
            // When
            let history_file = fixture
                .options(OptionOwner::Global)
                .string(b"history-file");
            PromptHistoryView::new(ui.history()).load(
                &history_file,
                || {
                    ui.clients()
                        .home()
                        .get()
                },
                || {
                    fixture
                        .options(OptionOwner::Global)
                        .number(b"prompt-history-limit") as usize
                },
            );
            let history_file = fixture
                .options(OptionOwner::Global)
                .string(b"history-file");
            PromptHistoryView::new(ui.history()).save(&history_file, || {
                ui.clients()
                    .home()
                    .get()
            });
            let saved = fs::read(&path).unwrap();
            fs::remove_file(&path).unwrap();
            // Then
            assert_eq!(saved, b"command:legacy:\xfe\ncommand:last\nsearch:find:\xff\n", "saved {saved:?}");
        }
    }

    #[test]
    fn typed_history_preserves_legacy_and_non_utf8_lines() {
        for (line, kind, value) in [
            (b"search:one:two".as_slice(), PromptKind::PROMPT_TYPE_SEARCH, b"one:two".as_slice()),
            (b"command:".as_slice(), PromptKind::PROMPT_TYPE_COMMAND, b"".as_slice()),
            (b"old:\xff".as_slice(), PromptKind::PROMPT_TYPE_COMMAND, b"old:\xff".as_slice()),
            (b"untyped".as_slice(), PromptKind::PROMPT_TYPE_COMMAND, b"untyped".as_slice()),
        ] {
            assert_eq!(typed_history(line), (kind, value));
        }
    }

    #[test]
    fn history_limit_shrink_applies_even_to_a_duplicate() {
        let mut entries = Vec::new();
        for line in [b"one".as_slice(), b"two".as_slice(), b"three".as_slice()] {
            add_history(&mut entries, line, 3);
        }
        add_history(&mut entries, b"three", 1);
        assert_eq!(entries, [BString::from("three")]);
        add_history(&mut entries, b"three", 0);
        assert!(entries.is_empty());
    }

    #[test]
    fn history_preserves_order_and_deduplicates_only_last_entry() {
        let mut entries = Vec::new();
        add_history(&mut entries, b"first", 2);
        add_history(&mut entries, b"second", 2);
        add_history(&mut entries, b"second", 2);
        assert_eq!(entries, [BString::from("first"), BString::from("second")]);
        add_history(&mut entries, b"first", 2);
        assert_eq!(entries, [BString::from("second"), BString::from("first")]);
        add_history(&mut entries, b"unused", 0);
        assert!(entries.is_empty());
    }

    #[test]
    fn history_navigation_returns_owned_raw_bytes() {
        let history = PromptHistory::new();
        history.add(PromptKind::PROMPT_TYPE_COMMAND, b"first-\xff", 2);
        history.add(PromptKind::PROMPT_TYPE_COMMAND, b"second", 2);
        let mut indices = [0; 2];

        assert_eq!(history.up(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), Some(BString::from("second")));
        assert_eq!(
            history.up(&mut indices, PromptKind::PROMPT_TYPE_COMMAND),
            Some(BString::from(b"first-\xff"))
        );
        assert_eq!(history.up(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), None);
        assert_eq!(history.down(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), BString::from("second"));
        assert_eq!(history.down(&mut indices, PromptKind::PROMPT_TYPE_COMMAND), BString::default());
    }
}
