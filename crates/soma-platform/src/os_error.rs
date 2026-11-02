//! The C library's text for OS errors, as tmux prints it.

use std::io;

use bstr::BString;
use rustix::io as rustix_io;
use soma_error::error::sink_bytes::built_bytes;

/// The `strerror` text tmux prints for `error`.
pub fn error_text(error: &io::Error) -> BString {
    // tmux reads errno, so an error without an OS code reads as EINVAL.
    let fallback = io::Error::from(rustix_io::Errno::INVAL);
    let error = if error
        .raw_os_error()
        .is_some()
    {
        error
    } else {
        &fallback
    };
    built_bytes(|message| message.os_error(error))
}

#[cfg(test)]
mod tests {
    use std::io;

    use rustix::io as rustix_io;

    use super::error_text;

    /// Given OS and non-OS errors, when formatted, then glibc's wording is kept and non-OS errors read as EINVAL.
    #[test]
    fn errors_keep_libc_wording() {
        // Given
        let cases: &[(io::Error, &[u8])] = &[
            (io::Error::from(rustix_io::Errno::LOOP), b"Too many levels of symbolic links"),
            (io::Error::from(rustix_io::Errno::NOENT), b"No such file or directory"),
            (io::Error::other("not an OS error"), b"Invalid argument"),
        ];
        for (error, expected) in cases {
            // When
            let message = error_text(error);
            // Then
            assert_eq!(&message[..], *expected, "{error}");
        }
    }
}
