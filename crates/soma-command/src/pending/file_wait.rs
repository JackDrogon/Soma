use std::io;

use bstr::BString;
use soma_error::error::{ClientError, Result};

/// A file's terminal payload, owned independently of the transfer's registry record.
#[derive(Debug)]
pub struct FileDone {
    /// The original raw path for command diagnostics and parsing.
    pub path: BString,
    /// All read bytes, or the terminal I/O failure.
    pub result: io::Result<Vec<u8>>,
}

impl FileDone {
    /// The bytes, or the failure as tmux reports it: `<strerror>: <path>`.
    /// # Errors
    /// Returns `ClientError::FileIo` carrying this file's path when the transfer failed.
    pub fn into_bytes(self) -> Result<Vec<u8>> {
        let Self {
            path,
            result,
        } = self;

        result.map_err(|source| {
            ClientError::FileIo {
                path,
                source,
            }
            .into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn into_bytes_keeps_successful_bytes_and_names_the_path_in_failures() {
        use soma_error::error::Message;

        let read = FileDone {
            path: "present".into(),
            result: Ok(b"bytes".to_vec()),
        };
        assert_eq!(
            read.into_bytes()
                .unwrap(),
            b"bytes"
        );

        let failed = FileDone {
            path: BString::from(&b"missing-\xff"[..]),
            result: Err(io::Error::from_raw_os_error(2)),
        };
        let message = failed
            .into_bytes()
            .unwrap_err()
            .message();
        assert!(message.ends_with(b": missing-\xff"), "{message:?}");
    }
}
