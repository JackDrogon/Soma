use crate::platform::shell::shell_argv0_name;

/// Owns a shell basename, with a leading dash for login shells.
/// The exec image copies these bytes before fork.
pub struct PreparedShellArgv0 {
    bytes: Vec<u8>,
}

impl PreparedShellArgv0 {
    /// Allocates the raw basename and optional login prefix in the parent.
    /// Empty names and trailing-slash paths retain the shell naming policy's exact bytes.
    pub fn prepare(shell: &[u8], is_login: bool) -> Self {
        let name = shell_argv0_name(shell);
        let length = name.len() + usize::from(is_login);
        let mut bytes = Vec::with_capacity(length);
        if is_login {
            bytes.push(b'-');
        }
        bytes.extend_from_slice(name);
        Self {
            bytes,
        }
    }

    /// Prepared shell argv0 without a NUL terminator.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    mod given_prepared_process_inputs {
        use super::super::PreparedShellArgv0;

        /// Given shell paths, when argv0 is prepared, then basename and trailing-slash bytes are preserved.
        #[test]
        fn shell_names_preserve_empty_trailing_slash_and_non_utf8_bytes() {
            // Given
            let cases: [(&[u8], &[u8]); 6] = [
                (b"/bin/sh", b"sh"),
                (b"sh", b"sh"),
                (b"", b""),
                (b"/bin/", b"/bin/"),
                (b"/raw/shell-\xff", b"shell-\xff"),
                (b"/raw/shell-\xff\0/ignored", b"shell-\xff"),
            ];
            for (shell, expected) in cases {
                // When
                let prepared = PreparedShellArgv0::prepare(shell, false);
                let argv0 = prepared.as_bytes();

                // Then
                assert_eq!(argv0, expected, "shell {shell:?}");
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
            let shell = b"/raw/-shell-\xfe";

            // When
            let prepared = PreparedShellArgv0::prepare(shell, true);
            let argv0 = prepared.as_bytes();

            // Then
            assert_eq!(argv0, b"--shell-\xfe");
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
