use super::prompt_history::{PROMPT_NTYPES, prompt_find_history_file, typed_history};
use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::config::options::OptionOwner;
use crate::platform::bytes::c_string_bytes;
use crate::ui::prompt::PromptKind;
use std::ffi::OsStr;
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

    /// Loads byte lines through the same insertion limit as an accepted prompt.
    pub(crate) fn load(&self) {
        let Some(history_file) = prompt_find_history_file(self.core) else {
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
        let Some(history_file) = prompt_find_history_file(self.core) else {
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
            for history_type in 0..PROMPT_NTYPES {
                let kind = PromptKind(history_type);
                let entries = self
                    .core
                    .with_prompt_history(|history| history.snapshot(kind));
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
