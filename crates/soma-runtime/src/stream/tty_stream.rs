use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use soma_resource::stream::Stream;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::stream::async_descriptor::AsyncDescriptor;

/// A client's terminal, adapted to Tokio's byte-stream traits without taking over its blocking mode.
///
/// The terminal belongs to the client process too, and a descriptor's blocking mode is shared by everyone holding
/// it. tmux switches it to nonblocking only while the terminal is started (`tty_start_tty()`) and back when it stops
/// (`tty_stop_tty()`), so a client that never attaches, or detaches, leaves its terminal as it found it. This stream
/// therefore registers the descriptor as it is; the owner sets nonblocking mode before letting it be read or written.
#[derive(Debug)]
pub struct TtyStream {
    descriptor: AsyncDescriptor,
}

impl TtyStream {
    /// Takes ownership of a terminal descriptor and registers it with Tokio, leaving its blocking mode unchanged.
    ///
    /// # Errors
    ///
    /// Returns the registration error; the descriptor is closed on failure.
    ///
    /// # Panics
    ///
    /// Panics if no Tokio I/O runtime is entered.
    pub fn new(fd: OwnedFd) -> io::Result<Self> {
        Ok(Self {
            descriptor: AsyncDescriptor::register(fd)?,
        })
    }
}

impl AsyncRead for TtyStream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.descriptor
            .poll_read(cx, buf, /* eio_is_eof */ false)
    }
}

impl AsyncWrite for TtyStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.descriptor
            .poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    /// A terminal has no write half-close.
    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl Stream for TtyStream {
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        Some(
            self.descriptor
                .fd(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;
    use std::time::Duration;

    use rustix::fs::{self, OFlags};
    use rustix::io as rustix_io;
    use soma_test_harness::local_runtime;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time;

    use super::*;
    use crate::test_fixtures;

    /// Opening leaves a blocking terminal blocking; once its owner makes it nonblocking, it reads and writes.
    #[test]
    fn the_owner_decides_the_blocking_mode() -> io::Result<()> {
        local_runtime::run_local(|| async {
            // Given
            let (master, slave) = test_fixtures::open_pty()?;
            let flags = fs::fcntl_getfl(&slave)?;
            fs::fcntl_setfl(&slave, flags - OFlags::NONBLOCK)?;

            // When
            let mut stream = TtyStream::new(slave)?;

            // Then
            let fd = stream
                .fd()
                .expect("a terminal stream lends its descriptor");
            assert!(!fs::fcntl_getfl(fd)?.contains(OFlags::NONBLOCK), "opening changed the blocking mode");
            let flags = fs::fcntl_getfl(fd)?;
            fs::fcntl_setfl(fd, flags | OFlags::NONBLOCK)?;
            rustix_io::write(master.as_fd(), b"key\n")?;
            let mut bytes = [0; 4];
            time::timeout(Duration::from_secs(2), stream.read_exact(&mut bytes)).await??;
            assert_eq!(&bytes, b"key\n");
            time::timeout(Duration::from_secs(2), stream.write_all(b"out")).await??;
            Ok(())
        })?
    }
}
