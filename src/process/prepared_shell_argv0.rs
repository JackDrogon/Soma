use crate::platform::shell::shell_argv0_name;
use std::ffi::CStr;

/// Owns a NUL-terminated shell basename, with a leading dash for login shells.
/// The byte buffer is completed before fork and stays frozen while argv borrows it.
pub struct PreparedShellArgv0 {
    bytes: Vec<u8>,
}

impl PreparedShellArgv0 {
    /// Allocates the raw basename and optional login prefix in the parent.
    /// Empty names and trailing-slash paths retain the shell naming policy's exact bytes.
    pub fn prepare(shell: &CStr, is_login: bool) -> Self {
        let name = shell_argv0_name(shell.to_bytes());
        let length = name.len() + usize::from(is_login) + 1;
        let mut bytes = Vec::with_capacity(length);
        if is_login {
            bytes.push(b'-');
        }
        bytes.extend_from_slice(name);
        bytes.push(0);
        Self {
            bytes,
        }
    }

    /// Prepared shell argv0 borrowed for no longer than its frozen parent-side storage.
    /// # Panics
    /// Panics if preparation's single-terminal-NUL invariant is broken.
    pub fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.bytes).expect("prepared shell basename contains NUL")
    }
}

#[cfg(test)]
mod tests {
    mod given_prepared_process_inputs {
        use super::super::PreparedShellArgv0;
        use std::ffi::CString;

        /// Given shell paths, when argv0 is prepared, then basename and trailing-slash bytes are preserved.
        #[test]
        fn shell_names_preserve_empty_trailing_slash_and_non_utf8_bytes() {
            // Given
            let cases: [(&[u8], &[u8]); 5] = [
                (b"/bin/sh", b"sh"),
                (b"sh", b"sh"),
                (b"", b""),
                (b"/bin/", b"/bin/"),
                (b"/raw/shell-\xff", b"shell-\xff"),
            ];
            for (shell, expected) in cases {
                let shell = CString::new(shell).unwrap();

                // When
                let prepared = PreparedShellArgv0::prepare(&shell, false);
                let argv0 = prepared.as_c_str();

                // Then
                assert_eq!(argv0.to_bytes(), expected, "shell {shell:?}");
                assert_eq!(
                    argv0
                        .as_ptr()
                        .cast::<u8>(),
                    prepared
                        .bytes
                        .as_ptr()
                );
            }
        }

        /// Given a raw shell basename, when preparing a login shell, then exactly one dash precedes it.
        #[test]
        fn login_argv0_prefixes_the_raw_basename() {
            // Given
            let shell = CString::new(b"/raw/-shell-\xfe".as_slice()).unwrap();

            // When
            let prepared = PreparedShellArgv0::prepare(&shell, true);
            let argv0 = prepared.as_c_str();

            // Then
            assert_eq!(argv0.to_bytes(), b"--shell-\xfe");
            assert_eq!(
                argv0
                    .as_ptr()
                    .cast::<u8>(),
                prepared
                    .bytes
                    .as_ptr()
            );
        }
    }
}
