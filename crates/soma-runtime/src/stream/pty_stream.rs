use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use soma_resource::stream::Stream;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::stream::async_descriptor::AsyncDescriptor;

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
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(
            self.descriptor
                .fd(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs::File;
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::time::Duration;

    use soma_test_harness::{child_test, local_runtime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time;

    use super::*;
    use crate::test_fixtures;

    const PTY_CHILD_ENV: &str = "SOMA_PTY_STREAM_CHILD";
    const PTY_CHILD_TEST: &str = "stream::pty_stream::tests::pty_io_child";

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
