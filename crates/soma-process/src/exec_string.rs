use std::ffi::CString;

use rustix::{io, process};
use soma_text::c_string::c_string_bytes;

/// Frozen OS string owned by a parent-prepared exec image, never constructed after fork.
pub(super) struct ExecString {
    value: CString,
}

impl ExecString {
    /// Copies `bytes` up to the first NUL, as C would read them, and appends the one terminator exec needs.
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self {
            value: CString::new(c_string_bytes(bytes)).expect("exec string was cut at its first NUL"),
        }
    }

    /// Environment names are validated by the caller; the value keeps its exported prefix.
    pub(super) fn variable(name: &[u8], value: &[u8]) -> Self {
        let mut bytes = Vec::with_capacity(name.len() + 1 + value.len());
        bytes.extend_from_slice(name);
        bytes.push(b'=');
        bytes.extend_from_slice(value);
        Self::new(&bytes)
    }

    /// The string's bytes without the terminator.
    pub(super) fn as_bytes(&self) -> &[u8] {
        self.value
            .as_bytes()
    }

    /// The string's bytes including its one terminator, exactly what the child's exec reads.
    pub(super) fn as_bytes_with_nul(&self) -> &[u8] {
        self.value
            .as_bytes_with_nul()
    }

    /// The address argv and envp tables store; valid while this value lives, which spans the child's exec.
    pub(super) fn as_ptr(&self) -> *const u8 {
        self.value
            .as_ptr()
            .cast()
    }

    /// Uses the prepared terminator directly, including for paths too long for a stack conversion.
    pub(super) fn chdir(&self) -> io::Result<()> {
        process::chdir(
            self.value
                .as_c_str(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ExecString;

    #[test]
    fn raw_inputs_have_exactly_one_terminal_nul() {
        for (input, expected) in [
            (b"".as_slice(), b"\0".as_slice()),
            (b"\0ignored", b"\0"),
            (b"raw-\xff", b"raw-\xff\0"),
            (b"raw-\xff\0ignored\0", b"raw-\xff\0"),
        ] {
            let prepared = ExecString::new(input);
            assert_eq!(prepared.as_bytes_with_nul(), expected);
            assert_eq!(prepared.as_bytes(), &expected[..expected.len() - 1]);
            assert_eq!(
                prepared.as_ptr(),
                prepared
                    .as_bytes_with_nul()
                    .as_ptr()
            );
        }
    }
}
