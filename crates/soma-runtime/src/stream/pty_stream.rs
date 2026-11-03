use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use rustix::termios;
use soma_resource::stream::Stream;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::stream::async_descriptor::AsyncDescriptor;
use crate::terminal;

/// A PTY master adapted to Tokio's byte-stream traits, treating slave-close EIO as EOF.
///
/// A PTY has no write half-close, so shutdown is a no-op. Dropping the stream
/// closes its owned descriptor and reactor registration.
#[derive(Debug)]
pub struct PtyStream {
    descriptor: AsyncDescriptor,
}

impl PtyStream {
    /// Takes ownership of a PTY master, sets nonblocking mode, and registers it with Tokio.
    ///
    /// Call this inside the role's Tokio runtime with its I/O driver enabled.
    ///
    /// # Errors
    ///
    /// Returns errors from setting nonblocking mode or registering the descriptor.
    /// The descriptor is closed on failure.
    ///
    /// # Panics
    ///
    /// Panics if no Tokio I/O runtime is entered.
    pub fn new(fd: OwnedFd) -> io::Result<Self> {
        Ok(Self {
            descriptor: AsyncDescriptor::new(fd)?,
        })
    }
}

impl AsyncRead for PtyStream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.descriptor
            .poll_read(cx, buf, /* eio_is_eof */ true)
    }
}

impl AsyncWrite for PtyStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.descriptor
            .poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl Stream for PtyStream {
    fn set_terminal_size(&self, cells: (u32, u32), cell_pixels: (u32, u32)) -> io::Result<()> {
        terminal::set_terminal_size(
            self.descriptor
                .fd(),
            cells,
            cell_pixels,
        )
    }

    fn has_pending_data(&self) -> io::Result<bool> {
        Ok(terminal::has_pending_data(
            self.descriptor
                .fd(),
        ))
    }

    fn foreground_process_group(&self) -> io::Result<u32> {
        Ok(termios::tcgetpgrp(
            self.descriptor
                .fd(),
        )?
        .as_raw_pid() as u32)
    }

    fn session_leader(&self) -> io::Result<u32> {
        Ok(termios::tcgetsid(
            self.descriptor
                .fd(),
        )?
        .as_raw_pid() as u32)
    }

    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(
            self.descriptor
                .fd(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
    use std::{env, thread};

    use soma_test_harness::{child_test, local_runtime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time;

    use super::*;
    use crate::test_fixtures;

    const PTY_CHILD_ENV: &str = "SOMA_PTY_STREAM_CHILD";
    const PTY_CHILD_TEST: &str = "stream::pty_stream::tests::pty_io_child";

    /// Keeps the controlling-terminal owner alive until the queries finish, including on assertion failure.
    struct Foreground(Child);

    impl Drop for Foreground {
        fn drop(&mut self) {
            let _ = self
                .0
                .kill();
            let _ = self
                .0
                .wait();
        }
    }

    #[test]
    fn terminal_controls_use_the_owned_master() -> io::Result<()> {
        const CHILD_ENV: &str = "SOMA_PTY_CONTROLS_CHILD";
        if env::var_os(CHILD_ENV).is_none() {
            child_test::run_isolated_child(
                CHILD_ENV,
                "stream::pty_stream::tests::terminal_controls_use_the_owned_master",
            );
            return Ok(());
        }

        local_runtime::run_local(|| async {
            let (master, slave) = test_fixtures::open_pty()?;
            let stream = PtyStream::new(master)?;

            stream.set_terminal_size((65537, 65538), (65537, 32769))?;
            let size = termios::tcgetwinsize(&slave)?;

            assert_eq!((size.ws_col, size.ws_row, size.ws_xpixel, size.ws_ypixel), (1, 2, 1, 2));
            assert!(!stream.has_pending_data()?);
            assert!(
                stream
                    .foreground_process_group()
                    .is_err()
            );
            assert!(
                stream
                    .session_leader()
                    .is_err()
            );

            let child = Command::new("/usr/bin/setsid")
                .args(["--ctty", "/bin/cat", "-u"])
                .stdin(Stdio::from(slave.try_clone()?))
                .stdout(Stdio::from(slave.try_clone()?))
                .stderr(Stdio::from(slave))
                .spawn()?;
            let foreground = Foreground(child);
            let expected = foreground
                .0
                .id();
            let deadline = Instant::now() + Duration::from_secs(2);

            while stream
                .foreground_process_group()
                .ok()
                != Some(expected)
            {
                assert!(Instant::now() < deadline, "child did not acquire its controlling terminal");
                thread::yield_now();
            }

            assert_eq!(stream.foreground_process_group()?, expected);
            assert_eq!(stream.session_leader()?, expected);
            Ok(())
        })?
    }

    #[test]
    fn reads_tail_before_eof_in_a_private_sandbox() {
        child_test::run_isolated_child(PTY_CHILD_ENV, PTY_CHILD_TEST);
    }

    #[test]
    fn pty_io_child() -> io::Result<()> {
        if env::var_os(PTY_CHILD_ENV).is_none() {
            return Ok(());
        }

        local_runtime::run_local(|| async {
            time::timeout(Duration::from_secs(2), async {
                let (master, slave) = test_fixtures::open_pty()?;
                let original = master.as_raw_fd();
                let mut stream = PtyStream::new(master)?;
                assert_eq!(
                    stream
                        .fd()
                        .expect("PTY stream has an fd")
                        .as_raw_fd(),
                    original
                );
                let mut slave = File::from(slave);
                slave.write_all(b"first")?;

                assert!(stream.has_pending_data()?);
                let mut first = [0; 5];
                stream
                    .read_exact(&mut first)
                    .await?;
                assert_eq!(&first, b"first");

                // Neither flush nor shutdown releases a PTY or its read direction.
                stream
                    .flush()
                    .await?;
                stream
                    .shutdown()
                    .await?;
                slave.write_all(b"tail")?;
                drop(slave);
                let mut tail = [0; 4];
                stream
                    .read_exact(&mut tail)
                    .await?;
                assert_eq!(&tail, b"tail");
                assert_eq!(
                    stream
                        .read(&mut tail)
                        .await?,
                    0,
                    "slave-close EIO must become EOF"
                );
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }
}
