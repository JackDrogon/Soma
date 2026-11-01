use std::io;
use std::os::fd::BorrowedFd;

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::read;
use soma_runtime::buffer::{Buffer, BufferLineEnding};

/// Drains complete LF-delimited lines until an empty exit line is found.
/// A partial tail remains buffered; raw non-UTF-8 bytes require no decoding.
/// Ports the buffered-line scan in `control_wait_exit()`, separate from descriptor polling.
fn received_exit_line(buffer: &mut Buffer) -> bool {
    while let Some(line) = buffer.take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF) {
        if line.is_empty() {
            return true;
        }
    }
    false
}

/// Waits after `%exit` for an empty input line or EOF, without taking ownership of `fd`.
/// Port of `control_wait_exit()`: buffered lines drain before polling; interrupted and
/// would-block reads retry, while other poll/read errors end the wait without closing the caller's fd.
pub fn control_wait_exit(fd: BorrowedFd<'_>) {
    let mut descriptors = [PollFd::new(&fd, PollFlags::IN)];
    let mut buffer = Buffer::new();
    let mut bytes = [0; 8192];
    loop {
        if received_exit_line(&mut buffer) {
            break;
        }

        match poll(&mut descriptors, None).map_err(io::Error::from) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
            Ok(_) => {}
        }

        match read(fd, &mut bytes).map_err(io::Error::from) {
            Ok(0) => break,
            Ok(n) => buffer.append(&bytes[..n]),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                continue;
            }
            Err(_) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Buffer, received_exit_line};

    mod exit_wait {
        use std::io::Write;
        use std::os::fd::AsFd;
        use std::os::unix::net::UnixStream;

        /// Given a partial raw line and peer EOF, when waiting exits, then the descriptor stays owned by its caller.
        #[test]
        fn eof_after_a_partial_non_utf8_line_returns_without_closing_the_descriptor() {
            use std::net::Shutdown;

            use rustix::io;
            // Given
            let (input, mut peer) = UnixStream::pair().unwrap();
            peer.write_all(b"partial-\xff")
                .unwrap();
            peer.shutdown(Shutdown::Write)
                .unwrap();
            // When
            super::super::control_wait_exit(input.as_fd());
            // Then
            assert!(io::fcntl_getfd(&input).is_ok());
        }

        /// Given a completed exit line, when waiting finishes, then the borrowed descriptor remains open.
        #[test]
        fn empty_line_keeps_the_callers_descriptor_open() {
            use std::io::Read;
            use std::time;
            // Given
            let (mut input, mut peer) = UnixStream::pair().unwrap();
            input
                .set_read_timeout(Some(time::Duration::from_secs(2)))
                .unwrap();
            peer.write_all(b"ignored-\xff\n\n")
                .unwrap();
            // When
            super::super::control_wait_exit(input.as_fd());
            // Then
            input
                .write_all(b"alive")
                .unwrap();
            let mut received = [0; 5];
            Read::read_exact(&mut peer, &mut received).unwrap();
            assert_eq!(&received, b"alive");
        }
    }

    #[test]
    fn wait_exit_lines_preserve_split_non_utf8_and_stop_on_empty_line() {
        let mut buffer = Buffer::new();
        buffer.append(b"\xffsplit");
        assert!(!received_exit_line(&mut buffer));
        assert_eq!(buffer.as_bytes(), b"\xffsplit");
        buffer.append(b"\nnext\n");
        assert!(!received_exit_line(&mut buffer));
        assert_eq!(
            buffer
                .as_bytes()
                .len(),
            0
        );
        buffer.append(b"\nremaining");
        assert!(received_exit_line(&mut buffer));
        assert_eq!(buffer.as_bytes(), b"remaining");
    }
}
