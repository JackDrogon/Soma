#[path = "file/client_file.rs"]
mod client_file;

pub use client_file::*;

/// Writes the file-command error contract: the C library's reason, then the path.
pub(crate) fn write_file_error(
    message: &mut crate::platform::bytes::ByteWriter,
    error: &std::io::Error,
    path: &[u8],
) {
    message.os_error(error);
    message.bytes(b": ");
    message.bytes(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::bytes::build_bytes;
    use rustix::io::Errno;

    mod errors {
        use super::*;

        /// Given file failures and raw paths, when formatted, then libc wording and path bytes survive.
        #[test]
        fn reasons_and_non_utf8_paths_are_preserved() {
            // Given
            let cases: &[(Errno, &[u8])] = &[
                (Errno::NOENT, b"No such file or directory"),
                (Errno::ACCESS, b"Permission denied"),
                (Errno::INTR, b"Interrupted system call"),
                (Errno::NOTDIR, b"Not a directory"),
                (Errno::ISDIR, b"Is a directory"),
                (Errno::IO, b"Input/output error"),
                (Errno::LOOP, b"Too many levels of symbolic links"),
            ];
            for &(error, reason) in cases {
                // When
                let actual = build_bytes(|message| write_file_error(message, &error.into(), b"/path-\xff"));
                // Then
                let mut expected = reason.to_vec();
                expected.extend_from_slice(b": /path-\xff");
                assert_eq!(actual.as_slice(), expected, "error {error:?}");
            }
        }
    }
}
