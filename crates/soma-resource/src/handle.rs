use std::any::Any;
use std::fmt;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll};

use crate::io::Io;
use crate::kind::ByteStream;
use crate::port::Port;
use crate::stream::Stream;

soma_slots::key_type! {
    /// Identity within one resource table; the slot generation rejects stale references.
    pub struct ResourceKey;
}

/// A copyable, non-owning name, valid only in the table that issued it.
pub struct Ref<K> {
    /// The generation belongs to the table rather than to the resource kind.
    pub(crate) key: ResourceKey,
    kind: PhantomData<fn() -> K>,
}

impl<K> Clone for Ref<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for Ref<K> {}

impl<K> PartialEq for Ref<K> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<K> Eq for Ref<K> {}

impl<K> Hash for Ref<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key
            .hash(state);
    }
}

impl<K> Ref<K> {
    /// The table identity behind this reference: diagnostics (USDT probes, census) report its slot and generation.
    #[must_use]
    pub fn key(self) -> ResourceKey {
        self.key
    }
}

impl<K> fmt::Debug for Ref<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Ref")
            .field(&self.key)
            .finish()
    }
}

/// The single owner of a resource; dropping it synchronously discards pending output.
///
/// The role root owns `Rc<Io>`. A weak reference lets Drop reach that table without keeping
/// it alive. A handle must not be dropped inside a [`Port::with_unread`] callback: that callback
/// already borrows the table. Waking the I/O loop schedules it; Drop never polls it or waits for IO.
pub struct Handle<K> {
    r: Ref<K>,
    io: Weak<Io>,
}

impl<K> Handle<K> {
    /// Creates the unique owner for a newly inserted entry.
    pub(crate) fn new(key: ResourceKey, io: Weak<Io>) -> Self {
        Self {
            r: Ref {
                key,
                kind: PhantomData,
            },
            io,
        }
    }

    /// Returns a non-owning reference without extending the resource's lifetime.
    #[must_use]
    pub fn reference(&self) -> Ref<K> {
        self.r
    }

    /// Returns the stream's operations while its role root or I/O loop still keeps the table alive.
    ///
    /// The port shares table ownership with the caller; the handle itself remains weak.
    #[must_use]
    pub fn port(&self) -> Option<Port<K>> {
        self.io
            .upgrade()
            .map(|io| io.port(self.r))
    }
}

impl<K: ByteStream> Handle<K> {
    /// Consumes the owner and waits for the requested close, reporting output left unsent.
    ///
    /// `Discard` removes the entry on the first poll, without waiting for the I/O loop. Cancelling
    /// a graceful close leaves it running and delegates final removal to the I/O loop. The future
    /// owns an upgraded table reference and does not borrow the handle or the caller.
    /// Re-enable writes with [`Port::set_writable`] before graceful close: a disabled output queue
    /// cannot drain, so `Drain` and `ShutdownWrite` would keep waiting for queued bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_resource::handle::{CloseMode, Handle};
    /// use soma_resource::kind::Fd;
    ///
    /// async fn finish(handle: Handle<Fd>) {
    ///     let outcome = handle
    ///         .close(CloseMode::Drain)
    ///         .await;
    ///     assert_eq!(outcome.unsent, 0);
    /// }
    /// ```
    pub fn close(mut self, mode: CloseMode) -> impl Future<Output = CloseOutcome> + 'static {
        let io = self
            .io
            .upgrade();
        self.io = Weak::new();
        Close {
            io,
            key: self
                .r
                .key,
            mode,
        }
    }

    /// Removes the entry synchronously and returns its original stream, if it is still present.
    ///
    /// All old references become stale before this returns.
    ///
    /// # Panics
    ///
    /// Panics if `S` is not the concrete type passed to [`Io::open`].
    #[must_use]
    pub fn detach<S: Stream>(mut self) -> Option<S> {
        let io = self
            .io
            .upgrade()?;
        self.io = Weak::new();
        let mut entry = io
            .entries
            .borrow_mut()
            .remove(
                self.r
                    .key,
            )?;
        let stream: Box<dyn Any> = entry
            .stream
            .take()?;
        Some(
            *stream
                .downcast::<S>()
                .expect("detach asks for the stream type the resource was opened with"),
        )
    }
}

impl<K> Drop for Handle<K> {
    fn drop(&mut self) {
        if let Some(io) = self
            .io
            .upgrade()
        {
            io.entries
                .borrow_mut()
                .remove(
                    self.r
                        .key,
                );
        }
    }
}

/// How the stream is released after its owner gives up the handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseMode {
    /// Drop queued output and release the stream on the closer's first poll.
    Discard,
    /// Write all queued output, then release the stream.
    Drain,
    /// Drain output, shut down writing once, then read until EOF or a failure.
    ShutdownWrite,
}

/// Output remaining in the queue when a close released the stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CloseOutcome {
    /// Bytes the stream never accepted; zero on a successful graceful close.
    pub unsent: usize,
}

/// Owns the table only while closing; cancellation transfers cleanup to the I/O loop.
struct Close {
    io: Option<Rc<Io>>,
    key: ResourceKey,
    mode: CloseMode,
}

impl Future for Close {
    type Output = CloseOutcome;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(io) = &self.io else {
            return Poll::Ready(CloseOutcome::default());
        };
        let mut entries = io
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(self.key) else {
            return Poll::Ready(CloseOutcome::default());
        };
        if self.mode == CloseMode::Discard
            || entry.finished
            || entry
                .failure
                .is_some()
        {
            let outcome = CloseOutcome {
                unsent: entry
                    .outbox
                    .len(),
            };
            entries.remove(self.key);
            return Poll::Ready(outcome);
        }
        entry.close_waker = Some(
            cx.waker()
                .clone(),
        );
        if entry
            .close
            .is_none()
        {
            entry.close = Some(self.mode);
            entry.wake_io_loop();
        }
        Poll::Pending
    }
}

impl Drop for Close {
    fn drop(&mut self) {
        let Some(io) = &self.io else {
            return;
        };
        let mut entries = io
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(self.key) else {
            return;
        };
        if self.mode == CloseMode::Discard
            || entry.finished
            || entry
                .failure
                .is_some()
        {
            entries.remove(self.key);
            return;
        }
        // Even an unpolled graceful close has consumed its owner; cancellation cannot undo it.
        entry.close = Some(self.mode);
        entry.owner_dropped = true;
        entry.close_waker = None;
        entry.wake_io_loop();
    }
}
