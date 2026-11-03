use std::io;
use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::BytesMut;
use rustix::io::Errno;
use rustix::net::{
    self, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, Shutdown,
};
use soma_resource::stream::Stream;
use tokio::io::{AsyncRead, AsyncWrite, Interest, ReadBuf};

use crate::stream::async_descriptor::AsyncDescriptor;

/// A connected Unix socket whose reads and writes carry `SCM_RIGHTS` descriptors (upstream: an imsgbuf's fd).
///
/// Each read keeps at most one passed descriptor, and a queued descriptor travels with the first byte of the write
/// that carries it. Dropping the socket closes it and its reactor registration.
#[derive(Debug)]
pub struct PeerSocket {
    descriptor: AsyncDescriptor,
}

impl PeerSocket {
    /// Takes ownership of a connected nonblocking Unix socket and registers it with Tokio without changing flags.
    ///
    /// The caller must supply a nonblocking socket and call this inside the role's Tokio runtime with I/O enabled.
    ///
    /// # Errors
    ///
    /// Returns errors from registering the descriptor.
    /// The descriptor is closed on failure.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::{self, Read, Write};
    /// use std::os::unix::net::UnixStream;
    ///
    /// use soma_runtime::runtime_startup;
    /// use soma_runtime::stream::peer_socket::PeerSocket;
    /// use tokio::io::{AsyncReadExt, AsyncWriteExt};
    ///
    /// let runtime = runtime_startup::build_current_thread()?;
    /// let (socket, mut peer) = UnixStream::pair()?;
    /// socket.set_nonblocking(/* nonblocking */ true)?;
    /// runtime.block_on(async {
    ///     let mut socket = PeerSocket::new(socket.into())?;
    ///     socket
    ///         .write_all(b"ping")
    ///         .await?;
    ///     let mut bytes = [0; 4];
    ///     peer.read_exact(&mut bytes)?;
    ///     assert_eq!(&bytes, b"ping");
    ///     peer.write_all(b"pong")?;
    ///     socket
    ///         .read_exact(&mut bytes)
    ///         .await?;
    ///     assert_eq!(&bytes, b"pong");
    ///     Ok::<(), io::Error>(())
    /// })?;
    /// # Ok::<(), io::Error>(())
    /// ```
    pub fn new(fd: OwnedFd) -> io::Result<Self> {
        Ok(Self {
            descriptor: AsyncDescriptor::register(fd, Interest::READABLE | Interest::WRITABLE)?,
        })
    }
}

impl PeerSocket {
    /// One `recvmsg` of at most `limit` bytes appended to `buf` (upstream `msgbuf_read`), keeping at most one passed
    /// descriptor in `fds`.
    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        buf: &mut BytesMut,
        limit: usize,
        fds: &mut Vec<OwnedFd>,
    ) -> Poll<io::Result<usize>> {
        let len = buf.len();
        // recvmsg needs initialized storage; the zeroed tail is truncated back to what arrived.
        buf.resize(len + limit, 0);
        let received = self
            .descriptor
            .poll_call(
                cx,
                Interest::READABLE,
                |socket| Self::recvmsg(socket, &mut buf[len..]),
                // A read that passed a descriptor ends at the message that carried it, and a full or truncated read
                // may have more behind it; only a short plain read proves the socket drained.
                |received| {
                    received.bytes != 0
                        && received.bytes < limit
                        && received
                            .fd
                            .is_none()
                        && !received.truncated
                },
            );
        let bytes = match received {
            Poll::Ready(Ok(Received {
                bytes,
                fd,
                ..
            })) => {
                fds.extend(fd);
                Poll::Ready(Ok(bytes))
            }
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Pending => Poll::Pending,
        };
        let kept = match bytes {
            Poll::Ready(Ok(bytes)) => bytes,
            _ => 0,
        };
        buf.truncate(len + kept);
        bytes
    }

    /// One `sendmsg` of `bytes` (upstream `msgbuf_write`), passing `fd` with the first byte; the caller keeps `fd`.
    fn poll_send(
        &self,
        cx: &mut Context<'_>,
        bytes: &[u8],
        fd: Option<BorrowedFd<'_>>,
    ) -> Poll<io::Result<usize>> {
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        self.descriptor
            .poll_call(
                cx,
                Interest::WRITABLE,
                |socket| Self::sendmsg(socket, bytes, fd),
                |&written| written < bytes.len(),
            )
    }

    /// The control buffer has room for one descriptor, as upstream's; anything beyond the first is closed.
    fn recvmsg(socket: BorrowedFd<'_>, buf: &mut [u8]) -> io::Result<Received> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = RecvAncillaryBuffer::new(&mut space);
        let received = net::recvmsg(socket, &mut [IoSliceMut::new(buf)], &mut ancillary, RecvFlags::empty())
            .map_err(Self::retryable)?;
        let mut fd = None;
        for message in ancillary.drain() {
            // Alignment padding can fit a second descriptor in the buffer; dropping the iterator closes it.
            if let RecvAncillaryMessage::ScmRights(mut rights) = message
                && fd.is_none()
            {
                fd = rights.next();
            }
        }
        Ok(Received {
            bytes: received.bytes,
            fd,
            truncated: received
                .flags
                .contains(ReturnFlags::CTRUNC),
        })
    }

    fn sendmsg(socket: BorrowedFd<'_>, bytes: &[u8], fd: Option<BorrowedFd<'_>>) -> io::Result<usize> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = SendAncillaryBuffer::new(&mut space);
        let fds = fd.map(|fd| [fd]);
        if let Some(fds) = &fds
            && !ancillary.push(SendAncillaryMessage::ScmRights(fds))
        {
            return Err(io::Error::other("SCM_RIGHTS control buffer rejected descriptor"));
        }
        net::sendmsg(socket, &[IoSlice::new(bytes)], &mut ancillary, SendFlags::empty()).map_err(Self::retryable)
    }

    /// ENOBUFS means the kernel is short of socket buffers, not that the call failed: retry on the next edge.
    fn retryable(error: Errno) -> io::Error {
        if error == Errno::NOBUFS {
            io::ErrorKind::WouldBlock.into()
        } else {
            error.into()
        }
    }
}

/// What one `recvmsg` brought.
struct Received {
    bytes: usize,
    fd: Option<OwnedFd>,
    /// The kernel cut the control data short, so the read proves nothing about what is still queued.
    truncated: bool,
}

impl AsyncRead for PeerSocket {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.descriptor
            .poll_read(cx, buf, /* eio_is_eof */ false)
    }
}

impl AsyncWrite for PeerSocket {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.poll_send(cx, bytes, None)
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(self.shutdown_write())
    }
}

impl Stream for PeerSocket {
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

    fn poll_read_fds(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut BytesMut,
        limit: usize,
        fds: &mut Vec<OwnedFd>,
    ) -> Poll<io::Result<usize>> {
        self.poll_recv(cx, buf, limit, fds)
    }

    fn poll_write_fd(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
        fd: Option<BorrowedFd<'_>>,
    ) -> Poll<io::Result<usize>> {
        self.poll_send(cx, bytes, fd)
    }
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::io::{IoSliceMut, Read, Write};
    use std::mem::MaybeUninit;
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use rustix::fs::{self, OFlags};
    use rustix::io as rustix_io;
    use rustix::net::{
        RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer, SendAncillaryMessage,
        SendFlags, recvmsg, sendmsg,
    };
    use soma_test_harness::local_runtime;
    use tokio::time;

    use super::*;

    const TEST_TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn registration_preserves_the_sockets_status_flags() -> io::Result<()> {
        local_runtime::run_local(|| async {
            let (socket, _peer) = UnixStream::pair()?;
            socket.set_nonblocking(/* nonblocking */ true)?;
            let duplicate = rustix_io::dup(&socket)?;
            let before = fs::fcntl_getfl(&duplicate)?;
            assert!(before.contains(OFlags::NONBLOCK));

            let _socket = PeerSocket::new(socket.into())?;

            assert_eq!(fs::fcntl_getfl(&duplicate)?, before);
            Ok(())
        })?
    }

    #[test]
    fn immediate_half_close_leaves_the_read_direction_open() -> io::Result<()> {
        use tokio::io::AsyncReadExt;

        local_runtime::run_local(|| async {
            let (socket, mut peer) = UnixStream::pair()?;
            socket.set_nonblocking(/* nonblocking */ true)?;
            peer.set_read_timeout(Some(TEST_TIMEOUT))?;
            let mut socket = PeerSocket::new(socket.into())?;

            socket.shutdown_write()?;
            let mut bytes = [0; 5];
            assert_eq!(peer.read(&mut bytes)?, 0);

            peer.write_all(b"after")?;

            time::timeout(TEST_TIMEOUT, socket.read_exact(&mut bytes)).await??;

            assert_eq!(&bytes, b"after");
            Ok(())
        })?
    }

    /// Sends `bytes` with every descriptor in `fds` in one message.
    fn send_with(peer: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(2))];
        let mut ancillary = SendAncillaryBuffer::new(&mut space);
        assert!(ancillary.push(SendAncillaryMessage::ScmRights(fds)));
        let sent = sendmsg(peer, &[IoSlice::new(bytes)], &mut ancillary, SendFlags::empty()).unwrap();
        assert_eq!(sent, bytes.len());
    }

    #[test]
    fn a_read_keeps_one_passed_descriptor_and_stops_at_its_message() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (socket, peer) = UnixStream::pair()?;
                socket.set_nonblocking(/* nonblocking */ true)?;
                let mut socket = PeerSocket::new(socket.into())?;
                let (first, mut first_other) = UnixStream::pair()?;
                let (second, _second_other) = UnixStream::pair()?;
                send_with(&peer, b"head", &[first.as_fd(), second.as_fd()]);
                drop((first, second));
                (&peer).write_all(b"tail")?;

                let mut buf = BytesMut::new();
                let mut fds = Vec::new();
                let read = future::poll_fn(|cx| Pin::new(&mut socket).poll_read_fds(cx, &mut buf, 64, &mut fds))
                    .await?;
                assert_eq!(
                    (read, &buf[..]),
                    (4, &b"head"[..]),
                    "a read ends at the message that passed descriptors"
                );
                assert_eq!(fds.len(), 1, "only the first passed descriptor is kept");
                let mut kept = UnixStream::from(fds.remove(0));
                kept.write_all(b"x")?;
                let mut byte = [0];
                first_other.read_exact(&mut byte)?;

                let read = future::poll_fn(|cx| Pin::new(&mut socket).poll_read_fds(cx, &mut buf, 64, &mut fds))
                    .await?;
                assert_eq!((read, &buf[..]), (4, &b"headtail"[..]));
                assert!(fds.is_empty());
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }

    #[test]
    fn a_write_passes_its_descriptor_with_the_first_byte() -> io::Result<()> {
        local_runtime::run_local(|| async {
            time::timeout(TEST_TIMEOUT, async {
                let (socket, peer) = UnixStream::pair()?;
                socket.set_nonblocking(/* nonblocking */ true)?;
                let mut socket = PeerSocket::new(socket.into())?;
                let (passed, mut passed_other) = UnixStream::pair()?;
                let written = future::poll_fn(|cx| {
                    Pin::new(&mut socket).poll_write_fd(cx, b"frame", Some(passed.as_fd()))
                })
                .await?;
                assert_eq!(written, 5);
                drop(passed);

                let mut bytes = [0; 8];
                let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
                let mut ancillary = RecvAncillaryBuffer::new(&mut space);
                let received =
                    recvmsg(&peer, &mut [IoSliceMut::new(&mut bytes)], &mut ancillary, RecvFlags::empty())?;
                assert_eq!(&bytes[..received.bytes], b"frame");
                let mut fds = Vec::new();
                for message in ancillary.drain() {
                    if let RecvAncillaryMessage::ScmRights(rights) = message {
                        fds.extend(rights);
                    }
                }
                let mut received = UnixStream::from(
                    fds.pop()
                        .expect("the descriptor travelled with the bytes"),
                );
                received.write_all(b"y")?;
                let mut byte = [0];
                passed_other.read_exact(&mut byte)?;
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })?
    }
}
