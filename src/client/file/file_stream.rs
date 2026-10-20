use super::file_protocol::{MAX_FILE_PAYLOAD, STREAM_MESSAGE_SIZE};
use crate::ipc::encode_file_message;
use crate::process::{MessageType, PeerSender};
use std::io;

/// A peer's stream identity, distinct from the descriptor carried by an open message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FileStream(i32);

impl From<i32> for FileStream {
    fn from(stream: i32) -> Self {
        Self(stream)
    }
}

impl std::fmt::Display for FileStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0
            .fmt(formatter)
    }
}

impl FileStream {
    /// Wraps a peer's wire stream number without taking ownership of a descriptor.
    pub(crate) fn new(stream: i32) -> Self {
        Self(stream)
    }

    /// Returns the wire stream number without retaining the wrapper.
    pub(crate) fn into_inner(self) -> i32 {
        self.0
    }

    /// Encodes this stream and its errno, substituting EIO only for errors
    /// without an OS code. Success remains wire errno zero.
    pub(super) fn encode_result(self, error: Option<&io::Error>) -> Vec<u8> {
        let error = error.map_or(0, |error| {
            error
                .raw_os_error()
                .unwrap_or(rustix::io::Errno::IO.raw_os_error())
        });
        encode_file_message([self.0, error], &[], false)
    }

    /// Splits raw read data into MSG_READ frames within the imsg payload limit,
    /// retaining stream identity on every frame. An absent peer is silent and
    /// send failures do not replace the stream's recorded I/O result.
    pub(super) fn send_read(self, peer: Option<&PeerSender>, bytes: &[u8]) {
        // Each MSG_READ must fit in one imsg, including its stream identity.
        for chunk in bytes.chunks(MAX_FILE_PAYLOAD - STREAM_MESSAGE_SIZE) {
            crate::log_debug!("read {} from file {self}", chunk.len());
            let message = encode_file_message([self.0], chunk, false);
            if let Some(peer) = peer {
                let _ = peer.send(MessageType::MSG_READ, &message, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod wire {
        use super::super::FileStream;
        use crate::ipc::{decode_file_message, decode_file_result, encode_file_message};
        use rustix::fs::OFlags;
        use std::io;

        /// Given protocol failures, when sent, then the peer receives the original errno integer.
        #[test]
        fn protocol_failures_keep_their_errno_numbers() {
            // Given / When / Then
            for error in [
                rustix::io::Errno::INTR,
                rustix::io::Errno::BADF,
                rustix::io::Errno::TOOBIG,
                rustix::io::Errno::INVAL,
                rustix::io::Errno::IO,
            ] {
                let error = io::Error::from(error);
                let number = error
                    .raw_os_error()
                    .unwrap();
                let payload = FileStream(23).encode_result(Some(&error));
                assert_eq!(&payload[4..], &number.to_ne_bytes(), "wire error {error:?}");
                let (stream, result) = decode_file_result(&payload).unwrap();
                assert_eq!(stream, 23);
                assert_eq!(
                    result
                        .unwrap_err()
                        .raw_os_error(),
                    Some(number)
                );
            }
        }

        /// Given stream IDs at the signed integer boundaries, when results are encoded, then native bytes round-trip.
        #[test]
        fn result_frames_preserve_the_entire_stream_id() {
            // Given / When / Then
            for stream in [i32::MIN, -1, 0, 1, i32::MAX] {
                for number in [0i32, rustix::io::Errno::IO.raw_os_error()] {
                    let error = (number != 0).then(|| io::Error::from_raw_os_error(number));
                    let payload = FileStream(stream).encode_result(error.as_ref());
                    let mut expected = stream
                        .to_ne_bytes()
                        .to_vec();
                    expected.extend_from_slice(&number.to_ne_bytes());
                    assert_eq!(payload, expected);
                    let (decoded_stream, result) = decode_file_result(&payload).unwrap();
                    assert_eq!(decoded_stream, stream);
                    assert_eq!(
                        result
                            .err()
                            .and_then(|error| error.raw_os_error()),
                        error.and_then(|error| error.raw_os_error())
                    );
                }
            }
        }

        /// Given truncated or extended result frames, when decoded, then only two complete native integers pass.
        #[test]
        fn result_frames_reject_both_truncation_and_trailing_bytes() {
            // Given
            let frame = FileStream(7).encode_result(None);
            // When / Then
            for length in 0..frame.len() {
                assert!(decode_file_result(&frame[..length]).is_none(), "accepted length {length}");
            }
            let mut extended = frame;
            extended.push(0xff);
            assert!(decode_file_result(&extended).is_none(), "accepted a trailing byte");
        }

        #[test]
        fn open_message_keeps_native_integer_layout_and_raw_path_bytes() {
            let payload = encode_file_message([7, -1, OFlags::APPEND.bits() as i32], b"path\xff", true);
            let mut expected = Vec::new();
            expected.extend_from_slice(&7i32.to_ne_bytes());
            expected.extend_from_slice(&(-1i32).to_ne_bytes());
            expected.extend_from_slice(
                &OFlags::APPEND
                    .bits()
                    .to_ne_bytes(),
            );
            expected.extend_from_slice(b"path\xff\0");
            assert_eq!(payload, expected);

            let ([stream, descriptor, flags], path) = decode_file_message(&payload).unwrap();
            assert_eq!((stream, descriptor, flags), (7, -1, OFlags::APPEND.bits() as i32));
            assert_eq!(path, b"path\xff\0");
        }

        #[test]
        fn result_message_keeps_zero_as_success_and_errno_as_failure() {
            let success = FileStream(9).encode_result(None);
            let (stream, result) = decode_file_result(&success).unwrap();
            assert_eq!(stream, 9);
            assert!(result.is_ok());

            let error = io::Error::from(rustix::io::Errno::IO);
            let failure = FileStream(9).encode_result(Some(&error));
            let (stream, result) = decode_file_result(&failure).unwrap();
            assert_eq!(stream, 9);
            assert_eq!(
                result
                    .unwrap_err()
                    .raw_os_error(),
                error.raw_os_error()
            );
            assert!(decode_file_result(&failure[..failure.len() - 1]).is_none());
        }
    }
}
