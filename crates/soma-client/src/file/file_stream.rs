use std::{fmt, io};

use rustix::io as rustix_io;
use soma_tmux_ipc::message;
use soma_tmux_transport::peer_sender::PeerSender;

/// A peer's stream identity, distinct from the descriptor carried by an open message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct FileStream(i32);

impl From<i32> for FileStream {
    fn from(stream: i32) -> Self {
        Self(stream)
    }
}

impl fmt::Display for FileStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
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

    /// Returns the wire errno, substituting EIO only for errors
    /// without an OS code. Success remains wire errno zero.
    pub(super) fn error_number(error: Option<&io::Error>) -> i32 {
        error.map_or(0, |error| {
            error
                .raw_os_error()
                .unwrap_or(rustix_io::Errno::IO.raw_os_error())
        })
    }

    /// Splits raw read data into MSG_READ frames within the imsg payload limit,
    /// retaining stream identity on every frame. An absent peer is silent and
    /// send failures do not replace the stream's recorded I/O result.
    pub(super) fn send_read(self, peer: Option<&PeerSender>, bytes: &[u8]) {
        // Each MSG_READ must fit in one imsg, including its stream identity.
        for chunk in bytes.chunks(message::file::MAX_DATA_LEN) {
            soma_log::log_debug!("read {} from file {self}", chunk.len());
            let message = message::file::ReadData {
                stream: self.0,
                data: chunk,
            }
            .encode();
            if let Some(peer) = peer {
                let _ = peer.send(&message, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod wire {
        use std::io::{self, Read};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use soma_test_harness::local_runtime::run_local;
        use soma_tmux_ipc::frame::WIRE_HEADER_LEN;
        use soma_tmux_ipc::message;
        use soma_tmux_ipc::message_type::MessageType;

        use super::super::FileStream;
        use crate::client::Client;
        use crate::client_view::ClientView;
        use crate::test_fixtures::ClientFixture;

        /// Read data at the wire limit keeps the stream and every raw byte across two frames.
        #[test]
        fn read_data_frames_split_at_the_data_limit() {
            use soma_test_harness::local_runtime as time;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let client = transport.connect(clients, socket.into());
                let sender = ClientView::new(clients, client)
                    .read(Client::peer_sender)
                    .unwrap();
                assert_eq!(message::file::MAX_DATA_LEN, 16_364);
                let mut bytes = vec![0xff; 16_365];
                bytes[0] = 0;
                bytes[16_364] = 0x7f;

                // When
                FileStream::new(23).send_read(Some(&sender), &bytes);
                time::timeout(Duration::from_secs(2), transport.flush_outbound(sender.id()))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let mut first = 23_i32
                    .to_ne_bytes()
                    .to_vec();
                first.extend_from_slice(&bytes[..16_364]);
                let last = [
                    23_i32
                        .to_ne_bytes()
                        .as_slice(),
                    &[0x7f],
                ]
                .concat();
                for expected in [first, last] {
                    let mut header = [0; WIRE_HEADER_LEN];
                    peer.read_exact(&mut header)
                        .unwrap();
                    let kind = u32::from_ne_bytes(
                        header[..4]
                            .try_into()
                            .unwrap(),
                    );
                    let length = u32::from_ne_bytes(
                        header[4..8]
                            .try_into()
                            .unwrap(),
                    ) as usize;
                    assert_eq!(kind, u32::from(MessageType::MSG_READ));
                    assert_eq!(length, WIRE_HEADER_LEN + expected.len());
                    let mut payload = vec![0; length - WIRE_HEADER_LEN];
                    peer.read_exact(&mut payload)
                        .unwrap();
                    assert_eq!(payload, expected);
                }
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::WouldBlock
                );
            })
            .unwrap();
        }

        /// Given protocol failures, when sent, then the peer receives the original errno integer.
        #[test]
        fn protocol_failures_keep_their_errno_numbers() {
            use rustix::io as rustix_io;
            // Given / When / Then
            for error in [
                rustix_io::Errno::INTR,
                rustix_io::Errno::BADF,
                rustix_io::Errno::TOOBIG,
                rustix_io::Errno::INVAL,
                rustix_io::Errno::IO,
            ] {
                let error = io::Error::from(error);
                let number = error
                    .raw_os_error()
                    .unwrap();
                let message = message::file::ReadDone {
                    stream: 23,
                    error: FileStream::error_number(Some(&error)),
                }
                .encode();
                let expected = [23_i32.to_ne_bytes(), number.to_ne_bytes()].concat();
                assert_eq!(message.payload(), expected, "wire error {error:?}");
            }
        }

        /// Given stream IDs at the signed integer boundaries, when results are encoded, then native bytes are preserved.
        #[test]
        fn result_frames_preserve_the_entire_stream_id() {
            use rustix::io as rustix_io;
            // Given / When / Then
            for stream in [i32::MIN, -1, 0, 1, i32::MAX] {
                for number in [0i32, rustix_io::Errno::IO.raw_os_error()] {
                    let error = (number != 0).then(|| io::Error::from_raw_os_error(number));
                    let message = message::file::ReadDone {
                        stream,
                        error: FileStream::error_number(error.as_ref()),
                    }
                    .encode();
                    let mut expected = stream
                        .to_ne_bytes()
                        .to_vec();
                    expected.extend_from_slice(&number.to_ne_bytes());
                    assert_eq!(message.payload(), expected);
                }
            }
        }

        /// Errors without an OS code use the file protocol's EIO fallback.
        #[test]
        fn errors_without_os_codes_use_eio() {
            use rustix::io as rustix_io;
            let error = io::Error::other("x");
            assert_eq!(FileStream::error_number(Some(&error)), rustix_io::Errno::IO.raw_os_error());
        }
    }
}
