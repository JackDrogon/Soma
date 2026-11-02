use std::any::Any;
use std::os::fd::BorrowedFd;

use tokio::io::{AsyncRead, AsyncWrite};

/// A stream owned by a resource table entry and borrowed by its pump for one poll.
///
/// Implementations translate OS-specific terminal conditions into standard IO results.
/// `Any` permits a synchronous detach to recover the original concrete stream.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + Any {
    /// Borrows the descriptor for synchronous controls, if this stream has one.
    fn fd(&self) -> Option<BorrowedFd<'_>> {
        None
    }
}
