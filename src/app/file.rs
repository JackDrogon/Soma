#[path = "file/client_file.rs"]
mod client_file;

pub use client_file::*;

/// Writes the file-command error contract, preserving libc's locale-dependent reason bytes.
pub(crate) fn write_file_error(
    message: &mut crate::platform::bytes::ByteWriter,
    error: nix::errno::Errno,
    path: &[u8],
) {
    message.bytes(&crate::platform::libc_str::strerror(error as i32));
    message.bytes(b": ");
    message.bytes(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::bytes::try_build_bytes;
    use nix::errno::Errno;

    mod errors {
        use super::*;

        /// Given file failures and raw paths, when formatted, then libc wording and path bytes survive.
        #[test]
        fn reasons_and_non_utf8_paths_are_preserved() {
            // Given
            let cases: &[(Errno, &[u8])] = &[
                (Errno::ENOENT, b"No such file or directory"),
                (Errno::EACCES, b"Permission denied"),
                (Errno::EINTR, b"Interrupted system call"),
                (Errno::ENOTDIR, b"Not a directory"),
                (Errno::EISDIR, b"Is a directory"),
                (Errno::EIO, b"Input/output error"),
                (Errno::ELOOP, b"Too many levels of symbolic links"),
            ];
            for &(error, reason) in cases {
                // When
                let actual = try_build_bytes(|message| write_file_error(message, error, b"/path-\xff")).unwrap();
                // Then
                let mut expected = reason.to_vec();
                expected.extend_from_slice(b": /path-\xff");
                assert_eq!(actual.as_slice(), expected, "error {error:?}");
            }
        }
    }
}
