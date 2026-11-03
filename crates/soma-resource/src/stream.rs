use std::any::Any;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::{BufMut, BytesMut};
use rustix::termios::{Termios, Winsize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::io as poll_io;

/// Whether synchronous terminal operations leave the descriptor blocking or nonblocking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockingMode {
    /// System calls may wait for progress.
    Blocking,
    /// System calls return `WouldBlock` instead of waiting.
    Nonblocking,
}

/// A stream owned by a resource table entry and borrowed by its I/O loop for one poll.
///
/// Implementations translate OS-specific terminal conditions into standard IO results.
/// `Any` permits a synchronous detach to recover the original concrete stream.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + Any {
    /// Borrows the descriptor for synchronous controls, if this stream has one.
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }

    /// Reads the terminal's cell and pixel dimensions.
    fn terminal_size(&self) -> io::Result<Winsize> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Sets `(columns, rows)` and cell pixels, retaining tmux's 16-bit truncation.
    fn set_terminal_size(&self, _cells: (u32, u32), _cell_pixels: (u32, u32)) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Checks pending kernel input, treating failed probes and EOF as no pending bytes.
    fn has_pending_data(&self) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads the terminal's foreground process group ID.
    fn foreground_process_group(&self) -> io::Result<u32> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads the terminal's session leader ID.
    fn session_leader(&self) -> io::Result<u32> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads terminal attributes without changing them.
    fn termios(&self) -> io::Result<Termios> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Applies terminal attributes now, preserving inherited input baud rates.
    fn apply_termios(&self, _settings: &Termios) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Discards output still queued in the terminal driver.
    fn discard_output(&self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Changes only the descriptor's `O_NONBLOCK` status, propagating fcntl failures.
    fn set_blocking_mode(&self, _mode: BlockingMode) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Makes one immediate write; short writes and `WouldBlock` remain visible to the caller.
    fn write_immediate(&self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Shuts down a socket's write direction without closing its read direction.
    fn shutdown_write(&self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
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
