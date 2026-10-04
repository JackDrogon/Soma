#[path = "file/client_file.rs"]
mod client_file;

pub use client_file::*;

#[cfg(test)]
mod tests {
    use crate::error::{ClientError, Error, Message};
    use bstr::BString;
    use rustix::io::Errno;

    mod errors {
        use super::*;

        /// Given file failures and raw paths, when formatted, then libc wording and path bytes survive.
        #[test]
        fn raw_paths_preserved() {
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
                let failure = Error::from(ClientError::FileIo {
                    path: BString::from(b"/path-\xff"),
                    source: error.into(),
                });
                let actual = failure.message();
                // Then
                let mut expected = reason.to_vec();
                expected.extend_from_slice(b": /path-\xff");
                assert_eq!(actual.as_slice(), expected, "error {error:?}");
            }
        }
    }
}
