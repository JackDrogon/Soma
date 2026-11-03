use std::collections::VecDeque;
use std::os::fd::{AsFd, OwnedFd};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::{io, mem};

use bytes::BytesMut;

use crate::handle::CloseMode;
use crate::port::Read;
use crate::stream::Stream;

// One read takes at most this much, so a fast stream cannot fill the entry in a single turn.
pub(crate) const READ_QUANTUM: usize = 16 * 1024;

/// The single read wish survives cancellation until its completion is taken.
#[derive(Default)]
pub(crate) enum ReadState {
    /// No consumer has requested another read.
    #[default]
    Idle,
    /// The latest reader is waiting for one stream read.
    Wanted(Waker),
    /// The bytes already reside in the retained log.
    Done(Read),
}

/// A descriptor that arrived with one read, which a frame decoded from that read's bytes may claim.
pub(crate) struct Received {
    /// Absolute input positions `[start, end)` of the read that brought the descriptor.
    pub(crate) start: u64,
    pub(crate) end: u64,
    pub(crate) fd: OwnedFd,
}

/// Stream ownership and operation state, borrowed only within synchronous calls or one poll.
#[derive(Default)]
pub(crate) struct Entry {
    /// Removing the entry drops the stream in the same turn.
    pub(crate) stream: Option<Box<dyn Stream>>,
    /// Input retained until all consumers have advanced past it.
    pub(crate) log: BytesMut,
    /// Absolute position of the first retained byte.
    pub(crate) base: u64,
    /// Descriptors received with input, oldest first; see [`Received`].
    pub(crate) fds_in: VecDeque<Received>,
    /// Output not yet accepted by the stream.
    pub(crate) outbox: BytesMut,
    /// Descriptors queued with output, each at the absolute output position of the byte it travels with.
    pub(crate) fds_out: VecDeque<(u64, OwnedFd)>,
    /// Disabled writes leave output queued until the owner enables them again.
    pub(crate) writable: bool,
    /// Lifetime write progress lets each observer measure from its own first poll.
    pub(crate) written_total: u64,
    /// Write observers wait for progress, failure or entry removal.
    pub(crate) progress_waiters: Vec<Waker>,
    /// At most one outstanding read completion.
    pub(crate) read: ReadState,
    /// EOF remains observable after its first completion is taken.
    pub(crate) eof: bool,
    /// Reconstructible error identity for all subsequent waiters.
    pub(crate) failure: Option<(io::ErrorKind, Option<i32>)>,
    /// Each waiter owns a low watermark and a wake registration.
    pub(crate) drain_waiters: Vec<(usize, Waker)>,
    /// New intent schedules the I/O loop without running it inline.
    pub(crate) io_loop_waker: Option<Waker>,
    /// Once requested, a close rejects new output.
    pub(crate) close: Option<CloseMode>,
    /// A completed shutdown must not be polled again while awaiting input EOF.
    pub(crate) write_shutdown: bool,
    /// A graceful close has released the stream.
    pub(crate) finished: bool,
    /// A cancelled closer delegates final entry removal to the I/O loop.
    pub(crate) owner_dropped: bool,
    /// The closer waits for stream release, not just an empty outbox.
    pub(crate) close_waker: Option<Waker>,
}

impl Entry {
    /// Builds the state around the stream without taking any IO action.
    pub(crate) fn new(stream: Box<dyn Stream>) -> Self {
        let mut entry = Self::default();
        entry.stream = Some(stream);
        entry.writable = true;
        entry
    }

    /// Rebuilds an IO error without losing its raw OS identity.
    pub(crate) fn error(&self) -> Option<io::Error> {
        self.failure
            .map(|(kind, raw)| match raw {
                Some(raw) => io::Error::from_raw_os_error(raw),
                None => io::Error::from(kind),
            })
    }

    /// New intent only schedules work; the executor decides when the I/O loop runs.
    pub(crate) fn wake_io_loop(&mut self) {
        if let Some(waker) = self
            .io_loop_waker
            .take()
        {
            waker.wake();
        }
    }

    /// Completes a read without overwriting data that an absent reader has not taken yet.
    pub(crate) fn complete_read(&mut self, result: Read) {
        let previous = mem::replace(&mut self.read, ReadState::Done(result));
        match previous {
            ReadState::Wanted(waker) => waker.wake(),
            ReadState::Done(Read::Data(bytes)) => {
                // Half-close reads continue without wishes; preserve data before a later EOF.
                let extra = match result {
                    Read::Data(extra) => extra,
                    Read::Eof => 0,
                };
                self.read = ReadState::Done(Read::Data(bytes + extra));
            }
            ReadState::Idle | ReadState::Done(Read::Eof) => {}
        }
    }

    /// Progress releases only waiters whose watermark has actually been reached.
    pub(crate) fn wake_drained(&mut self) {
        let pending = self
            .outbox
            .len();
        self.drain_waiters
            .retain(|(low, waker)| {
                if pending > *low {
                    return true;
                }
                waker.wake_by_ref();
                false
            });
    }

    /// Releases the stream before reporting graceful completion.
    pub(crate) fn finish(&mut self) {
        self.stream = None;
        self.finished = true;
        self.wake_waiters();
    }

    /// A failure stops the I/O loop but leaves stream ownership with the handle until close or drop.
    pub(crate) fn fail(&mut self, error: io::Error) {
        self.failure = Some((error.kind(), error.raw_os_error()));
        self.wake_waiters();
    }

    /// Services intent in write/close/read order for the stream's I/O loop, which holds no borrow across an await.
    ///
    /// Each call performs at most one write and one read. `Ready` reports a finished graceful close or a failure.
    pub(crate) fn service(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        use bytes::Buf;
        use tokio::io::AsyncWrite;

        // Step 1: short writes leave their suffix queued for a later service.
        if self.writable
            && !self
                .outbox
                .is_empty()
        {
            let stream = self
                .stream
                .as_mut()
                .expect("service requires a live stream");
            // A descriptor travels with the first byte of its write, so one write stops before the next descriptor.
            let head = self.written_total;
            let carries_fd = self
                .fds_out
                .front()
                .is_some_and(|(at, _)| *at == head);
            let next_fd = self
                .fds_out
                .iter()
                .map(|(at, _)| *at)
                .find(|at| *at > head);
            let len = next_fd.map_or(
                self.outbox
                    .len(),
                |at| (at - head) as usize,
            );
            let fd = carries_fd.then(|| {
                self.fds_out[0]
                    .1
                    .as_fd()
            });
            match Pin::new(stream.as_mut()).poll_write_fd(cx, &self.outbox[..len], fd) {
                Poll::Ready(Ok(0)) => return Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
                Poll::Ready(Ok(bytes)) => {
                    // The peer now holds its own copy, so ours closes here.
                    if carries_fd {
                        self.fds_out
                            .pop_front();
                    }
                    self.outbox
                        .advance(bytes);
                    self.written_total += bytes as u64;
                    if self
                        .outbox
                        .is_empty()
                    {
                        // A drained queue gives its storage back; a retained, reshaped buffer would make the
                        // payload census change with every write and never settle.
                        self.outbox = BytesMut::new();
                    } else {
                        cx.waker()
                            .wake_by_ref();
                    }
                    self.wake_progress();
                    self.wake_drained();
                }
                Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => cx
                    .waker()
                    .wake_by_ref(),
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Pending => {}
            }
        }

        // Step 2: shutdown is a distinct state; polling it again after success could repeat side effects.
        if self
            .outbox
            .is_empty()
        {
            match self.close {
                Some(CloseMode::Drain) => return Poll::Ready(Ok(())),
                Some(CloseMode::ShutdownWrite) if !self.write_shutdown => {
                    let stream = self
                        .stream
                        .as_mut()
                        .expect("service requires a live stream");
                    match Pin::new(stream).poll_shutdown(cx) {
                        Poll::Ready(Ok(())) => self.write_shutdown = true,
                        Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {
                            cx.waker()
                                .wake_by_ref();
                        }
                        Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                        Poll::Pending => {}
                    }
                }
                None | Some(CloseMode::Discard | CloseMode::ShutdownWrite) => {}
            }
        }

        // Step 3: ordinary reads require a wish; half-close drains input even without a reader.
        if !self.eof && (matches!(self.read, ReadState::Wanted(_)) || self.write_shutdown) {
            let stream = self
                .stream
                .as_mut()
                .expect("service requires a live stream");
            self.log
                .reserve(READ_QUANTUM);
            let start = self.base
                + self
                    .log
                    .len() as u64;
            let mut fds = Vec::new();
            match Pin::new(stream.as_mut()).poll_read_fds(cx, &mut self.log, READ_QUANTUM, &mut fds) {
                Poll::Ready(Ok(0)) => {
                    self.eof = true;
                    self.complete_read(Read::Eof);
                }
                Poll::Ready(Ok(bytes)) => {
                    let end = start + bytes as u64;
                    self.fds_in
                        .extend(
                            fds.into_iter()
                                .map(|fd| Received {
                                    start,
                                    end,
                                    fd,
                                }),
                        );
                    self.complete_read(Read::Data(bytes));
                    if self.write_shutdown {
                        cx.waker()
                            .wake_by_ref();
                    }
                }
                Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => cx
                    .waker()
                    .wake_by_ref(),
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Pending => {}
            }
        }
        if self.write_shutdown && self.eof {
            return Poll::Ready(Ok(()));
        }
        Poll::Pending
    }

    /// Every write observer must recheck its own snapshot after progress or termination.
    pub(crate) fn wake_progress(&mut self) {
        for waker in self
            .progress_waiters
            .drain(..)
        {
            waker.wake();
        }
    }

    /// Removal, failure and completion must release all operation registrations.
    fn wake_waiters(&mut self) {
        self.wake_progress();
        if let ReadState::Wanted(waker) = &self.read {
            waker.wake_by_ref();
            self.read = ReadState::Idle;
        }
        for (_, waker) in self
            .drain_waiters
            .drain(..)
        {
            waker.wake();
        }
        if let Some(waker) = self
            .close_waker
            .take()
        {
            waker.wake();
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.wake_waiters();
        self.wake_io_loop();
    }
}
