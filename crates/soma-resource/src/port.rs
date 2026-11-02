use std::future::{self, Future};
use std::os::fd::BorrowedFd;
use std::rc::Rc;
use std::task::Poll;
use std::{fmt, io, mem};

use bytes::BytesMut;
use tokio_util::codec::Decoder;

use crate::entry::{Entry, ReadState};
use crate::handle::Ref;
use crate::io::Io;
use crate::kind::{ByteStream, PtyControl};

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

    /// The shared table, which a pump task keeps alive while it serves this stream.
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
                    entry.wake_pump();
                }
                Poll::Pending
            })
            .unwrap_or_else(|| Poll::Ready(Err(io::ErrorKind::NotConnected.into())))
        })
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
                entry.wake_pump();
            }
        });
    }

    /// Enables or disables pump writes, retaining queued bytes while disabled; stale streams do nothing.
    ///
    /// This is the stream's write gate, equivalent to disabling upstream `EV_WRITE`. Opening
    /// starts writable; re-enabling a nonempty queue wakes the pump. The owner must re-enable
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
                entry.wake_pump();
            }
        });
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

impl<K: PtyControl> Port<K> {
    /// Borrows a terminal descriptor for synchronous controls, if it is still present.
    ///
    /// The descriptor remains available after an IO failure until close or handle drop.
    /// The callback must not call back into the table or drop a handle while it is borrowed.
    pub fn with_fd<R>(&self, f: impl FnOnce(BorrowedFd<'_>) -> R) -> Option<R> {
        self.with_entry(|entry| {
            entry
                .stream
                .as_ref()?
                .fd()
                .map(f)
        })
        .flatten()
    }
}
