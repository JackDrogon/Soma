use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::task::{Context, Poll, ready};

use rustix::fs::{self, OFlags};
use rustix::io as rustix_io;
use tokio::io::unix::AsyncFd;
use tokio::io::{Interest, ReadBuf};

use crate::witness::descriptor::Descriptor;

/// The shared nonblocking descriptor registration used by the stream adapters.
#[derive(Debug)]
pub(super) struct AsyncDescriptor {
    registration: AsyncFd<Descriptor<OwnedFd>>,
}

impl AsyncDescriptor {
    /// Sets nonblocking mode and registers ownership with the current role runtime.
    pub(super) fn new(fd: OwnedFd) -> io::Result<Self> {
        let flags = fs::fcntl_getfl(&fd)?;
        fs::fcntl_setfl(&fd, flags | OFlags::NONBLOCK)?;

        let descriptor = Descriptor::registered(fd);
        #[allow(unsafe_code, reason = "Tokio's only non-deprecated AsyncFd constructor is unsafe (I/O safety)")]
        // SAFETY: `Descriptor<OwnedFd>` owns the fd and `AsyncFd` owns it until drop.
        // `Descriptor::as_raw_fd` always returns that same owned fd.
        let registration =
            unsafe { AsyncFd::register_with_interest(descriptor, Interest::READABLE | Interest::WRITABLE) }
                .map_err(io::Error::from)?;
        Ok(Self {
            registration,
        })
    }

    /// Borrows the descriptor without extending the registration's lifetime.
    pub(super) fn fd(&self) -> BorrowedFd<'_> {
        self.registration
            .get_ref()
            .as_fd()
    }

    /// Reads once ready, retrying interruptions and false readiness without filling on errors.
    pub(super) fn poll_read(
        &self,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
        eio_is_eof: bool,
    ) -> Poll<io::Result<()>> {
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        loop {
            let mut ready = ready!(
                self.registration
                    .poll_read_ready(cx)
            )?;
            let wanted = buf.remaining();
            match ready.try_io(|registration| {
                rustix_io::read(registration.get_ref(), buf.initialize_unfilled()).map_err(io::Error::from)
            }) {
                Ok(Ok(read)) => {
                    buf.advance(read);
                    // A short read drained the descriptor, as Tokio's own streams assume. Keeping the
                    // readiness would let the next poll read again without a reactor turn, so a busy
                    // stream could keep the role from ever yielding to the reactor.
                    if read != 0 && read < wanted {
                        ready.clear_ready();
                    }
                    return Poll::Ready(Ok(()));
                }
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                // A PTY master reports its slave's last close as EIO after the tail.
                Ok(Err(error))
                    if eio_is_eof && error.raw_os_error() == Some(rustix_io::Errno::IO.raw_os_error()) =>
                {
                    return Poll::Ready(Ok(()));
                }
                Ok(Err(error)) => return Poll::Ready(Err(error)),
                // `try_io` cleared readiness; the next poll arms the waker.
                Err(_would_block) => continue,
            }
        }
    }

    /// Writes once ready, retrying interruptions and false readiness.
    pub(super) fn poll_write(&self, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        loop {
            let mut ready = ready!(
                self.registration
                    .poll_write_ready(cx)
            )?;
            match ready
                .try_io(|registration| rustix_io::write(registration.get_ref(), bytes).map_err(io::Error::from))
            {
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                Ok(result) => {
                    // A short write filled the descriptor; the next write waits for a writability edge.
                    if matches!(result, Ok(written) if written < bytes.len()) {
                        ready.clear_ready();
                    }
                    return Poll::Ready(result);
                }
                Err(_would_block) => continue,
            }
        }
    }
}
