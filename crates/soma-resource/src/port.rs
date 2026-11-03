use std::future::{self, Future};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::rc::Rc;
use std::task::Poll;
use std::{fmt, io, mem};

use bytes::BytesMut;
use rustix::termios::{Termios, Winsize};
use tokio_util::codec::Decoder;

use crate::entry::{Entry, ReadState};
use crate::handle::Ref;
use crate::io::Io;
use crate::kind::{ByteStream, Pty, Socket, Tty, WriteHalfClose};
use crate::stream::{BlockingMode, Stream};

/// One stream as its tasks and owner act on it: the shared table together with the stream's name.
///
/// A port keeps the table alive but not the stream; once the owner closes or drops the
/// [`Handle`](crate::handle::Handle), every operation sees a stale stream. Domain state stores the
/// copyable [`Ref`] instead, so it never holds the table and cannot form a cycle through it.
///
/// # Examples
///
/// ```
/// use soma_resource::kind::Fd;
/// use soma_resource::port::{Port, Read};
///
/// async fn echo_once(port: Port<Fd>) -> std::io::Result<()> {
///     if let Read::Data(_) = port
///         .read()
///         .await?
///     {
///         let line = port.with_unread(port.start(), <[u8]>::to_vec);
///         port.consume(port.end());
///         port.write(&line);
///     }
///     port.flushed()
///         .await
/// }
/// ```
pub struct Port<K> {
    io: Rc<Io>,
    r: Ref<K>,
}

/// Completion of a stream read; data is already appended to the retained log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// Number of bytes appended since the outstanding read wish.
    Data(usize),
    /// No more input will arrive on this stream.
    Eof,
}

/// An absolute byte position, unaffected by prefix consumption in the retained log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Offset(u64);

impl Offset {
    /// Advances an absolute position by the given byte count.
    #[must_use]
    pub fn advanced(self, bytes: usize) -> Self {
        Self(self.0 + bytes as u64)
    }

    /// Counts bytes from this position to a later position.
    ///
    /// # Panics
    ///
    /// Panics if `later` precedes this offset or their distance cannot fit in `usize`.
    #[must_use]
    pub fn distance(self, later: Self) -> usize {
        let bytes = later
            .0
            .checked_sub(self.0)
            .expect("offset distance needs a later position");
        usize::try_from(bytes).expect("offset distance fits in memory")
    }
}

impl<K> Clone for Port<K> {
    fn clone(&self) -> Self {
        Self {
            io: Rc::clone(&self.io),
            r: self.r,
        }
    }
}

impl<K> fmt::Debug for Port<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Port")
            .field(&self.r)
            .finish()
    }
}

impl<K> Port<K> {
    /// Names `r` in `io`; only the table and its handles create ports.
    pub(crate) fn new(io: Rc<Io>, r: Ref<K>) -> Self {
        Self {
            io,
            r,
        }
    }

    /// The stream's copyable name, for domain state that must not keep the table alive.
    #[must_use]
    pub fn reference(&self) -> Ref<K> {
        self.r
    }

    /// Reports the live descriptor's number for diagnostics only, without lending it or making a system call.
    #[must_use]
    pub fn descriptor_number(&self) -> Option<RawFd> {
        self.with_stream(|stream| {
            stream
                .fd()
                .map(|fd| fd.as_raw_fd())
        })?
    }

    /// The shared table, which an I/O loop task keeps alive while it serves this stream.
    pub(crate) fn io(&self) -> &Io {
        &self.io
    }

    /// Reads the live entry; a stale stream yields `None`. The table borrow ends before this returns.
    fn with_entry<R>(&self, f: impl FnOnce(&Entry) -> R) -> Option<R> {
        self.io
            .entries
            .borrow()
            .get(
                self.r
                    .key,
            )
            .map(f)
    }

    /// Controls borrow only the live stream; an IO failure does not remove it before owner closure.
    fn with_stream<R>(&self, control: impl FnOnce(&dyn Stream) -> R) -> Option<R> {
        self.with_entry(|entry| {
            entry
                .stream
                .as_deref()
                .map(control)
        })?
    }

    /// Updates the live entry; a stale stream yields `None`. The table borrow ends before this returns.
    fn with_entry_mut<R>(&self, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
        self.io
            .entries
            .borrow_mut()
            .get_mut(
                self.r
                    .key,
            )
            .map(f)
    }
}

impl<K: ByteStream> Port<K> {
    /// Requests one read, returning only after its bytes are retained or EOF is observed.
    ///
    /// There is at most one reader: a second poller replaces the first poller's waker.
    /// Dropping this future leaves its wish in place. Any completed bytes stay in the log,
    /// and the next `read` takes that completion without requiring new input.
    /// Stale streams return [`io::ErrorKind::NotConnected`].
    pub fn read(&self) -> impl Future<Output = io::Result<Read>> + use<K> {
        let port = self.clone();
        future::poll_fn(move |cx| {
            port.with_entry_mut(|entry| {
                if let ReadState::Done(result) = entry.read {
                    entry.read = ReadState::Idle;
                    return Poll::Ready(Ok(result));
                }
                if entry.eof {
                    return Poll::Ready(Ok(Read::Eof));
                }
                if let Some(error) = entry.error() {
                    return Poll::Ready(Err(error));
                }
                let already_wanted = matches!(entry.read, ReadState::Wanted(_));
                entry.read = ReadState::Wanted(
                    cx.waker()
                        .clone(),
                );
                if !already_wanted {
                    entry.wake_io_loop();
                }
                Poll::Pending
            })
            .unwrap_or_else(|| Poll::Ready(Err(io::ErrorKind::NotConnected.into())))
        })
    }

    /// Withdraws an outstanding read wish, as disabling `EV_READ` does: the I/O loop reads nothing more, and bytes not yet
    /// read stay in the descriptor for whoever reads it next. A completed read stays retained for the next [`Port::read`].
    ///
    /// A dropped [`Port::read`] future keeps its wish on purpose; a reader that stops for good withdraws it here.
    pub fn withdraw_read(&self) {
        self.with_entry_mut(|entry| {
            if matches!(entry.read, ReadState::Wanted(_)) {
                entry.read = ReadState::Idle;
            }
        });
    }

    /// Appends output without waiting; stale streams and requested closes ignore it.
    pub fn write(&self, bytes: &[u8]) {
        self.with_entry_mut(|entry| {
            if entry
                .close
                .is_some()
            {
                return;
            }
            let was_empty = entry
                .outbox
                .is_empty();
            entry
                .outbox
                .extend_from_slice(bytes);
            if was_empty
                && !entry
                    .outbox
                    .is_empty()
            {
                entry.wake_io_loop();
            }
        });
    }

    /// Enables or disables I/O loop writes, retaining queued bytes while disabled; stale streams do nothing.
    ///
    /// This is the stream's write gate, equivalent to disabling upstream `EV_WRITE`. Opening
    /// starts writable; re-enabling a nonempty queue wakes the I/O loop. The owner must re-enable
    /// writes before `Drain` or `ShutdownWrite` close, or queued output cannot finish draining.
    pub fn set_writable(&self, writable: bool) {
        self.with_entry_mut(|entry| {
            let was_writable = mem::replace(&mut entry.writable, writable);
            if writable
                && !was_writable
                && !entry
                    .outbox
                    .is_empty()
            {
                entry.wake_io_loop();
            }
        });
    }

    /// Drops all queued output without writing it, as draining a libevent output buffer does, and returns how many
    /// bytes were dropped; zero for a stale stream. Descriptors queued with those bytes close. Bytes already written
    /// stay written, and later writes queue as usual.
    pub fn discard_pending(&self) -> usize {
        self.with_entry_mut(|entry| {
            let dropped = entry
                .outbox
                .len();
            entry.outbox = BytesMut::new();
            entry
                .fds_out
                .clear();
            entry.wake_drained();
            dropped
        })
        .unwrap_or(0)
    }

    /// Reports queued output, or zero for a stale stream.
    #[must_use]
    pub fn pending_write(&self) -> usize {
        self.with_entry(|entry| {
            entry
                .outbox
                .len()
        })
        .unwrap_or(0)
    }

    /// Waits for the next write progress and reports bytes accepted since this future's first poll.
    ///
    /// Owners use this for write-progress callbacks, independently of output watermarks. Each
    /// observer snapshots on its first poll, not when the future is created. A failure returns
    /// its IO error; stale streams return [`io::ErrorKind::NotConnected`].
    pub fn written(&self) -> impl Future<Output = io::Result<usize>> + use<K> {
        let port = self.clone();
        let mut baseline = None;
        future::poll_fn(move |cx| {
            port.with_entry_mut(|entry| {
                if let Some(error) = entry.error() {
                    return Poll::Ready(Err(error));
                }
                let start = *baseline.get_or_insert(entry.written_total);
                let bytes = entry.written_total - start;
                if bytes != 0 {
                    return Poll::Ready(Ok(usize::try_from(bytes).expect("write progress fits in usize")));
                }
                if !entry
                    .progress_waiters
                    .iter()
                    .any(|waker| waker.will_wake(cx.waker()))
                {
                    entry
                        .progress_waiters
                        .push(
                            cx.waker()
                                .clone(),
                        );
                }
                Poll::Pending
            })
            .unwrap_or_else(|| Poll::Ready(Err(io::ErrorKind::NotConnected.into())))
        })
    }

    /// Waits until queued output is at or below `low`, or returns the stream's failure.
    ///
    /// Stale streams return [`io::ErrorKind::NotConnected`]; cancellation leaves no IO intent.
    pub fn drained(&self, low: usize) -> impl Future<Output = io::Result<()>> + use<K> {
        let port = self.clone();
        future::poll_fn(move |cx| {
            port.with_entry_mut(|entry| {
                if let Some(error) = entry.error() {
                    return Poll::Ready(Err(error));
                }
                if entry
                    .outbox
                    .len()
                    <= low
                {
                    return Poll::Ready(Ok(()));
                }
                let registered = entry
                    .drain_waiters
                    .iter_mut()
                    .find(|(watermark, waker)| *watermark == low && waker.will_wake(cx.waker()));
                if let Some((_, waker)) = registered {
                    waker.clone_from(cx.waker());
                } else {
                    entry
                        .drain_waiters
                        .push((
                            low,
                            cx.waker()
                                .clone(),
                        ));
                }
                Poll::Pending
            })
            .unwrap_or_else(|| Poll::Ready(Err(io::ErrorKind::NotConnected.into())))
        })
    }

    /// Waits for an empty output queue; equivalent to `drained(0)`.
    pub fn flushed(&self) -> impl Future<Output = io::Result<()>> + use<K> {
        self.drained(0)
    }

    /// Returns the first retained position, or the default offset when stale.
    #[must_use]
    pub fn start(&self) -> Offset {
        self.with_entry(|entry| Offset(entry.base))
            .unwrap_or_default()
    }

    /// Returns the position after all input read so far, or the default offset when stale.
    #[must_use]
    pub fn end(&self) -> Offset {
        self.with_entry(|entry| {
            Offset(entry.base).advanced(
                entry
                    .log
                    .len(),
            )
        })
        .unwrap_or_default()
    }

    /// Borrows retained bytes from `from` to the end, or an empty slice when stale.
    ///
    /// `f` runs inside the table borrow: it must not call back into the table or drop a handle.
    /// Offsets beyond the end give an empty slice; offsets before the retained start are a
    /// caller bug (debug assertion), clamped to the start in release builds.
    pub fn with_unread<R>(&self, from: Offset, f: impl FnOnce(&[u8]) -> R) -> R {
        let entries = self
            .io
            .entries
            .borrow();
        let Some(entry) = entries.get(
            self.r
                .key,
        ) else {
            return f(&[]);
        };
        debug_assert!(from.0 >= entry.base, "consumer offset precedes retained input");
        let skip = from
            .0
            .saturating_sub(entry.base)
            .min(
                entry
                    .log
                    .len() as u64,
            ) as usize;
        f(&entry.log[skip..])
    }

    /// Moves out all retained input without changing its base; stale streams return empty input.
    ///
    /// A parser may need to write a reply into the same table. Unlike [`Self::with_unread`],
    /// this releases the table borrow before parsing. Restore the input before using its offsets.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource::kind::Fd;
    /// use soma_resource::port::Port;
    ///
    /// fn parse_and_reply(port: &Port<Fd>) {
    ///     let input = port.take_unread();
    ///     if input.starts_with(b"request") {
    ///         port.write(b"reply");
    ///     }
    ///     port.restore_unread(input);
    /// }
    /// ```
    #[must_use]
    pub fn take_unread(&self) -> BytesMut {
        self.with_entry_mut(|entry| mem::take(&mut entry.log))
            .unwrap_or_default()
    }

    /// Restores taken input before anything read meanwhile, without changing the retained base.
    ///
    /// This completes the borrow-free parsing handoff in [`Self::take_unread`]. Stale streams
    /// discard `taken`; a live entry retains it and any input appended while it was taken.
    pub fn restore_unread(&self, mut taken: BytesMut) {
        self.with_entry_mut(|entry| {
            taken.unsplit(mem::take(&mut entry.log));
            entry.log = taken;
        });
    }

    /// Decodes at most one frame from retained input in place, advancing the retained start past
    /// the bytes the decoder consumed; stale streams decode nothing.
    ///
    /// The table borrow ends before the frame is returned, so its handler may write replies or drop
    /// handles. Only complete frames are decoded: input ends without `decode_eof`, as upstream
    /// readers never act on a partial tail.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource::kind::Fd;
    /// use soma_resource::port::Port;
    /// use tokio_util::codec::AnyDelimiterCodec;
    ///
    /// fn lines(port: &Port<Fd>) -> Vec<Vec<u8>> {
    ///     let mut codec = AnyDelimiterCodec::new(b"\n".to_vec(), Vec::new());
    ///     let mut lines = Vec::new();
    ///     while let Ok(Some(line)) = port.decode(&mut codec) {
    ///         lines.push(line.to_vec());
    ///     }
    ///     lines
    /// }
    /// ```
    pub fn decode<D: Decoder>(&self, decoder: &mut D) -> Result<Option<D::Item>, D::Error> {
        self.with_entry_mut(|entry| {
            let before = entry
                .log
                .len();
            let frame = decoder.decode(&mut entry.log);
            entry.base += (before
                - entry
                    .log
                    .len()) as u64;
            frame
        })
        .unwrap_or(Ok(None))
    }

    /// Frees the storage of fully consumed input; the next read allocates again.
    ///
    /// Idle readers keep their read quantum reserved otherwise, which a resource census counts as
    /// held storage. Input that is still retained is left untouched.
    pub fn release_consumed_input(&self) {
        self.with_entry_mut(|entry| {
            if entry
                .log
                .is_empty()
            {
                entry.log = BytesMut::new();
            }
        });
    }

    /// Discards the retained prefix before `upto`, clamped to the retained range.
    pub fn consume(&self, upto: Offset) {
        use bytes::Buf;

        self.with_entry_mut(|entry| {
            let bytes = upto
                .0
                .saturating_sub(entry.base)
                .min(
                    entry
                        .log
                        .len() as u64,
                ) as usize;
            entry
                .log
                .advance(bytes);
            entry.base += bytes as u64;
        });
    }

    /// Reports whether the entry still has a stream and has not requested a close.
    ///
    /// A failure stops IO but retains the stream, so this remains true until close or handle drop.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.with_entry(|entry| {
            entry
                .stream
                .is_some()
                && entry
                    .close
                    .is_none()
        })
        .unwrap_or(false)
    }
}

/// A decoded frame that may claim a descriptor passed beside the bytes.
///
/// Passed descriptors carry no position of their own: a frame claims the one that arrived with the read containing its
/// claim point, as an imsg header binds the descriptor received in the same `recvmsg`.
pub trait DescriptorFrame {
    /// Bytes from the frame's start to its claim point, if the frame expects a descriptor.
    fn descriptor_claim(&self) -> Option<usize>;

    /// Hands the frame the descriptor it claimed.
    fn attach(&mut self, fd: OwnedFd);
}

impl Port<Socket> {
    /// Takes the next complete frame from retained input, with the descriptor it claims attached.
    ///
    /// A descriptor whose read every decoded frame has passed without claiming it is closed, and so is one a frame
    /// expected but whose read brought none.
    ///
    /// # Errors
    ///
    /// Returns the decoder's error for malformed input.
    pub fn next_frame<D>(&self, decoder: &mut D) -> Result<Option<D::Item>, D::Error>
    where
        D: Decoder,
        D::Item: DescriptorFrame,
    {
        self.with_entry_mut(|entry| {
            let start = entry.base;
            let before = entry
                .log
                .len();
            let decoded = decoder.decode(&mut entry.log);
            entry.base += (before
                - entry
                    .log
                    .len()) as u64;
            let mut frame = decoded?;
            if let Some(claim) = frame
                .as_ref()
                .and_then(DescriptorFrame::descriptor_claim)
            {
                let at = start + claim as u64;
                entry
                    .fds_in
                    .retain(|received| received.end >= at);
                let claimed = entry
                    .fds_in
                    .front()
                    .is_some_and(|received| received.start < at);
                if claimed
                    && let (Some(frame), Some(received)) = (
                        frame.as_mut(),
                        entry
                            .fds_in
                            .pop_front(),
                    )
                {
                    frame.attach(received.fd);
                }
            }
            // Every frame ending in a fully decoded read has been offered its descriptor.
            let decoded_to = entry.base;
            entry
                .fds_in
                .retain(|received| received.end > decoded_to);
            Ok(frame)
        })
        .unwrap_or(Ok(None))
    }

    /// Queues `bytes` like [`Port::write`], each descriptor travelling with the byte at its offset into `bytes`.
    ///
    /// A descriptor is sent once, with the first write that accepts its byte, and closed after; output rejected by a
    /// requested close drops its descriptors.
    pub fn write_with_fds(&self, bytes: &[u8], fds: Vec<(usize, OwnedFd)>) {
        self.with_entry_mut(|entry| {
            if entry
                .close
                .is_some()
                || bytes.is_empty()
            {
                return;
            }
            let at = entry.written_total
                + entry
                    .outbox
                    .len() as u64;
            entry
                .fds_out
                .extend(
                    fds.into_iter()
                        .map(|(offset, fd)| (at + offset as u64, fd)),
                );
            let was_empty = entry
                .outbox
                .is_empty();
            entry
                .outbox
                .extend_from_slice(bytes);
            if was_empty {
                entry.wake_io_loop();
            }
        });
    }
}

impl Port<Pty> {
    /// Sets terminal cells and cell pixels, or returns `None` after the stream is gone.
    pub fn set_terminal_size(&self, cells: (u32, u32), cell_pixels: (u32, u32)) -> Option<io::Result<()>> {
        self.with_stream(|stream| stream.set_terminal_size(cells, cell_pixels))
    }

    /// Checks unread kernel input, or returns `None` after the stream is gone.
    pub fn has_pending_data(&self) -> Option<io::Result<bool>> {
        self.with_stream(|stream| stream.has_pending_data())
    }

    /// Reads the foreground process group, or returns `None` after the stream is gone.
    pub fn foreground_process_group(&self) -> Option<io::Result<u32>> {
        self.with_stream(|stream| stream.foreground_process_group())
    }

    /// Reads the terminal session leader, or returns `None` after the stream is gone.
    pub fn session_leader(&self) -> Option<io::Result<u32>> {
        self.with_stream(|stream| stream.session_leader())
    }
}

impl<K: WriteHalfClose> Port<K> {
    /// Shuts down the socket's write direction, or returns `None` after the stream is gone.
    pub fn shutdown_write(&self) -> Option<io::Result<()>> {
        self.with_stream(|stream| stream.shutdown_write())
    }
}

impl Port<Tty> {
    /// Reads terminal cells and pixels, or returns `None` after the stream is gone.
    pub fn terminal_size(&self) -> Option<io::Result<Winsize>> {
        self.with_stream(|stream| stream.terminal_size())
    }

    /// Reads terminal attributes, or returns `None` after the stream is gone.
    pub fn termios(&self) -> Option<io::Result<Termios>> {
        self.with_stream(|stream| stream.termios())
    }

    /// Applies terminal attributes now, or returns `None` after the stream is gone.
    pub fn apply_termios(&self, settings: &Termios) -> Option<io::Result<()>> {
        self.with_stream(|stream| stream.apply_termios(settings))
    }

    /// Discards queued terminal output, or returns `None` after the stream is gone.
    pub fn discard_output(&self) -> Option<io::Result<()>> {
        self.with_stream(|stream| stream.discard_output())
    }

    /// Changes blocking mode, or returns `None` after the stream is gone.
    pub fn set_blocking_mode(&self, mode: BlockingMode) -> Option<io::Result<()>> {
        self.with_stream(|stream| stream.set_blocking_mode(mode))
    }

    /// Writes immediately without queuing, or returns `None` after the stream is gone.
    pub fn write_immediate(&self, bytes: &[u8]) -> Option<io::Result<usize>> {
        self.with_stream(|stream| stream.write_immediate(bytes))
    }
}

#[cfg(test)]
mod tests {
    use tokio::io as tokio_io;

    use super::*;
    use crate::kind::Fd;

    #[test]
    fn tty_controls_distinguish_unsupported_from_a_dropped_stream() {
        let io = Rc::new(Io::default());
        let (stream, _peer) = tokio_io::duplex(64);
        let handle = io.open::<Tty>(Box::new(stream));
        let port = io.port(handle.reference());

        let errors = [
            port.terminal_size()
                .unwrap()
                .unwrap_err(),
            port.termios()
                .unwrap()
                .unwrap_err(),
            port.discard_output()
                .unwrap()
                .unwrap_err(),
            port.set_blocking_mode(BlockingMode::Nonblocking)
                .unwrap()
                .unwrap_err(),
            port.write_immediate(b"reset")
                .unwrap()
                .unwrap_err(),
        ];

        for error in errors {
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }

        drop(handle);

        assert!(
            port.terminal_size()
                .is_none()
        );
        assert!(
            port.termios()
                .is_none()
        );
        assert!(
            port.discard_output()
                .is_none()
        );
        assert!(
            port.set_blocking_mode(BlockingMode::Nonblocking)
                .is_none()
        );
        assert!(
            port.write_immediate(b"reset")
                .is_none()
        );
    }

    #[test]
    fn pty_controls_distinguish_unsupported_from_a_dropped_stream() {
        let io = Rc::new(Io::default());
        let (stream, _peer) = tokio_io::duplex(64);
        let handle = io.open::<Pty>(Box::new(stream));
        let port = io.port(handle.reference());

        let size_error = port
            .set_terminal_size((80, 24), (8, 16))
            .unwrap()
            .unwrap_err();
        let pending_error = port
            .has_pending_data()
            .unwrap()
            .unwrap_err();
        let group_error = port
            .foreground_process_group()
            .unwrap()
            .unwrap_err();
        let leader_error = port
            .session_leader()
            .unwrap()
            .unwrap_err();

        for error in [size_error, pending_error, group_error, leader_error] {
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }

        drop(handle);

        assert!(
            port.set_terminal_size((80, 24), (8, 16))
                .is_none()
        );
        assert!(
            port.has_pending_data()
                .is_none()
        );
        assert!(
            port.foreground_process_group()
                .is_none()
        );
        assert!(
            port.session_leader()
                .is_none()
        );
    }

    #[test]
    fn half_close_distinguishes_unsupported_from_a_dropped_stream_for_each_kind() {
        let io = Rc::new(Io::default());
        let (fd, socket) = tokio_io::duplex(64);
        let fd_handle = io.open::<Fd>(Box::new(fd));
        let socket_handle = io.open::<Socket>(Box::new(socket));
        let fd_port = io.port(fd_handle.reference());
        let socket_port = io.port(socket_handle.reference());

        let fd_error = fd_port
            .shutdown_write()
            .unwrap()
            .unwrap_err();
        let socket_error = socket_port
            .shutdown_write()
            .unwrap()
            .unwrap_err();

        assert_eq!(fd_error.kind(), io::ErrorKind::Unsupported);
        assert_eq!(socket_error.kind(), io::ErrorKind::Unsupported);

        drop((fd_handle, socket_handle));

        assert!(
            fd_port
                .shutdown_write()
                .is_none()
        );
        assert!(
            socket_port
                .shutdown_write()
                .is_none()
        );
    }
}
