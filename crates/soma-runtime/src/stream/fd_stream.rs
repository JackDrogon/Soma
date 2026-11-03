use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use rustix::io::Errno;
use rustix::net::{self, Shutdown};
use soma_resource::stream::Stream;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::stream::async_descriptor::AsyncDescriptor;
use crate::terminal;

/// A nonblocking descriptor adapted to Tokio's byte-stream traits.
///
/// Shutdown closes a socket's write half; pipes have no write half to shut down.
/// Dropping the stream closes its owned descriptor and reactor registration.
#[derive(Debug)]
pub struct FdStream {
    descriptor: AsyncDescriptor,
}

impl FdStream {
    /// Takes ownership of `fd`, sets nonblocking mode, and registers it with Tokio.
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
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::{self, Read, Write};
    /// use std::os::unix::net::UnixStream;
    /// use std::time::Duration;
    ///
    /// use soma_runtime::runtime_startup;
    /// use soma_runtime::stream::fd_stream::FdStream;
    /// use tokio::io::{AsyncReadExt, AsyncWriteExt};
    ///
    /// let runtime = runtime_startup::build_current_thread()?;
    /// let (socket, mut peer) = UnixStream::pair()?;
    /// peer.set_read_timeout(Some(Duration::from_secs(1)))?;
    /// runtime.block_on(async {
    ///     let mut stream = FdStream::new(socket.into())?;
    ///     stream
    ///         .write_all(b"ping")
    ///         .await?;
    ///     let mut bytes = [0; 4];
    ///     peer.read_exact(&mut bytes)?;
    ///     assert_eq!(&bytes, b"ping");
    ///     peer.write_all(b"pong")?;
    ///     stream
    ///         .read_exact(&mut bytes)
    ///         .await?;
    ///     assert_eq!(&bytes, b"pong");
    ///     Ok::<(), io::Error>(())
    /// })?;
    /// # Ok::<(), io::Error>(())
    /// ```
    pub fn new(fd: OwnedFd) -> io::Result<Self> {
        Ok(Self {
            descriptor: AsyncDescriptor::new(fd)?,
        })
    }
}

impl AsyncRead for FdStream {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.descriptor
            .poll_read(cx, buf, /* eio_is_eof */ false)
    }
}

impl AsyncWrite for FdStream {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.descriptor
            .poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.shutdown_write() {
            Ok(()) => Poll::Ready(Ok(())),
            Err(error) if error.raw_os_error() == Some(Errno::NOTSOCK.raw_os_error()) => Poll::Ready(Ok(())),
            Err(error) => Poll::Ready(Err(error)),
        }
    }
}

impl Stream for FdStream {
    fn has_pending_data(&self) -> io::Result<bool> {
        Ok(terminal::has_pending_data(
            self.descriptor
                .fd(),
        ))
    }

    fn shutdown_write(&self) -> io::Result<()> {
        net::shutdown(
            self.descriptor
                .fd(),
            Shutdown::Write,
        )
        .map_err(io::Error::from)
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
    use std::future;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use rustix::fs::{self, OFlags};
    use rustix::{io as rustix_io, pipe};
    use soma_test_harness::local_runtime;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time;

    use super::*;

    const TEST_TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn immediate_half_close_preserves_reads_and_pending_input() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let (socket, mut peer) = UnixStream::pair()?;
            peer.set_read_timeout(Some(TEST_TIMEOUT))?;
            let mut stream = FdStream::new(socket.into())?;
            assert!(!stream.has_pending_data()?);

            stream.shutdown_write()?;
            let mut bytes = [0; 5];
            assert_eq!(peer.read(&mut bytes)?, 0);

            peer.write_all(b"after")?;

            assert!(stream.has_pending_data()?);
            time::timeout(TEST_TIMEOUT, stream.read_exact(&mut bytes)).await??;

            assert_eq!(&bytes, b"after");
            assert!(!stream.has_pending_data()?);
            Ok(())
        })?
    }

    #[test]
    fn immediate_half_close_keeps_the_error_for_a_pipe() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let (_reader, writer) = pipe::pipe()?;
            let stream = FdStream::new(writer)?;

            let error = stream
                .shutdown_write()
                .unwrap_err();

            assert_eq!(error.raw_os_error(), Some(Errno::NOTSOCK.raw_os_error()));
            Ok(())
        })?
    }

    #[test]
    fn reads_writes_and_observes_peer_eof() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (socket, mut peer) = UnixStream::pair()?;
                peer.set_read_timeout(Some(TEST_TIMEOUT))?;
                let mut stream = FdStream::new(socket.into())?;
                peer.write_all(b"input")?;
                let mut bytes = [0; 5];
                stream
                    .read_exact(&mut bytes)
                    .await?;
                assert_eq!(&bytes, b"input");

                stream
                    .write_all(b"reply")
                    .await?;
                stream
                    .flush()
                    .await?;
                peer.read_exact(&mut bytes)?;
                assert_eq!(&bytes, b"reply");
                drop(peer);
                assert_eq!(
                    stream
                        .read(&mut bytes)
                        .await?,
                    0
                );
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }

    #[test]
    fn shutdown_write_preserves_reads() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (socket, mut peer) = UnixStream::pair()?;
                peer.set_read_timeout(Some(TEST_TIMEOUT))?;
                let mut stream = FdStream::new(socket.into())?;
                stream
                    .shutdown()
                    .await?;
                let mut bytes = [0; 5];
                assert_eq!(peer.read(&mut bytes)?, 0, "shutdown must send write EOF");

                peer.write_all(b"after")?;
                stream
                    .read_exact(&mut bytes)
                    .await?;
                assert_eq!(&bytes, b"after", "shutdown must leave the read half open");
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }

    #[test]
    fn new_sets_nonblocking_and_borrows_the_owned_fd() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let (socket, _peer) = UnixStream::pair()?;
            let fd = OwnedFd::from(socket);
            let original = fd.as_raw_fd();
            let flags = fs::fcntl_getfl(&fd)?;
            assert!(!flags.contains(OFlags::NONBLOCK));

            let stream = FdStream::new(fd)?;
            let borrowed = stream
                .fd()
                .expect("descriptor-backed stream has an fd");
            assert_eq!(borrowed.as_raw_fd(), original);
            assert_eq!(fs::fcntl_getfl(borrowed)?, flags | OFlags::NONBLOCK);
            Ok(())
        })?
    }

    #[test]
    fn dropping_stream_closes_its_descriptor() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let (socket, mut peer) = UnixStream::pair()?;
            peer.set_nonblocking(true)?;
            let stream = FdStream::new(socket.into())?;
            let mut byte = [0; 1];
            // While the stream lives the peer has nothing to read, so the EOF below can only come from the drop.
            assert_eq!(
                peer.read(&mut byte)
                    .map_err(|error| error.kind()),
                Err(io::ErrorKind::WouldBlock),
                "a live stream keeps its fd open"
            );
            drop(stream);

            assert_eq!(peer.read(&mut byte)?, 0, "dropping the stream must close its fd");
            Ok(())
        })?
    }

    #[test]
    fn empty_io_completes_and_reads_rearm_after_would_block() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (socket, mut peer) = UnixStream::pair()?;
                let mut stream = FdStream::new(socket.into())?;
                assert_eq!(
                    stream
                        .read(&mut [])
                        .await?,
                    0
                );
                assert_eq!(
                    stream
                        .write(&[])
                        .await?,
                    0
                );

                let mut bytes = [0; 5];
                for payload in [b"first", b"again"] {
                    future::poll_fn(|cx| {
                        let mut buf = ReadBuf::new(&mut bytes);
                        assert!(
                            Pin::new(&mut stream)
                                .poll_read(cx, &mut buf)
                                .is_pending()
                        );
                        Poll::Ready(())
                    })
                    .await;
                    peer.write_all(payload)?;
                    stream
                        .read_exact(&mut bytes)
                        .await?;
                    assert_eq!(&bytes, payload);
                }
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }

    #[test]
    fn short_read_waits_for_the_reactor_before_reading_again() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (socket, mut peer) = UnixStream::pair()?;
                let mut stream = FdStream::new(socket.into())?;
                peer.write_all(b"ab")?;
                let mut wide = [0; 8];
                assert_eq!(
                    stream
                        .read(&mut wide)
                        .await?,
                    2
                );

                // Step 1: the short read drained the socket, so new data must not be read in the same task poll;
                // otherwise a stream that is always ready never lets the role return to the reactor.
                peer.write_all(b"cd")?;
                future::poll_fn(|cx| {
                    let mut wide = [0; 8];
                    let mut buf = ReadBuf::new(&mut wide);
                    assert!(
                        Pin::new(&mut stream)
                            .poll_read(cx, &mut buf)
                            .is_pending(),
                        "a short read kept its readiness"
                    );
                    Poll::Ready(())
                })
                .await;

                // Step 2: the reactor's next edge still delivers the data.
                let mut bytes = [0; 2];
                stream
                    .read_exact(&mut bytes)
                    .await?;
                assert_eq!(&bytes, b"cd");
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }

    #[test]
    fn pipe_shutdown_succeeds_without_closing_the_writer() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (reader, writer) = pipe::pipe()?;
                let flags = fs::fcntl_getfl(&reader)?;
                fs::fcntl_setfl(&reader, flags | OFlags::NONBLOCK)?;
                let mut stream = FdStream::new(writer)?;
                stream
                    .shutdown()
                    .await?;
                stream
                    .write_all(b"pipe")
                    .await?;

                let mut bytes = [0; 4];
                assert_eq!(rustix_io::read(&reader, &mut bytes)?, 4);
                assert_eq!(&bytes, b"pipe");
                drop(stream);
                assert_eq!(rustix_io::read(&reader, &mut bytes)?, 0);
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }
}
