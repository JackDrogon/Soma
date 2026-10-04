use super::prompt_history::typed_history;
use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::config::options::OptionOwner;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::ui::prompt::PromptKind;
use bstr::BString;
use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::os::unix::ffi::OsStrExt;

/// Prompt history persistence and insertion with the role's current configured history limit.
#[derive(Clone, Copy)]
pub(crate) struct PromptHistoryView<'a> {
    core: &'a CoreState,
}

impl<'a> PromptHistoryView<'a> {
    /// Borrows the role root for one history operation.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Adds raw line bytes, applying the limit even when the last line is a duplicate.
    pub(crate) fn add(&self, line: &[u8], history_type: PromptKind) {
        let limit = self
            .core
            .options(OptionOwner::Global)
            .number(b"prompt-history-limit") as usize;
        self.core
            .with_prompt_history(|history| history.add(history_type, line, limit));
    }

    /// Copies one kind's entries without keeping history storage borrowed.
    pub(crate) fn entries(&self, kind: PromptKind) -> Vec<BString> {
        self.core
            .with_prompt_history(|history| history.snapshot(kind))
    }

    /// Clears only the selected history kind.
    pub(crate) fn clear(&self, kind: PromptKind) {
        self.core
            .with_prompt_history(|history| history.clear(kind));
    }

    fn history_file(&self) -> Option<CString> {
        let history_file = self
            .core
            .options(OptionOwner::Global)
            .string(b"history-file");
        if history_file.is_empty() {
            return None;
        }
        if history_file.starts_with(b"/") {
            return Some(build_c_string(|path| path.bytes(&history_file)));
        }
        if !history_file.starts_with(b"~/") {
            return None;
        }
        let home = self
            .core
            .home()?;
        Some(build_c_string(|path| {
            path.bytes(&home);
            path.bytes(&history_file[1..]);
        }))
    }

    /// Loads byte lines through the same insertion limit as an accepted prompt.
    pub(crate) fn load(&self) {
        let Some(history_file) = self.history_file() else {
            return;
        };
        crate::log_debug!("loading history from {}", LogBytes(history_file.to_bytes()));
        let file = match File::open(OsStr::from_bytes(history_file.to_bytes())) {
            Ok(file) => file,
            Err(error) => {
                crate::log_debug!("{}: {}", LogBytes(history_file.to_bytes()), error);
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
                    crate::log_debug!("{}: {}", LogBytes(history_file.to_bytes()), error);
                    break;
                }
            }
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            // The saved format still uses C-string semantics for embedded NUL bytes.
            let (kind, bytes) = typed_history(c_string_bytes(&line));
            self.add(bytes, kind);
        }
    }

    /// Saves history in type order, preserving raw bytes and the first-NUL boundary.
    pub(crate) fn save(&self) {
        let Some(history_file) = self.history_file() else {
            return;
        };
        crate::log_debug!("saving history to {}", LogBytes(history_file.to_bytes()));
        let file = match File::create(OsStr::from_bytes(history_file.to_bytes())) {
            Ok(file) => file,
            Err(error) => {
                crate::log_debug!("{}: {}", LogBytes(history_file.to_bytes()), error);
                return;
            }
        };
        let mut writer = BufWriter::new(file);
        let saved = (|| -> std::io::Result<()> {
            for kind in PromptKind::HISTORY_KINDS {
                let entries = self.entries(kind);
                for entry in entries {
                    writer.write_all(
                        kind.name()
                            .to_bytes(),
                    )?;
                    writer.write_all(b":")?;
                    writer.write_all(c_string_bytes(&entry))?;
                    writer.write_all(b"\n")?;
                }
            }
            writer.flush()
        })();
        if let Err(error) = saved {
            crate::log_debug!("{}: {}", LogBytes(history_file.to_bytes()), error);
        }
    }
}

#[cfg(test)]
mod tests {
    mod paths {
        /// Given an unset or relative history path, when resolved, then persistence remains disabled.
        #[test]
        fn unset_and_relative_paths_do_not_enable_persistence() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.global_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"history-file").unwrap());
            for path in [b"".as_slice(), b"relative/history"] {
                core.global_options()
                    .borrow_mut()
                    .set_string(b"history-file", path, false);
                // When / Then
                assert!(
                    core.prompt_history()
                        .history_file()
                        .is_none(),
                    "path {path:?}"
                );
            }
        }
    }
}
