use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};
use std::{future, io};

use tokio_util::io as poll_io;

use crate::entry::{Entry, ReadState};
use crate::handle::{CloseMode, Ref};
use crate::io::{Io, Read};
use crate::kind::ByteStream;

// Matches soma_runtime::io_terminal::READ_QUANTUM; that copy leaves with NativeEndpoint.
const READ_QUANTUM: usize = 16 * 1024;

/// Drives one resource, performing at most one write and one read per poll.
///
/// The role root and this task share the table through `Rc` so the future is independently
/// spawnable. The stream stays in its entry; no table borrow crosses an await. A phase-aware
/// executor may restrict this task to one service per turn. Dropping or detaching the handle
/// wakes the task, which returns when it next observes the missing entry.
///
/// # Examples
///
/// ```
/// use std::rc::Rc;
///
/// use soma_resource::handle::CloseMode;
/// use soma_resource::io::Io;
/// use soma_resource::kind::Fd;
/// use soma_resource::pump;
/// use soma_resource::stream::Stream;
/// use tokio::task::{self, LocalSet};
///
/// async fn send(stream: Box<dyn Stream>) {
///     LocalSet::new()
///         .run_until(async move {
///             let io = Rc::new(Io::default());
///             let handle = io.open::<Fd>(stream);
///             let r = handle.reference();
///             let task = task::spawn_local(pump::pump(Rc::clone(&io), r));
///             io.write(r, b"hello");
///             let _ = handle
///                 .close(CloseMode::Drain)
///                 .await;
///             task.await
///                 .unwrap();
///         })
///         .await;
/// }
/// ```
pub async fn pump<K: ByteStream>(io: Rc<Io>, r: Ref<K>) {
    future::poll_fn(|cx| {
        // Step 0: a synchronous close releases the stream; a failure stops IO but retains ownership.
        let mut entries = io
            .entries
            .borrow_mut();
        let Some(entry) = entries.get_mut(r.key) else {
            return Poll::Ready(());
        };
        if entry
            .stream
            .is_none()
            || entry
                .failure
                .is_some()
        {
            return Poll::Ready(());
        }

        match service(entry, cx) {
            Poll::Pending => {
                entry.pump_waker = Some(
                    cx.waker()
                        .clone(),
                );
                return Poll::Pending;
            }
            Poll::Ready(Ok(())) => entry.finish(),
            Poll::Ready(Err(error)) => entry.fail(error),
        }
        if entry.owner_dropped {
            entries.remove(r.key);
        }
        Poll::Ready(())
    })
    .await;
}

/// Services intent in write/close/read order, without retaining any borrow across an await.
fn service(entry: &mut Entry, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
    use bytes::BufMut;
    use tokio::io::AsyncWrite;

    // Step 1: short writes leave their suffix queued for a later service.
    if entry.writable
        && !entry
            .outbox
            .is_empty()
    {
        let stream = entry
            .stream
            .as_mut()
            .expect("service requires a live stream");
        match poll_io::poll_write_buf(Pin::new(stream), cx, &mut entry.outbox) {
            Poll::Ready(Ok(0)) => return Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
            Poll::Ready(Ok(bytes)) => {
                entry.written_total += bytes as u64;
                entry.wake_progress();
                entry.wake_drained();
                if !entry
                    .outbox
                    .is_empty()
                {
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

    // Step 2: shutdown is a distinct state; polling it again after success could repeat side effects.
    if entry
        .outbox
        .is_empty()
    {
        match entry.close {
            Some(CloseMode::Drain) => return Poll::Ready(Ok(())),
            Some(CloseMode::ShutdownWrite) if !entry.write_shutdown => {
                let stream = entry
                    .stream
                    .as_mut()
                    .expect("service requires a live stream");
                match Pin::new(stream).poll_shutdown(cx) {
                    Poll::Ready(Ok(())) => entry.write_shutdown = true,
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
    if !entry.eof && (matches!(entry.read, ReadState::Wanted(_)) || entry.write_shutdown) {
        let stream = entry
            .stream
            .as_mut()
            .expect("service requires a live stream");
        entry
            .log
            .reserve(READ_QUANTUM);
        let mut limited = (&mut entry.log).limit(READ_QUANTUM);
        match poll_io::poll_read_buf(Pin::new(stream), cx, &mut limited) {
            Poll::Ready(Ok(0)) => {
                entry.eof = true;
                entry.complete_read(Read::Eof);
            }
            Poll::Ready(Ok(bytes)) => {
                entry.complete_read(Read::Data(bytes));
                if entry.write_shutdown {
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
    if entry.write_shutdown && entry.eof {
        return Poll::Ready(Ok(()));
    }
    Poll::Pending
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::io;
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    use std::pin::Pin;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Wake, Waker};
    use std::time::Duration;

    use bytes::BytesMut;
    use tokio::io::{
        self as tokio_io, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf,
    };
    use tokio::net::UnixStream;
    use tokio::task::{self, LocalSet};
    use tokio_test::io::{Builder, Mock};

    use crate::handle::CloseMode;
    use crate::io::{Io, Offset, Read};
    use crate::kind::{Fd, Pty};
    use crate::pump::{self, READ_QUANTUM};
    use crate::stream::Stream;

    impl Stream for DuplexStream {}
    impl Stream for Mock {}

    /// Polling without yielding makes same-turn guarantees observable before any pump can run.
    fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(Waker::noop()))
    }

    /// Wakers require shared thread-safe ownership, even for this single-threaded observation.
    #[derive(Default)]
    struct WakeCount(AtomicUsize);

    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn round_trip_retains_input_and_preserves_absolute_offsets() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));

                io.write(r, b"out");
                io.flushed(r)
                    .await
                    .unwrap();
                let mut output = [0; 3];
                peer.read_exact(&mut output)
                    .await
                    .unwrap();
                assert_eq!(&output, b"out");

                peer.write_all(b"first")
                    .await
                    .unwrap();
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(5)
                );
                let first_end = io.end(r);
                assert_eq!(
                    io.start(r)
                        .distance(first_end),
                    5
                );
                io.with_unread(r, io.start(r), |bytes| assert_eq!(bytes, b"first"));
                io.consume(
                    r,
                    io.start(r)
                        .advanced(2),
                );
                assert_eq!(io.end(r), first_end);
                io.with_unread(r, io.start(r), |bytes| assert_eq!(bytes, b"rst"));

                peer.write_all(b"next")
                    .await
                    .unwrap();
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(4)
                );
                assert_eq!(io.end(r), first_end.advanced(4));
                io.with_unread(r, first_end, |bytes| assert_eq!(bytes, b"next"));
                io.with_unread(
                    r,
                    io.end(r)
                        .advanced(10),
                    |bytes| assert!(bytes.is_empty()),
                );
                io.consume(
                    r,
                    io.end(r)
                        .advanced(10),
                );
                assert_eq!(io.start(r), io.end(r));
                io.consume(r, Offset::default());
                assert_eq!(io.end(r), first_end.advanced(4));
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn taken_input_allows_replies_and_restores_before_new_input_without_moving_offsets() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                peer.write_all(b"first")
                    .await
                    .unwrap();
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(5)
                );
                io.consume(
                    r,
                    io.start(r)
                        .advanced(2),
                );
                let start = io.start(r);
                let end = io.end(r);
                let input = io.take_unread(r);
                assert_eq!(&input[..], b"rst");
                assert_eq!(io.start(r), start);
                io.with_unread(r, start, |bytes| assert!(bytes.is_empty()));
                io.write(r, b"reply");
                io.restore_unread(r, input);
                assert_eq!(io.start(r), start);
                assert_eq!(io.end(r), end);

                let input = io.take_unread(r);
                peer.write_all(b"next")
                    .await
                    .unwrap();
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(4)
                );
                io.restore_unread(r, input);
                assert_eq!(io.start(r), start);
                assert_eq!(io.end(r), end.advanced(4));
                io.with_unread(r, start, |bytes| assert_eq!(bytes, b"rstnext"));
                let mut reply = [0; 5];
                peer.read_exact(&mut reply)
                    .await
                    .unwrap();
                assert_eq!(&reply, b"reply");

                let input = io.take_unread(r);
                drop(handle);
                assert!(
                    io.take_unread(r)
                        .is_empty()
                );
                io.restore_unread(r, input);
                assert_eq!(io.start(r), Offset::default());
                assert_eq!(io.end(r), Offset::default());
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn payload_sums_retained_and_queued_bytes_and_capacities_across_entries() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                assert_eq!(io.payload(), (0, 0));
                let (first_stream, _first_peer) = tokio_io::duplex(64);
                let (second_stream, _second_peer) = tokio_io::duplex(64);
                let first = io.open::<Fd>(Box::new(first_stream));
                let second = io.open::<Fd>(Box::new(second_stream));
                let mut first_input = BytesMut::with_capacity(16);
                first_input.extend_from_slice(b"first");
                let mut second_input = BytesMut::with_capacity(32);
                second_input.extend_from_slice(b"second");
                io.restore_unread(first.reference(), first_input);
                io.restore_unread(second.reference(), second_input);
                io.write(first.reference(), b"out");
                io.write(second.reference(), b"more");
                let (first_capacity, second_capacity) = {
                    let entries = io
                        .entries
                        .borrow();
                    let first_entry = entries
                        .get(
                            first
                                .reference()
                                .key,
                        )
                        .unwrap();
                    let second_entry = entries
                        .get(
                            second
                                .reference()
                                .key,
                        )
                        .unwrap();
                    (
                        16 + first_entry
                            .outbox
                            .capacity(),
                        32 + second_entry
                            .outbox
                            .capacity(),
                    )
                };
                assert_eq!(io.payload(), (18, first_capacity + second_capacity));
                drop(first);
                assert_eq!(io.payload(), (10, second_capacity));
                drop(second);
                assert_eq!(io.payload(), (0, 0));
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn data_precedes_eof_and_eof_is_persistent() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script
                    .read(b"first")
                    .read(b"last");
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));

                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(5)
                );
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(4)
                );
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Eof
                );
                let mut again = Box::pin(io.read(r));
                assert!(matches!(poll_once(again.as_mut()), Poll::Ready(Ok(Read::Eof))));
                io.with_unread(r, io.start(r), |bytes| assert_eq!(bytes, b"firstlast"));
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn no_wish_leaves_waiting_bytes_in_the_stream() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                peer.write_all(b"waiting")
                    .await
                    .unwrap();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                task::yield_now().await;

                assert_eq!(io.end(r), Offset::default());
                io.with_unread(r, io.start(r), |bytes| assert!(bytes.is_empty()));
                let mut detached = handle
                    .detach::<DuplexStream>()
                    .unwrap();
                let mut bytes = [0; 7];
                detached
                    .read_exact(&mut bytes)
                    .await
                    .unwrap();
                assert_eq!(&bytes, b"waiting");
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn dropped_read_preserves_its_wish_and_completion() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                let mut cancelled = Box::pin(io.read(r));
                assert!(poll_once(cancelled.as_mut()).is_pending());
                drop(cancelled);

                peer.write_all(b"retained")
                    .await
                    .unwrap();
                task::yield_now().await;
                let mut next = Box::pin(io.read(r));
                assert!(matches!(poll_once(next.as_mut()), Poll::Ready(Ok(Read::Data(8)))));
                io.with_unread(r, io.start(r), |bytes| assert_eq!(bytes, b"retained"));
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn latest_reader_replaces_the_waker_without_an_extra_pump_wake() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pump_wakes = Arc::new(WakeCount::default());
                let pump_waker = Waker::from(Arc::clone(&pump_wakes));
                let mut pumping = Box::pin(pump::pump(Rc::clone(&io), r));
                assert!(
                    pumping
                        .as_mut()
                        .poll(&mut Context::from_waker(&pump_waker))
                        .is_pending()
                );
                let first_wakes = Arc::new(WakeCount::default());
                let first_waker = Waker::from(Arc::clone(&first_wakes));
                let last_wakes = Arc::new(WakeCount::default());
                let last_waker = Waker::from(Arc::clone(&last_wakes));
                let mut first = Box::pin(io.read(r));
                let mut last = Box::pin(io.read(r));
                assert!(
                    first
                        .as_mut()
                        .poll(&mut Context::from_waker(&first_waker))
                        .is_pending()
                );
                assert!(
                    last.as_mut()
                        .poll(&mut Context::from_waker(&last_waker))
                        .is_pending()
                );
                assert_eq!(
                    pump_wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );

                peer.write_all(b"x")
                    .await
                    .unwrap();
                let pumping = task::spawn_local(pumping);
                task::yield_now().await;
                assert_eq!(
                    first_wakes
                        .0
                        .load(Ordering::Relaxed),
                    0
                );
                assert_eq!(
                    last_wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                assert!(matches!(poll_once(last.as_mut()), Poll::Ready(Ok(Read::Data(1)))));
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn short_writes_keep_the_suffix_and_release_watermarks_only_on_progress() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script
                    .write(b"ab")
                    .wait(Duration::from_millis(1))
                    .write(b"cd");
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                let r = handle.reference();
                io.write(r, b"abcd");
                let mut low = Box::pin(io.drained(r, 2));
                let mut lower = Box::pin(io.drained(r, 1));
                let mut flushed = Box::pin(io.flushed(r));
                assert!(poll_once(low.as_mut()).is_pending());
                assert!(poll_once(lower.as_mut()).is_pending());
                assert!(poll_once(flushed.as_mut()).is_pending());

                let mut pumping = Box::pin(pump::pump(Rc::clone(&io), r));
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert_eq!(io.pending_write(r), 2);
                assert!(matches!(poll_once(low.as_mut()), Poll::Ready(Ok(()))));
                assert!(poll_once(lower.as_mut()).is_pending());
                assert!(poll_once(flushed.as_mut()).is_pending());

                let pumping = task::spawn_local(pumping);
                lower
                    .await
                    .unwrap();
                flushed
                    .await
                    .unwrap();
                assert_eq!(io.pending_write(r), 0);
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn disabled_writes_stay_queued_until_reenabled_and_wake_the_pump() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                io.set_writable(r, false);
                io.write(r, b"queued");
                let wakes = Arc::new(WakeCount::default());
                let waker = Waker::from(Arc::clone(&wakes));
                let mut pumping = Box::pin(pump::pump(Rc::clone(&io), r));
                assert!(
                    pumping
                        .as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );
                assert_eq!(io.pending_write(r), 6);
                let mut output = [0; 6];
                let mut reading = Box::pin(peer.read_exact(&mut output));
                assert!(poll_once(reading.as_mut()).is_pending());

                io.set_writable(r, false);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    0
                );
                io.set_writable(r, true);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert_eq!(io.pending_write(r), 0);
                reading
                    .await
                    .unwrap();
                assert_eq!(&output, b"queued");
                drop(handle);
                io.set_writable(r, true);
                assert!(poll_once(pumping.as_mut()).is_ready());
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn written_counts_progress_since_first_poll_and_then_waits_for_the_next_write() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script
                    .write(b"old")
                    .write(b"ab")
                    .write(b"cd");
                script.write(b"next");
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                let r = handle.reference();
                let mut progress = Box::pin(io.written(r));
                let mut pumping = Box::pin(pump::pump(Rc::clone(&io), r));
                io.write(r, b"old");
                assert!(poll_once(pumping.as_mut()).is_pending());
                let wakes = Arc::new(WakeCount::default());
                let waker = Waker::from(Arc::clone(&wakes));
                assert!(
                    progress
                        .as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );
                assert!(
                    progress
                        .as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );

                io.write(r, b"ab");
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert_eq!(io.pending_write(r), 0);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                io.write(r, b"cd");
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert!(matches!(poll_once(progress.as_mut()), Poll::Ready(Ok(4))));

                let mut next = Box::pin(io.written(r));
                assert!(poll_once(next.as_mut()).is_pending());
                io.write(r, b"next");
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert!(matches!(poll_once(next.as_mut()), Poll::Ready(Ok(4))));
                drop(handle);
                assert!(poll_once(pumping.as_mut()).is_ready());
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn dropping_an_entry_wakes_its_write_progress_waiter_and_makes_the_reference_stale() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, _peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let mut progress = Box::pin(io.written(r));
                let wakes = Arc::new(WakeCount::default());
                let waker = Waker::from(Arc::clone(&wakes));
                assert!(
                    progress
                        .as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );
                drop(handle);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                assert_eq!(
                    progress
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
                assert_eq!(
                    io.written(r)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn discard_closes_on_first_poll_without_running_the_pump() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                io.write(r, b"unsent");
                let mut closing = Box::pin(handle.close(CloseMode::Discard));
                let Poll::Ready(outcome) = poll_once(closing.as_mut()) else {
                    panic!("Discard must not wait for the pump");
                };
                assert_eq!(outcome.unsent, 6);
                let mut byte = [0];
                let mut read = Box::pin(peer.read(&mut byte));
                assert!(matches!(poll_once(read.as_mut()), Poll::Ready(Ok(0))));
                assert!(!io.is_open(r));
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn drain_delivers_all_output_then_eof() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(2);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                io.write(r, b"all output");
                let mut closing = Box::pin(handle.close(CloseMode::Drain));
                assert!(poll_once(closing.as_mut()).is_pending());
                assert!(!io.is_open(r));
                io.write(r, b"ignored");
                let mut output = Vec::new();
                peer.read_to_end(&mut output)
                    .await
                    .unwrap();
                assert_eq!(output, b"all output");
                assert_eq!(
                    closing
                        .await
                        .unsent,
                    0
                );
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn shutdown_write_waits_for_peer_eof_and_retains_unsolicited_input() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                io.write(r, b"request");
                let mut closing = Box::pin(handle.close(CloseMode::ShutdownWrite));
                assert!(poll_once(closing.as_mut()).is_pending());
                let mut output = Vec::new();
                peer.read_to_end(&mut output)
                    .await
                    .unwrap();
                assert_eq!(output, b"request");
                assert!(poll_once(closing.as_mut()).is_pending());

                peer.write_all(b"response")
                    .await
                    .unwrap();
                task::yield_now().await;
                assert_eq!(
                    io.start(r)
                        .distance(io.end(r)),
                    8
                );
                io.with_unread(r, io.start(r), |bytes| assert_eq!(bytes, b"response"));
                assert!(poll_once(closing.as_mut()).is_pending());
                peer.shutdown()
                    .await
                    .unwrap();
                pumping
                    .await
                    .unwrap();
                // The pump reached EOF before the consumer took its pending data completion.
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(8)
                );
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Eof
                );
                assert_eq!(
                    closing
                        .await
                        .unsent,
                    0
                );
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn dropped_handle_closes_before_the_pump_runs_again() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                task::yield_now().await;
                io.write(r, b"discarded");
                drop(handle);

                let mut byte = [0];
                let mut reading = Box::pin(peer.read(&mut byte));
                assert!(matches!(poll_once(reading.as_mut()), Poll::Ready(Ok(0))));
                assert!(
                    !io.entries
                        .borrow()
                        .contains_key(r.key)
                );
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn detach_returns_a_live_stream_and_invalidates_the_old_generation() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let old = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), old));
                let mut detached = handle
                    .detach::<DuplexStream>()
                    .unwrap();
                detached
                    .write_all(b"live")
                    .await
                    .unwrap();
                let mut output = [0; 4];
                peer.read_exact(&mut output)
                    .await
                    .unwrap();
                assert_eq!(&output, b"live");

                let replacement = io.open::<Fd>(Box::new(detached));
                assert_ne!(replacement.reference(), old);
                assert!(io.is_open(replacement.reference()));
                assert!(!io.is_open(old));
                assert_eq!(
                    io.read(old)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
                drop(replacement);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    /// A descriptor-bearing stream exercises the control boundary without a production adapter.
    struct FdStream(UnixStream, Option<Mock>);

    impl AsyncRead for FdStream {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    impl AsyncWrite for FdStream {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
            if let Some(writer) = &mut self.1 {
                return Pin::new(writer).poll_write(cx, bytes);
            }
            Pin::new(&mut self.0).poll_write(cx, bytes)
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    impl Stream for FdStream {
        fn fd(&self) -> Option<BorrowedFd<'_>> {
            Some(
                self.0
                    .as_fd(),
            )
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn with_fd_borrows_the_live_descriptor_and_returns_none_after_close() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = UnixStream::pair().unwrap();
                let expected = stream.as_raw_fd();
                let handle = io.open::<Pty>(Box::new(FdStream(stream, None)));
                let r = handle.reference();
                assert_eq!(io.with_fd(r, |fd| fd.as_raw_fd()), Some(expected));
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                handle
                    .close(CloseMode::Discard)
                    .await;
                assert_eq!(io.with_fd(r, |fd| fd.as_raw_fd()), None);
                let mut byte = [0];
                assert_eq!(
                    peer.read(&mut byte)
                        .await
                        .unwrap(),
                    0
                );
                pumping
                    .await
                    .unwrap();

                let (stream, _) = tokio_io::duplex(64);
                let handle = io.open::<Pty>(Box::new(stream));
                assert_eq!(io.with_fd(handle.reference(), |fd| fd.as_raw_fd()), None);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stale_references_reject_waits_and_ignore_writes_and_log_operations() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, _peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = handle.reference();
                handle
                    .close(CloseMode::Discard)
                    .await;
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
                assert_eq!(
                    io.drained(r, 0)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
                io.write(r, b"ignored");
                io.consume(r, Offset::default().advanced(100));
                assert_eq!(io.pending_write(r), 0);
                assert_eq!(io.start(r), Offset::default());
                assert_eq!(io.end(r), Offset::default());
                io.with_unread(r, Offset::default(), |bytes| assert!(bytes.is_empty()));
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn write_failure_wakes_reader_and_write_waiters_and_reports_unsent_output() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script.write_error(io::Error::from_raw_os_error(32));
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                // Builder clones error actions; the mock must be their only remaining owner.
                drop(script);
                let r = handle.reference();
                io.write(r, b"unsent");
                let mut reading = Box::pin(io.read(r));
                let mut drained = Box::pin(io.drained(r, 0));
                let mut progress = Box::pin(io.written(r));
                let wakes = Arc::new(WakeCount::default());
                let waker = Waker::from(Arc::clone(&wakes));
                assert!(
                    progress
                        .as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );
                assert!(poll_once(reading.as_mut()).is_pending());
                assert!(poll_once(drained.as_mut()).is_pending());
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                pumping
                    .await
                    .unwrap();
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                assert_eq!(
                    progress
                        .await
                        .unwrap_err()
                        .raw_os_error(),
                    Some(32)
                );
                assert_eq!(
                    io.written(r)
                        .await
                        .unwrap_err()
                        .raw_os_error(),
                    Some(32)
                );
                assert_eq!(
                    reading
                        .await
                        .unwrap_err()
                        .raw_os_error(),
                    Some(32)
                );
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::BrokenPipe
                );
                assert_eq!(
                    drained
                        .await
                        .unwrap_err()
                        .raw_os_error(),
                    Some(32)
                );
                assert!(io.is_open(r));
                assert!(
                    handle
                        .detach::<Mock>()
                        .is_some()
                );

                let mut script = Builder::new();
                script.write_error(io::ErrorKind::BrokenPipe.into());
                let handle = io.open::<Fd>(Box::new(script.build()));
                drop(script);
                let r = handle.reference();
                io.write(r, b"unsent");
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                let outcome = handle
                    .close(CloseMode::Drain)
                    .await;
                assert_eq!(outcome.unsent, 6);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn failure_keeps_the_descriptor_until_the_handle_is_dropped() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script.write_error(io::ErrorKind::BrokenPipe.into());
                let (stream, mut peer) = UnixStream::pair().unwrap();
                let expected = stream.as_raw_fd();
                let io = Rc::new(Io::default());
                let handle = io.open::<Pty>(Box::new(FdStream(stream, Some(script.build()))));
                drop(script);
                let r = handle.reference();
                io.write(r, b"unsent");
                let mut pumping = Box::pin(pump::pump(Rc::clone(&io), r));
                assert!(poll_once(pumping.as_mut()).is_ready());
                assert!(io.is_open(r));
                assert_eq!(io.with_fd(r, |fd| fd.as_raw_fd()), Some(expected));
                let mut restarted = Box::pin(pump::pump(Rc::clone(&io), r));
                assert!(poll_once(restarted.as_mut()).is_ready());

                let mut byte = [0];
                let mut reading = Box::pin(peer.read(&mut byte));
                assert!(poll_once(reading.as_mut()).is_pending());
                drop(handle);
                assert_eq!(
                    reading
                        .await
                        .unwrap(),
                    0
                );
                assert_eq!(io.with_fd(r, |fd| fd.as_raw_fd()), None);
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn read_failure_is_retained_for_reads_and_drains() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script.read_error(io::ErrorKind::ConnectionReset.into());
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                drop(script);
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::ConnectionReset
                );
                assert_eq!(
                    io.drained(r, usize::MAX)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::ConnectionReset
                );
                assert_eq!(
                    handle
                        .close(CloseMode::ShutdownWrite)
                        .await
                        .unsent,
                    0
                );
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn interrupted_io_retries_on_a_later_poll() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script
                    .write_error(io::ErrorKind::Interrupted.into())
                    .write(b"out");
                script
                    .read_error(io::ErrorKind::Interrupted.into())
                    .read(b"in");
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                drop(script);
                let r = handle.reference();
                io.write(r, b"out");
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                assert_eq!(
                    io.read(r)
                        .await
                        .unwrap(),
                    Read::Data(2)
                );
                io.flushed(r)
                    .await
                    .unwrap();
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn each_read_is_limited_to_the_quantum_even_with_spare_capacity() {
        LocalSet::new()
            .run_until(async {
                let bytes = vec![b'x'; READ_QUANTUM * 3];
                let mut script = Builder::new();
                script.read(&bytes);
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                let r = handle.reference();
                let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                for _ in 0..3 {
                    assert_eq!(
                        io.read(r)
                            .await
                            .unwrap(),
                        Read::Data(READ_QUANTUM)
                    );
                }
                assert_eq!(
                    io.start(r)
                        .distance(io.end(r)),
                    bytes.len()
                );
                drop(handle);
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_graceful_closes_finish_and_remove_the_entry() {
        LocalSet::new()
            .run_until(async {
                for mode in [CloseMode::Drain, CloseMode::ShutdownWrite] {
                    for poll_first in [false, true] {
                        let io = Rc::new(Io::default());
                        let (stream, mut peer) = tokio_io::duplex(2);
                        let handle = io.open::<Fd>(Box::new(stream));
                        let r = handle.reference();
                        let pumping = task::spawn_local(pump::pump(Rc::clone(&io), r));
                        io.write(r, b"tail");
                        let mut closing = Box::pin(handle.close(mode));
                        if poll_first {
                            assert!(poll_once(closing.as_mut()).is_pending());
                        }
                        drop(closing);
                        assert!(!io.is_open(r));
                        let mut output = Vec::new();
                        peer.read_to_end(&mut output)
                            .await
                            .unwrap();
                        assert_eq!(output, b"tail");
                        peer.shutdown()
                            .await
                            .unwrap();
                        pumping
                            .await
                            .unwrap();
                        assert!(
                            !io.entries
                                .borrow()
                                .contains_key(r.key)
                        );
                    }
                }
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_closer_removes_the_entry_on_failure_too() {
        LocalSet::new()
            .run_until(async {
                let mut script = Builder::new();
                script.write_error(io::ErrorKind::BrokenPipe.into());
                let io = Rc::new(Io::default());
                let handle = io.open::<Fd>(Box::new(script.build()));
                drop(script);
                let r = handle.reference();
                io.write(r, b"unsent");
                drop(handle.close(CloseMode::Drain));
                task::spawn_local(pump::pump(Rc::clone(&io), r))
                    .await
                    .unwrap();
                assert!(
                    !io.entries
                        .borrow()
                        .contains_key(r.key)
                );
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn handle_does_not_keep_its_table_alive() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let weak = Rc::downgrade(&io);
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                assert!(Rc::ptr_eq(
                    &handle
                        .io()
                        .unwrap(),
                    &io
                ));
                drop(io);
                assert!(
                    handle
                        .io()
                        .is_none()
                );
                assert!(
                    weak.upgrade()
                        .is_none()
                );
                assert_eq!(
                    handle
                        .close(CloseMode::Drain)
                        .await
                        .unsent,
                    0
                );
                let mut byte = [0];
                assert_eq!(
                    peer.read(&mut byte)
                        .await
                        .unwrap(),
                    0
                );
            })
            .await;
    }
}
