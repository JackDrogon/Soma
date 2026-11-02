use std::cell::RefCell;
use std::future::{self, Future};
use std::os::fd::BorrowedFd;
use std::rc::Rc;
use std::task::Poll;
use std::{io, mem};

use bytes::BytesMut;
use soma_slots::slot_map::SlotMap;

use crate::entry::{Entry, ReadState};
use crate::handle::{Handle, Ref, ResourceKey};
use crate::kind::{ByteStream, PtyControl};
use crate::stream::Stream;

/// A role-local resource table, shared by the role root and its pump tasks through `Rc`.
///
/// The stream lives in its entry, not the pump: removing the entry closes its fd in the same
/// turn as the close request, as upstream's synchronous destruction does. Pump ownership would
/// delay that close until its next scheduled turn. This also permits synchronous descriptor
/// controls and detach. Every table borrow ends within the operation or a single future poll.
#[derive(Default)]
pub struct Io {
    /// Synchronous callers and pumps borrow the same stream ownership, never across an await.
    pub(crate) entries: RefCell<SlotMap<ResourceKey, Entry>>,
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

impl Io {
    /// Stores a stream and returns its single owner; the caller separately spawns its pump.
    #[must_use]
    pub fn open<K: ByteStream>(self: &Rc<Self>, stream: Box<dyn Stream>) -> Handle<K> {
        let key = self
            .entries
            .borrow_mut()
            .insert(Entry::new(stream));
        Handle::new(key, Rc::downgrade(self))
    }

    /// Requests one read, returning only after its bytes are retained or EOF is observed.
    ///
    /// There is at most one reader: a second poller replaces the first poller's waker.
    /// Dropping this future leaves its wish in place. Any completed bytes stay in the log,
    /// and the next `read` takes that completion without requiring new input.
    /// Stale references return [`io::ErrorKind::NotConnected`].
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource::handle::Ref;
    /// use soma_resource::io::{Io, Read};
    /// use soma_resource::kind::Fd;
    ///
    /// async fn read_once(io: &Io, r: Ref<Fd>) -> std::io::Result<()> {
    ///     if let Read::Data(bytes) = io
    ///         .read(r)
    ///         .await?
    ///     {
    ///         let start = io.start(r);
    ///         io.with_unread(r, start, |retained| assert!(retained.len() >= bytes));
    ///         io.consume(r, io.end(r));
    ///     }
    ///     Ok(())
    /// }
    /// ```
    pub fn read<K: ByteStream>(&self, r: Ref<K>) -> impl Future<Output = io::Result<Read>> + '_ {
        future::poll_fn(move |cx| {
            let mut entries = self
                .entries
                .borrow_mut();
            let Some(entry) = entries.get_mut(r.key) else {
                return Poll::Ready(Err(io::ErrorKind::NotConnected.into()));
            };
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
    }

    /// Appends output without waiting; stale references and requested closes ignore it.
    pub fn write<K: ByteStream>(&self, r: Ref<K>, bytes: &[u8]) {
        let mut entries = self
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(r.key) else {
            return;
        };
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
    }

    /// Enables or disables pump writes, retaining queued bytes while disabled; stale references do nothing.
    ///
    /// This is the stream's write gate, equivalent to disabling upstream `EV_WRITE`. Opening
    /// starts writable; re-enabling a nonempty queue wakes the pump. The owner must re-enable
    /// writes before `Drain` or `ShutdownWrite` close, or queued output cannot finish draining.
    pub fn set_writable<K: ByteStream>(&self, r: Ref<K>, writable: bool) {
        let mut entries = self
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(r.key) else {
            return;
        };
        let was_writable = mem::replace(&mut entry.writable, writable);
        if writable
            && !was_writable
            && !entry
                .outbox
                .is_empty()
        {
            entry.wake_pump();
        }
    }

    /// Reports queued output, or zero for a stale reference.
    #[must_use]
    pub fn pending_write<K: ByteStream>(&self, r: Ref<K>) -> usize {
        let entries = self
            .entries
            .borrow();
        entries
            .get(r.key)
            .map_or(0, |entry| {
                entry
                    .outbox
                    .len()
            })
    }

    /// Returns retained input plus queued output bytes and their buffer capacities across all entries.
    ///
    /// The role's resource census counts this table's payload, including failed streams retained
    /// by their owners. Input temporarily moved out with [`Self::take_unread`] is not in the table.
    #[must_use]
    pub fn payload(&self) -> (usize, usize) {
        let entries = self
            .entries
            .borrow();
        let mut bytes = 0;
        let mut capacity = 0;
        for entry in entries.values() {
            bytes += entry
                .log
                .len()
                + entry
                    .outbox
                    .len();
            capacity += entry
                .log
                .capacity()
                + entry
                    .outbox
                    .capacity();
        }
        (bytes, capacity)
    }

    /// Waits for the next write progress and reports bytes accepted since this future's first poll.
    ///
    /// Owners use this for write-progress callbacks, independently of output watermarks. Each
    /// observer snapshots on its first poll, not when the future is created. A failure returns
    /// its IO error; stale references return [`io::ErrorKind::NotConnected`].
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource::handle::Ref;
    /// use soma_resource::io::Io;
    /// use soma_resource::kind::Fd;
    ///
    /// async fn observe_writes(io: &Io, r: Ref<Fd>) -> std::io::Result<()> {
    ///     loop {
    ///         let bytes = io
    ///             .written(r)
    ///             .await?;
    ///         assert!(bytes > 0);
    ///     }
    /// }
    /// ```
    pub fn written<K: ByteStream>(&self, r: Ref<K>) -> impl Future<Output = io::Result<usize>> + '_ {
        let mut baseline = None;
        future::poll_fn(move |cx| {
            let mut entries = self
                .entries
                .borrow_mut();
            let Some(entry) = entries.get_mut(r.key) else {
                return Poll::Ready(Err(io::ErrorKind::NotConnected.into()));
            };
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
    }

    /// Waits until queued output is at or below `low`, or returns the stream's failure.
    ///
    /// Stale references return [`io::ErrorKind::NotConnected`]; cancellation leaves no IO intent.
    pub fn drained<K: ByteStream>(&self, r: Ref<K>, low: usize) -> impl Future<Output = io::Result<()>> + '_ {
        future::poll_fn(move |cx| {
            let mut entries = self
                .entries
                .borrow_mut();
            let Some(entry) = entries.get_mut(r.key) else {
                return Poll::Ready(Err(io::ErrorKind::NotConnected.into()));
            };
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
    }

    /// Waits for an empty output queue; equivalent to `drained(r, 0)`.
    pub fn flushed<K: ByteStream>(&self, r: Ref<K>) -> impl Future<Output = io::Result<()>> + '_ {
        self.drained(r, 0)
    }

    /// Returns the first retained position, or the default offset when stale.
    #[must_use]
    pub fn start<K: ByteStream>(&self, r: Ref<K>) -> Offset {
        let entries = self
            .entries
            .borrow();
        entries
            .get(r.key)
            .map_or(Offset::default(), |entry| Offset(entry.base))
    }

    /// Returns the position after all input read so far, or the default offset when stale.
    #[must_use]
    pub fn end<K: ByteStream>(&self, r: Ref<K>) -> Offset {
        let entries = self
            .entries
            .borrow();
        entries
            .get(r.key)
            .map_or(Offset::default(), |entry| {
                Offset(entry.base).advanced(
                    entry
                        .log
                        .len(),
                )
            })
    }

    /// Borrows retained bytes from `from` to the end, or an empty slice when stale.
    ///
    /// `f` runs inside the table borrow: it must not call back into `Io` or drop a handle.
    /// Offsets beyond the end give an empty slice; offsets before the retained start are a
    /// caller bug (debug assertion), clamped to the start in release builds.
    pub fn with_unread<K: ByteStream, R>(&self, r: Ref<K>, from: Offset, f: impl FnOnce(&[u8]) -> R) -> R {
        let entries = self
            .entries
            .borrow();
        let Some(entry) = entries.get(r.key) else {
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

    /// Moves out all retained input without changing its base; stale references return empty input.
    ///
    /// A parser may need to write a reply into the same table. Unlike [`Self::with_unread`],
    /// this releases the table borrow before parsing. Restore the input before using its offsets.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource::handle::Ref;
    /// use soma_resource::io::Io;
    /// use soma_resource::kind::Fd;
    ///
    /// fn parse_and_reply(io: &Io, r: Ref<Fd>) {
    ///     let input = io.take_unread(r);
    ///     if input.starts_with(b"request") {
    ///         io.write(r, b"reply");
    ///     }
    ///     io.restore_unread(r, input);
    /// }
    /// ```
    #[must_use]
    pub fn take_unread<K: ByteStream>(&self, r: Ref<K>) -> BytesMut {
        let mut entries = self
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(r.key) else {
            return BytesMut::new();
        };
        mem::take(&mut entry.log)
    }

    /// Restores taken input before anything read meanwhile, without changing the retained base.
    ///
    /// This completes the borrow-free parsing handoff in [`Self::take_unread`]. Stale references
    /// discard `taken`; a live entry retains it and any input appended while it was taken.
    pub fn restore_unread<K: ByteStream>(&self, r: Ref<K>, mut taken: BytesMut) {
        let mut entries = self
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(r.key) else {
            return;
        };
        taken.unsplit(mem::take(&mut entry.log));
        entry.log = taken;
    }

    /// Discards the retained prefix before `upto`, clamped to the retained range.
    pub fn consume<K: ByteStream>(&self, r: Ref<K>, upto: Offset) {
        use bytes::Buf;

        let mut entries = self
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(r.key) else {
            return;
        };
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
    }

    /// Reports whether the entry still has a stream and has not requested a close.
    ///
    /// A failure stops IO but retains the stream, so this remains true until close or handle drop.
    #[must_use]
    pub fn is_open<K: ByteStream>(&self, r: Ref<K>) -> bool {
        let entries = self
            .entries
            .borrow();
        entries
            .get(r.key)
            .is_some_and(|entry| {
                entry
                    .stream
                    .is_some()
                    && entry
                        .close
                        .is_none()
            })
    }

    /// Borrows a terminal descriptor for synchronous controls, if it is still present.
    ///
    /// The descriptor remains available after an IO failure until close or handle drop.
    /// The callback must not call back into `Io` or drop a handle while the table is borrowed.
    pub fn with_fd<K: PtyControl, R>(&self, r: Ref<K>, f: impl FnOnce(BorrowedFd<'_>) -> R) -> Option<R> {
        let entries = self
            .entries
            .borrow();
        let stream = entries
            .get(r.key)?
            .stream
            .as_ref()?;
        stream
            .fd()
            .map(f)
    }
}
