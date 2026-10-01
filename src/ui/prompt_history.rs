use crate::app::core::CoreState;
use crate::app::tmux::find_home_for_core;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::ui::prompt::PromptKind;
use bstr::BString;
use std::cell::RefCell;
use std::ffi::CString;

pub const PROMPT_NTYPES: u32 = 2;

/// Prompt histories owned by one role root.
pub(crate) struct PromptHistory {
    entries: [RefCell<Vec<BString>>; PROMPT_NTYPES as usize],
}

impl PromptHistory {
    pub(crate) fn new() -> Self {
        Self {
            entries: std::array::from_fn(|_| RefCell::new(Vec::new())),
        }
    }

    pub(super) fn add(&self, history_type: PromptKind, line: &[u8], limit: usize) {
        let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        else {
            return;
        };
        add_history(&mut entries.borrow_mut(), line, limit);
    }

    pub(crate) fn up(
        &self,
        indices: &mut [u32; PROMPT_NTYPES as usize],
        history_type: PromptKind,
    ) -> Option<BString> {
        let entries = self
            .entries
            .get(history_type.0 as usize)?
            .borrow();
        let size = entries.len() as u32;
        let index = &mut indices[history_type.0 as usize];
        if size == 0 || *index == size {
            return None;
        }
        *index += 1;
        Some(entries[(size - *index) as usize].clone())
    }

    pub(crate) fn down(&self, indices: &mut [u32; PROMPT_NTYPES as usize], history_type: PromptKind) -> BString {
        let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        else {
            return BString::default();
        };
        let entries = entries.borrow();
        let size = entries.len() as u32;
        let index = &mut indices[history_type.0 as usize];
        if size == 0 || *index == 0 {
            return BString::default();
        }
        *index -= 1;
        if *index == 0 {
            return BString::default();
        }
        entries[(size - *index) as usize].clone()
    }

    pub(super) fn snapshot(&self, history_type: PromptKind) -> Vec<BString> {
        let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        else {
            return Vec::new();
        };
        entries
            .borrow()
            .clone()
    }

    fn clear(&self, history_type: PromptKind) {
        if let Some(entries) = self
            .entries
            .get(history_type.0 as usize)
        {
            entries
                .borrow_mut()
                .clear();
        }
    }
}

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

pub(super) fn prompt_find_history_file(core: &CoreState) -> Option<CString> {
    let history_file = core
        .options(crate::config::options::OptionOwner::Global)
        .string(b"history-file");
    if history_file.is_empty() {
        return None;
    }
    if history_file.starts_with(b"/") {
        return Some(build_c_string_or_fatal(|path| path.bytes(&history_file)));
    }
    if !history_file.starts_with(b"~/") {
        return None;
    }
    let home = find_home_for_core(core)?;
    Some(build_c_string_or_fatal(|path| {
        path.bytes(&home);
        path.bytes(&history_file[1..]);
    }))
}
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
pub fn prompt_history_entries(core: &CoreState, history_type: PromptKind) -> Vec<BString> {
    core.with_prompt_history(|history| history.snapshot(history_type))
}
pub fn prompt_history_clear(core: &CoreState, history_type: PromptKind) {
    core.with_prompt_history(|history| history.clear(history_type));
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::{PromptHistory, PromptKind, add_history, typed_history};

    mod file_format {
        use std::os::unix::ffi::OsStrExt;

        /// Given blank, NUL-terminated and unterminated file lines, when loaded, then getline's byte boundaries persist.
        #[test]
        fn nul_and_final_line_boundaries_keep_their_c_string_semantics() {
            // Given
            let core = crate::app::core::test_core();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("_ref/tmp/prompt-history-boundaries-{}", std::process::id()));
            {
                let mut options = core
                    .global_options()
                    .borrow_mut();
                for name in [b"history-file".as_slice(), b"prompt-history-limit"] {
                    options.set_default(&core, crate::config::options::OptionDef::find(name).unwrap());
                }
                options.set_string(
                    b"history-file",
                    path.as_os_str()
                        .as_bytes(),
                    false,
                );
                options.set_number(b"prompt-history-limit", 10);
            }
            std::fs::write(&path, b"\ncommand:one\0ignored\nsearch:\xff\r\nlast").unwrap();
            // When
            core.prompt_history()
                .load();
            core.prompt_history()
                .save();
            let saved = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            // Then
            assert_eq!(saved, b"command:\ncommand:one\ncommand:last\nsearch:\xff\r\n");
        }

        /// Given typed, legacy and non-UTF-8 lines, when loaded and saved, then type order and raw bytes persist.
        #[test]
        fn load_save_preserves_non_utf8_and_normalizes_type_prefixes() {
            // Given
            let core = crate::app::core::test_core();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("_ref/tmp/prompt-history-format-{}", std::process::id()));
            {
                let mut options = core
                    .global_options()
                    .borrow_mut();
                for name in [b"history-file".as_slice(), b"prompt-history-limit"] {
                    let definition =
                        crate::config::options::OptionDef::find(name).expect("known history option");
                    options.set_default(&core, definition);
                }
                options.set_string(
                    b"history-file",
                    path.as_os_str()
                        .as_bytes(),
                    false,
                );
                options.set_number(b"prompt-history-limit", 10);
            }
            std::fs::write(&path, b"search:find:\xff\nlegacy:\xfe\ncommand:last\n").unwrap();
            // When
            core.prompt_history()
                .load();
            core.prompt_history()
                .save();
            let saved = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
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
