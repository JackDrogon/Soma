use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::task::{Context, Poll, ready};

use rustix::fs::{self, OFlags};
use rustix::io as rustix_io;
use soma_resource_probe::witness::descriptor::Descriptor;
use tokio::io::unix::AsyncFd;
use tokio::io::{Interest, ReadBuf};

/// The shared descriptor registration used by stream and listener adapters.
#[derive(Debug)]
pub(crate) struct AsyncDescriptor {
    registration: AsyncFd<Descriptor<OwnedFd>>,
}

impl AsyncDescriptor {
    /// Sets nonblocking mode and registers ownership with the current role runtime.
    pub(super) fn new(fd: OwnedFd) -> io::Result<Self> {
        let flags = fs::fcntl_getfl(&fd)?;
        fs::fcntl_setfl(&fd, flags | OFlags::NONBLOCK)?;

        Self::register(fd, Interest::READABLE | Interest::WRITABLE)
    }

    /// Registers ownership with the current role runtime, leaving the descriptor's blocking mode to its owner.
    pub(crate) fn register(fd: OwnedFd, interest: Interest) -> io::Result<Self> {
        let descriptor = Descriptor::registered(fd);

        #[allow(unsafe_code, reason = "Tokio's only non-deprecated AsyncFd constructor is unsafe (I/O safety)")]
        // SAFETY: `Descriptor<OwnedFd>` owns the fd and `AsyncFd` owns it until drop.
        // `Descriptor::as_raw_fd` always returns that same owned fd.
        let registration =
            unsafe { AsyncFd::register_with_interest(descriptor, interest) }.map_err(io::Error::from)?;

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
        let wanted = buf.remaining();
        let read = ready!(self.poll_call(
            cx,
            Interest::READABLE,
            |fd| match rustix_io::read(fd, buf.initialize_unfilled()) {
                // A PTY master reports its slave's last close as EIO after the tail.
                Err(rustix_io::Errno::IO) if eio_is_eof => Ok(0),
                result => result.map_err(io::Error::from),
            },
            // A short read drained the descriptor, as Tokio's own streams assume. Keeping the readiness would let
            // the next poll read again without a reactor turn, so a busy stream could keep the role from ever
            // yielding to the reactor.
            |&read| read != 0 && read < wanted,
        ))?;
        buf.advance(read);
        Poll::Ready(Ok(()))
    }

    /// Writes once ready, retrying interruptions and false readiness.
    pub(super) fn poll_write(&self, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        // A short write filled the descriptor; the next write waits for a writability edge.
        self.poll_call(
            cx,
            Interest::WRITABLE,
            |fd| rustix_io::write(fd, bytes).map_err(io::Error::from),
            |&written| written < bytes.len(),
        )
    }

    /// Makes one nonblocking `call` once the descriptor is ready for `interest`, retrying interruptions and false
    /// readiness (`WouldBlock`).
    ///
    /// `drained` says whether a successful result proved the descriptor drained or filled; the next call then waits
    /// for a new readiness edge instead of spending a turn to learn about `EAGAIN`.
    pub(crate) fn poll_call<T>(
        &self,
        cx: &mut Context<'_>,
        interest: Interest,
        mut call: impl FnMut(BorrowedFd<'_>) -> io::Result<T>,
        drained: impl Fn(&T) -> bool,
    ) -> Poll<io::Result<T>> {
        loop {
            let mut ready = if interest.is_readable() {
                ready!(
                    self.registration
                        .poll_read_ready(cx)
                )?
            } else {
                ready!(
                    self.registration
                        .poll_write_ready(cx)
                )?
            };
            match ready.try_io(|registration| {
                call(
                    registration
                        .get_ref()
                        .as_fd(),
                )
            }) {
                Ok(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {}
                Ok(Ok(value)) => {
                    if drained(&value) {
                        ready.clear_ready();
                    }
                    return Poll::Ready(Ok(value));
                }
                Ok(Err(error)) => return Poll::Ready(Err(error)),
                // `try_io` cleared readiness; the next poll arms the waker.
                Err(_would_block) => {}
            }
        }
    }
}
