use std::any::Any;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::{BufMut, BytesMut};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::io as poll_io;

/// A stream owned by a resource table entry and borrowed by its I/O loop for one poll.
///
/// Implementations translate OS-specific terminal conditions into standard IO results.
/// `Any` permits a synchronous detach to recover the original concrete stream.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + Any {
    /// Borrows the descriptor for synchronous controls, if this stream has one.
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }

    /// Appends at most `limit` bytes to `buf`, taking ownership of any descriptor passed with them.
    ///
    /// Only streams that carry descriptors override this; the default is an ordinary read.
    fn poll_read_fds(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut BytesMut,
        limit: usize,
        fds: &mut Vec<OwnedFd>,
    ) -> Poll<io::Result<usize>> {
        let _ = fds;
        poll_io::poll_read_buf(self, cx, &mut buf.limit(limit))
    }

    /// Writes a prefix of `bytes`, passing `fd` with their first byte.
    ///
    /// Only streams that carry descriptors override this; the default never receives one.
    fn poll_write_fd(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
        fd: Option<BorrowedFd<'_>>,
    ) -> Poll<io::Result<usize>> {
        debug_assert!(fd.is_none(), "only descriptor-carrying streams queue descriptors");
        self.poll_write(cx, bytes)
    }
}
