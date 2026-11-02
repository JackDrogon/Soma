//! Temporary-file ownership for a pane editor, independent of result delivery or cancellation.

use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::{ffi, fs};

use bstr::BString;
use soma_text::c_string::c_string_bytes;

/// Sole owner of an editor's temporary path; dropping it performs best-effort unlink.
/// The process identity also travels with the file, while cancellation handles own no path.
pub struct EditorFile {
    path: Option<BString>,
    pid: Option<u32>,
}

impl EditorFile {
    /// Takes sole unlink responsibility for `path`; `None` is a pathless owner with nothing to remove.
    /// The PID is absent until the editor pane spawns its child.
    pub fn new(path: Option<BString>, pid: Option<u32>) -> Self {
        Self {
            path,
            pid,
        }
    }

    /// Raw temporary-path bytes borrowed until this owner is released; absent for pathless instances.
    pub fn path(&self) -> Option<&BString> {
        self.path
            .as_ref()
    }

    /// Recorded editor PID, absent before spawn and independent of file ownership and child liveness.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Updates the editor identity without changing path ownership or signalling the child.
    pub fn set_pid(&mut self, pid: Option<u32>) {
        self.pid = pid;
    }

    /// Reads only the file length sampled at open time, preserving raw replacement bytes.
    /// Open/metadata/read failures propagate, including `UnexpectedEof` when the file shrinks;
    /// appended bytes beyond the sample are ignored. Only a path-owning instance may read.
    pub fn read_buffer(&self) -> io::Result<Vec<u8>> {
        let path = self
            .path
            .as_ref()
            .expect("the pane owns the editor path");
        let path = ffi::OsStr::from_bytes(c_string_bytes(path));
        let file = fs::File::open(path)?;
        let length = file
            .metadata()?
            .len() as usize;
        let mut buffer = Vec::with_capacity(length);
        // Read the sampled size exactly: a truncated file discards the whole replacement, as before.
        file.take(length as u64)
            .read_to_end(&mut buffer)?;
        if buffer.len() != length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(buffer)
    }
}

impl Drop for EditorFile {
    /// Performs `spawn_editor_free()`'s best-effort unlink; a pathless fixture has nothing to remove.
    fn drop(&mut self) {
        let Some(path) = &self.path else { return };
        let path = ffi::OsStr::from_bytes(c_string_bytes(path));
        // Cleanup remains best-effort, including when the editor already removed its temporary file.
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::EditorFile;

    #[test]
    fn editor_identity_is_absent_until_spawn_and_can_be_cleared() {
        let mut file = EditorFile::new(None, None);
        assert_eq!(file.pid(), None);
        file.set_pid(Some(42));
        assert_eq!(file.pid(), Some(42));
        file.set_pid(None);
        assert_eq!(file.pid(), None);
    }
}
