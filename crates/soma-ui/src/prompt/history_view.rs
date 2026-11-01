use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::os::unix::ffi::OsStrExt;

use bstr::BString;
use soma_platform::bytes::built_bytes;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use crate::prompt::history::{PromptHistory, typed_history};
use crate::prompt::prompt_kind::PromptKind;

/// Prompt history persistence and insertion with configuration supplied at each operation.
/// Borrows storage without retaining an entries-cell borrow across filesystem I/O.
#[derive(Clone, Copy)]
pub struct PromptHistoryView<'a> {
    history: &'a PromptHistory,
}

impl<'a> PromptHistoryView<'a> {
    /// Borrows role-owned history without reading configuration or its entries.
    pub fn new(history: &'a PromptHistory) -> Self {
        Self {
            history,
        }
    }

    /// Adds raw line bytes, applying the limit even when the last line is a duplicate.
    /// Port of `prompt_add_history()`; invalid kinds are ignored and callers supply the current limit.
    pub(crate) fn add(&self, line: &[u8], history_type: PromptKind, limit: usize) {
        self.history
            .add(history_type, line, limit);
    }

    /// Copies one kind's entries without keeping history storage borrowed.
    /// Invalid kinds yield no entries; snapshots remain valid after subsequent insertion or clearing.
    pub fn entries(&self, kind: PromptKind) -> Vec<BString> {
        self.history
            .snapshot(kind)
    }

    /// Clears only the selected history kind.
    /// Invalid kinds are ignored; navigation state remains owned by each prompt.
    pub fn clear(&self, kind: PromptKind) {
        self.history
            .clear(kind);
    }

    /// Resolves `history-file`, requesting the role's home directory only for a `~/` path.
    /// Returns `None` for empty or other relative paths, or when tilde expansion has no home directory.
    /// Port of `prompt_find_history_file()`; the owned path retains the upstream first-NUL boundary.
    fn history_file(history_file: &[u8], home: impl FnOnce() -> Option<BString>) -> Option<BString> {
        if history_file.is_empty() {
            return None;
        }
        if history_file.starts_with(b"/") {
            return Some(built_bytes(|path| path.bytes(history_file)));
        }
        if !history_file.starts_with(b"~/") {
            return None;
        }
        let home = home()?;
        Some(built_bytes(|path| {
            path.bytes(&home);
            path.bytes(&history_file[1..]);
        }))
    }

    /// Loads byte lines through the same insertion limit as an accepted prompt.
    /// Port of `prompt_load_history()`: strips only the trailing newline and recognizes typed prefixes.
    /// Disabled paths do nothing; open/read errors are logged, retaining entries already loaded.
    /// The limit provider runs after each line is decoded, immediately before insertion.
    pub fn load(
        &self,
        history_file: &[u8],
        home: impl FnOnce() -> Option<BString>,
        mut limit: impl FnMut() -> usize,
    ) {
        let Some(history_file) = Self::history_file(history_file, home) else {
            return;
        };
        soma_platform::log_debug!("loading history from {}", LogBytes::new(&history_file));
        let file = match File::open(OsStr::from_bytes(&history_file)) {
            Ok(file) => file,
            Err(error) => {
                soma_platform::log_debug!("{}: {}", LogBytes::new(&history_file), error);
                return;
            }
        };
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) => {
                    soma_platform::log_debug!("{}: {}", LogBytes::new(&history_file), error);
                    break;
                }
            }
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            // The saved format still uses C-string semantics for embedded NUL bytes.
            let (kind, bytes) = typed_history(c_string_bytes(&line));
            self.add(bytes, kind, limit());
        }
    }

    /// Saves history in type order, preserving raw bytes and the first-NUL boundary.
    /// Port of `prompt_save_history()`; creates or truncates the configured file and flushes typed lines.
    /// Disabled paths do nothing; create/write/flush errors are logged rather than returned.
    pub fn save(&self, history_file: &[u8], home: impl FnOnce() -> Option<BString>) {
        let Some(history_file) = Self::history_file(history_file, home) else {
            return;
        };
        soma_platform::log_debug!("saving history to {}", LogBytes::new(&history_file));
        let file = match File::create(OsStr::from_bytes(&history_file)) {
            Ok(file) => file,
            Err(error) => {
                soma_platform::log_debug!("{}: {}", LogBytes::new(&history_file), error);
                return;
            }
        };
        let mut writer = BufWriter::new(file);
        let saved = (|| -> io::Result<()> {
            for kind in PromptKind::HISTORY_KINDS {
                let entries = self.entries(kind);
                for entry in entries {
                    writer.write_all(
                        kind.name()
                            .as_bytes(),
                    )?;
                    writer.write_all(b":")?;
                    writer.write_all(c_string_bytes(&entry))?;
                    writer.write_all(b"\n")?;
                }
            }
            writer.flush()
        })();
        if let Err(error) = saved {
            soma_platform::log_debug!("{}: {}", LogBytes::new(&history_file), error);
        }
    }
}

/// Test access to history insertion with an explicit kind and retention limit.
#[cfg(test)]
pub mod test_hooks {
    use super::{PromptHistoryView, PromptKind};

    /// Adds a line to typed prompt history under its current limit.
    pub fn add(view: &PromptHistoryView<'_>, line: &[u8], history_type: PromptKind, limit: usize) {
        view.add(line, history_type, limit);
    }
}

#[cfg(test)]
mod tests {
    mod paths {
        use bstr::BString;

        use super::super::PromptHistoryView;

        /// Given an unset or relative history path, when resolved, then persistence remains disabled.
        #[test]
        fn unset_and_relative_paths_do_not_enable_persistence() {
            // Given
            for path in [b"".as_slice(), b"relative/history"] {
                // When / Then
                assert!(
                    PromptHistoryView::history_file(path, || panic!("home must not be read")).is_none(),
                    "path {path:?}"
                );
            }
        }

        /// Absolute paths retain raw bytes and the first-NUL boundary without consulting home.
        #[test]
        fn absolute_paths_do_not_read_home() {
            let path =
                PromptHistoryView::history_file(b"/history-\xff\0ignored", || panic!("home must not be read"))
                    .unwrap();
            assert_eq!(path, b"/history-\xff");
        }

        /// Tilde paths request home once and preserve missing-home and C-string behavior.
        #[test]
        fn tilde_paths_read_home_once_and_keep_raw_bytes() {
            let mut calls = 0;
            let path = PromptHistoryView::history_file(b"~/history-\xff\0ignored", || {
                calls += 1;
                Some(BString::from(b"/home/\xfe".as_slice()))
            })
            .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(path, b"/home/\xfe/history-\xff");
            assert!(PromptHistoryView::history_file(b"~/history", || None).is_none());
            let path = PromptHistoryView::history_file(b"~/history", || {
                Some(BString::from(b"/home/\xfe\0ignored".as_slice()))
            })
            .unwrap();
            assert_eq!(path, b"/home/\xfe");
        }
    }

    mod loading {
        use std::os::unix::ffi::OsStrExt;

        use bstr::BString;

        use super::super::{PromptHistory, PromptHistoryView, PromptKind};

        /// Each decoded line samples its own limit before acquiring an entries-cell borrow.
        #[test]
        fn limits_are_read_at_each_insertion_including_duplicates() {
            use std::{fs, process};

            use soma_test_harness::child_test;
            let history = PromptHistory::new();
            let view = PromptHistoryView::new(&history);
            let path = child_test::repo_root().join(format!("_ref/tmp/prompt-history-limits-{}", process::id()));
            fs::write(&path, b"command:first\ncommand:second\ncommand:second\nsearch:third").unwrap();
            let mut calls = 0;
            let mut snapshots = Vec::new();
            view.load(
                path.as_os_str()
                    .as_bytes(),
                || panic!("absolute paths must not read home"),
                || {
                    snapshots.push(view.entries(PromptKind::PROMPT_TYPE_COMMAND));
                    let limit = [3, 3, 1, 0][calls];
                    calls += 1;
                    limit
                },
            );
            fs::remove_file(&path).unwrap();
            assert_eq!(calls, 4);
            assert_eq!(
                snapshots,
                [
                    vec![],
                    vec![BString::from("first")],
                    vec![BString::from("first"), BString::from("second")],
                    vec![BString::from("second")],
                ]
            );
            assert_eq!(view.entries(PromptKind::PROMPT_TYPE_COMMAND), [BString::from("second")]);
            assert!(
                view.entries(PromptKind::PROMPT_TYPE_SEARCH)
                    .is_empty()
            );
        }

        /// Disabled paths, missing files, and read errors never sample an insertion limit.
        #[test]
        fn unsuccessful_loads_do_not_read_limits_or_change_history() {
            use std::process;

            use soma_test_harness::child_test;
            let history = PromptHistory::new();
            let view = PromptHistoryView::new(&history);
            view.add(b"retained", PromptKind::PROMPT_TYPE_COMMAND, 10);
            let directory = child_test::repo_root().join("_ref/tmp");
            let missing = directory.join(format!("prompt-history-missing-{}", process::id()));
            for path in [
                b"".as_slice(),
                b"relative/history",
                missing
                    .as_os_str()
                    .as_bytes(),
                directory
                    .as_os_str()
                    .as_bytes(),
            ] {
                view.load(path, || panic!("home must not be read"), || panic!("limit must not be read"));
            }
            view.load(b"~/history", || None, || panic!("limit must not be read"));
            assert_eq!(view.entries(PromptKind::PROMPT_TYPE_COMMAND), [BString::from("retained")]);
        }
    }
}
