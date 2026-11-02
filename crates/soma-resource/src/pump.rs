use std::future;
use std::task::Poll;

use crate::kind::ByteStream;
use crate::port::Port;

impl<K: ByteStream> Port<K> {
    /// Drives this stream, performing at most one write and one read per poll.
    ///
    /// The task owns its port, which shares the table with the role root through `Rc`, so the
    /// future is independently spawnable. The stream stays in its entry; no table borrow crosses an
    /// await. A phase-aware executor may restrict this task to one service per turn. Dropping or
    /// detaching the handle wakes the task, which returns when it next observes the missing entry.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::rc::Rc;
    ///
    /// use soma_resource::handle::CloseMode;
    /// use soma_resource::io::Io;
    /// use soma_resource::kind::Fd;
    /// use soma_resource::stream::Stream;
    /// use tokio::task::{self, LocalSet};
    ///
    /// async fn send(stream: Box<dyn Stream>) {
    ///     LocalSet::new()
    ///         .run_until(async move {
    ///             let io = Rc::new(Io::default());
    ///             let handle = io.open::<Fd>(stream);
    ///             let port = io.port(handle.reference());
    ///             let task = task::spawn_local(
    ///                 port.clone()
    ///                     .pump(),
    ///             );
    ///             port.write(b"hello");
    ///             let _ = handle
    ///                 .close(CloseMode::Drain)
    ///                 .await;
    ///             task.await
    ///                 .unwrap();
    ///         })
    ///         .await;
    /// }
    /// ```
    pub async fn pump(self) {
        let key = self
            .reference()
            .key();
        future::poll_fn(|cx| {
            // Step 0: a synchronous close releases the stream; a failure stops IO but retains ownership.
            let mut entries = self
                .io()
                .entries
                .borrow_mut();
            let Some(entry) = entries.get_mut(key) else {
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

            match entry.service(cx) {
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
                entries.remove(key);
            }
            Poll::Ready(())
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    use std::pin::Pin;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Wake, Waker};
    use std::time::Duration;
    use std::{io, ptr};

    use bytes::BytesMut;
    use tokio::io::{
        self as tokio_io, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf,
    };
    use tokio::net::UnixStream;
    use tokio::task::{self, LocalSet};
    use tokio_test::io::{Builder, Mock};

    use crate::entry::READ_QUANTUM;
    use crate::handle::CloseMode;
    use crate::io::Io;
    use crate::kind::{Fd, Pty};
    use crate::port::{Offset, Read};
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );

                r.write(b"out");
                r.flushed()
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
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(5)
                );
                let first_end = r.end();
                assert_eq!(
                    r.start()
                        .distance(first_end),
                    5
                );
                r.with_unread(r.start(), |bytes| assert_eq!(bytes, b"first"));
                r.consume(
                    r.start()
                        .advanced(2),
                );
                assert_eq!(r.end(), first_end);
                r.with_unread(r.start(), |bytes| assert_eq!(bytes, b"rst"));

                peer.write_all(b"next")
                    .await
                    .unwrap();
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(4)
                );
                assert_eq!(r.end(), first_end.advanced(4));
                r.with_unread(first_end, |bytes| assert_eq!(bytes, b"next"));
                r.with_unread(
                    r.end()
                        .advanced(10),
                    |bytes| assert!(bytes.is_empty()),
                );
                r.consume(
                    r.end()
                        .advanced(10),
                );
                assert_eq!(r.start(), r.end());
                r.consume(Offset::default());
                assert_eq!(r.end(), first_end.advanced(4));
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                peer.write_all(b"first")
                    .await
                    .unwrap();
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(5)
                );
                r.consume(
                    r.start()
                        .advanced(2),
                );
                let start = r.start();
                let end = r.end();
                let input = r.take_unread();
                assert_eq!(&input[..], b"rst");
                assert_eq!(r.start(), start);
                r.with_unread(start, |bytes| assert!(bytes.is_empty()));
                r.write(b"reply");
                r.restore_unread(input);
                assert_eq!(r.start(), start);
                assert_eq!(r.end(), end);

                let input = r.take_unread();
                peer.write_all(b"next")
                    .await
                    .unwrap();
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(4)
                );
                r.restore_unread(input);
                assert_eq!(r.start(), start);
                assert_eq!(r.end(), end.advanced(4));
                r.with_unread(start, |bytes| assert_eq!(bytes, b"rstnext"));
                let mut reply = [0; 5];
                peer.read_exact(&mut reply)
                    .await
                    .unwrap();
                assert_eq!(&reply, b"reply");

                let input = r.take_unread();
                drop(handle);
                assert!(
                    r.take_unread()
                        .is_empty()
                );
                r.restore_unread(input);
                assert_eq!(r.start(), Offset::default());
                assert_eq!(r.end(), Offset::default());
                pumping
                    .await
                    .unwrap();
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn decode_takes_complete_frames_in_place_and_keeps_the_partial_tail() {
        use tokio_util::codec::AnyDelimiterCodec;

        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(64);
                let handle = io.open::<Fd>(Box::new(stream));
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                peer.write_all(b"one\n\xfftwo\npart")
                    .await
                    .unwrap();
                let read = r
                    .read()
                    .await
                    .unwrap();
                assert_eq!(read, Read::Data(13));
                let start = r.start();
                let mut codec = AnyDelimiterCodec::new(b"\n".to_vec(), Vec::new());

                // Step 1: each frame advances the absolute start by its bytes and delimiter.
                let first = r
                    .decode(&mut codec)
                    .unwrap()
                    .unwrap();
                assert_eq!(&first[..], b"one");
                assert_eq!(r.start(), start.advanced(4));
                let second = r
                    .decode(&mut codec)
                    .unwrap()
                    .unwrap();
                assert_eq!(&second[..], b"\xfftwo");

                // Step 2: a partial tail stays retained, and its storage is not released.
                assert!(
                    r.decode(&mut codec)
                        .unwrap()
                        .is_none()
                );
                assert_eq!(r.start(), start.advanced(9));
                r.release_consumed_input();
                r.with_unread(r.start(), |bytes| assert_eq!(bytes, b"part"));

                // Step 3: once consumed, the idle reader holds no input storage.
                r.consume(r.end());
                r.release_consumed_input();
                assert_eq!(io.payload(), (0, 0));
                drop(handle);
                assert!(
                    r.decode(&mut codec)
                        .unwrap()
                        .is_none()
                );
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
                io.port(first.reference())
                    .restore_unread(first_input);
                io.port(second.reference())
                    .restore_unread(second_input);
                io.port(first.reference())
                    .write(b"out");
                io.port(second.reference())
                    .write(b"more");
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

    /// Given output the stream accepts in full, when the queue drains, then its storage is released; a census
    /// otherwise sees the drained queue's capacity change with every later write and never settles.
    #[tokio::test(flavor = "current_thread")]
    async fn a_drained_output_queue_releases_its_storage() {
        LocalSet::new()
            .run_until(async {
                let io = Rc::new(Io::default());
                let (stream, mut peer) = tokio_io::duplex(4096);
                let handle = io.open::<Fd>(Box::new(stream));
                let port = io.port(handle.reference());
                let pumping = task::spawn_local(
                    port.clone()
                        .pump(),
                );
                // Differing sizes make `BytesMut` reallocate rather than reuse the consumed prefix.
                for size in [100, 333, 50] {
                    port.write(&vec![b'x'; size]);
                    port.flushed()
                        .await
                        .unwrap();
                    assert_eq!(io.payload(), (0, 0), "after a {size}-byte write");
                    let mut output = vec![0; size];
                    peer.read_exact(&mut output)
                        .await
                        .unwrap();
                }
                drop(handle);
                pumping
                    .await
                    .unwrap();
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );

                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(5)
                );
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(4)
                );
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Eof
                );
                let mut again = Box::pin(r.read());
                assert!(matches!(poll_once(again.as_mut()), Poll::Ready(Ok(Read::Eof))));
                r.with_unread(r.start(), |bytes| assert_eq!(bytes, b"firstlast"));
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
                let r = io.port(handle.reference());
                peer.write_all(b"waiting")
                    .await
                    .unwrap();
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                task::yield_now().await;

                assert_eq!(r.end(), Offset::default());
                r.with_unread(r.start(), |bytes| assert!(bytes.is_empty()));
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                let mut cancelled = Box::pin(r.read());
                assert!(poll_once(cancelled.as_mut()).is_pending());
                drop(cancelled);

                peer.write_all(b"retained")
                    .await
                    .unwrap();
                task::yield_now().await;
                let mut next = Box::pin(r.read());
                assert!(matches!(poll_once(next.as_mut()), Poll::Ready(Ok(Read::Data(8)))));
                r.with_unread(r.start(), |bytes| assert_eq!(bytes, b"retained"));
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
                let r = io.port(handle.reference());
                let pump_wakes = Arc::new(WakeCount::default());
                let pump_waker = Waker::from(Arc::clone(&pump_wakes));
                let mut pumping = Box::pin(
                    r.clone()
                        .pump(),
                );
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
                let mut first = Box::pin(r.read());
                let mut last = Box::pin(r.read());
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
                let r = io.port(handle.reference());
                r.write(b"abcd");
                let mut low = Box::pin(r.drained(2));
                let mut lower = Box::pin(r.drained(1));
                let mut flushed = Box::pin(r.flushed());
                assert!(poll_once(low.as_mut()).is_pending());
                assert!(poll_once(lower.as_mut()).is_pending());
                assert!(poll_once(flushed.as_mut()).is_pending());

                let mut pumping = Box::pin(
                    r.clone()
                        .pump(),
                );
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert_eq!(r.pending_write(), 2);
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
                assert_eq!(r.pending_write(), 0);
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
                let r = io.port(handle.reference());
                r.set_writable(false);
                r.write(b"queued");
                let wakes = Arc::new(WakeCount::default());
                let waker = Waker::from(Arc::clone(&wakes));
                let mut pumping = Box::pin(
                    r.clone()
                        .pump(),
                );
                assert!(
                    pumping
                        .as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );
                assert_eq!(r.pending_write(), 6);
                let mut output = [0; 6];
                let mut reading = Box::pin(peer.read_exact(&mut output));
                assert!(poll_once(reading.as_mut()).is_pending());

                r.set_writable(false);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    0
                );
                r.set_writable(true);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert_eq!(r.pending_write(), 0);
                reading
                    .await
                    .unwrap();
                assert_eq!(&output, b"queued");
                drop(handle);
                r.set_writable(true);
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
                let r = io.port(handle.reference());
                let mut progress = Box::pin(r.written());
                let mut pumping = Box::pin(
                    r.clone()
                        .pump(),
                );
                r.write(b"old");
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

                r.write(b"ab");
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert_eq!(r.pending_write(), 0);
                assert_eq!(
                    wakes
                        .0
                        .load(Ordering::Relaxed),
                    1
                );
                r.write(b"cd");
                assert!(poll_once(pumping.as_mut()).is_pending());
                assert!(matches!(poll_once(progress.as_mut()), Poll::Ready(Ok(4))));

                let mut next = Box::pin(r.written());
                assert!(poll_once(next.as_mut()).is_pending());
                r.write(b"next");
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
                let r = io.port(handle.reference());
                let mut progress = Box::pin(r.written());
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
                    r.written()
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                r.write(b"unsent");
                let mut closing = Box::pin(handle.close(CloseMode::Discard));
                let Poll::Ready(outcome) = poll_once(closing.as_mut()) else {
                    panic!("Discard must not wait for the pump");
                };
                assert_eq!(outcome.unsent, 6);
                let mut byte = [0];
                let mut read = Box::pin(peer.read(&mut byte));
                assert!(matches!(poll_once(read.as_mut()), Poll::Ready(Ok(0))));
                assert!(!r.is_open());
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                r.write(b"all output");
                let mut closing = Box::pin(handle.close(CloseMode::Drain));
                assert!(poll_once(closing.as_mut()).is_pending());
                assert!(!r.is_open());
                r.write(b"ignored");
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                r.write(b"request");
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
                    r.start()
                        .distance(r.end()),
                    8
                );
                r.with_unread(r.start(), |bytes| assert_eq!(bytes, b"response"));
                assert!(poll_once(closing.as_mut()).is_pending());
                peer.shutdown()
                    .await
                    .unwrap();
                pumping
                    .await
                    .unwrap();
                // The pump reached EOF before the consumer took its pending data completion.
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(8)
                );
                assert_eq!(
                    r.read()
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                task::yield_now().await;
                r.write(b"discarded");
                drop(handle);

                let mut byte = [0];
                let mut reading = Box::pin(peer.read(&mut byte));
                assert!(matches!(poll_once(reading.as_mut()), Poll::Ready(Ok(0))));
                assert!(
                    !io.entries
                        .borrow()
                        .contains_key(
                            r.reference()
                                .key()
                        )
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
                let old = io.port(handle.reference());
                let pumping = task::spawn_local(
                    old.clone()
                        .pump(),
                );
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
                assert_ne!(replacement.reference(), old.reference());
                assert!(
                    io.port(replacement.reference())
                        .is_open()
                );
                assert!(!old.is_open());
                assert_eq!(
                    old.read()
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
                let r = io.port(handle.reference());
                assert_eq!(r.with_fd(|fd| fd.as_raw_fd()), Some(expected));
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                handle
                    .close(CloseMode::Discard)
                    .await;
                assert_eq!(r.with_fd(|fd| fd.as_raw_fd()), None);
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
                assert_eq!(
                    io.port(handle.reference())
                        .with_fd(|fd| fd.as_raw_fd()),
                    None
                );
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
                let r = io.port(handle.reference());
                handle
                    .close(CloseMode::Discard)
                    .await;
                assert_eq!(
                    r.read()
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
                assert_eq!(
                    r.drained(0)
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::NotConnected
                );
                r.write(b"ignored");
                r.consume(Offset::default().advanced(100));
                assert_eq!(r.pending_write(), 0);
                assert_eq!(r.start(), Offset::default());
                assert_eq!(r.end(), Offset::default());
                r.with_unread(Offset::default(), |bytes| assert!(bytes.is_empty()));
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
                let r = io.port(handle.reference());
                r.write(b"unsent");
                let mut reading = Box::pin(r.read());
                let mut drained = Box::pin(r.drained(0));
                let mut progress = Box::pin(r.written());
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
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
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
                    r.written()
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
                    r.read()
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
                assert!(r.is_open());
                assert!(
                    handle
                        .detach::<Mock>()
                        .is_some()
                );

                let mut script = Builder::new();
                script.write_error(io::ErrorKind::BrokenPipe.into());
                let handle = io.open::<Fd>(Box::new(script.build()));
                drop(script);
                let r = io.port(handle.reference());
                r.write(b"unsent");
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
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
                let r = io.port(handle.reference());
                r.write(b"unsent");
                let mut pumping = Box::pin(
                    r.clone()
                        .pump(),
                );
                assert!(poll_once(pumping.as_mut()).is_ready());
                assert!(r.is_open());
                assert_eq!(r.with_fd(|fd| fd.as_raw_fd()), Some(expected));
                let mut restarted = Box::pin(
                    r.clone()
                        .pump(),
                );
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
                assert_eq!(r.with_fd(|fd| fd.as_raw_fd()), None);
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                assert_eq!(
                    r.read()
                        .await
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::ConnectionReset
                );
                assert_eq!(
                    r.drained(usize::MAX)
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
                let r = io.port(handle.reference());
                r.write(b"out");
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                assert_eq!(
                    r.read()
                        .await
                        .unwrap(),
                    Read::Data(2)
                );
                r.flushed()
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
                let r = io.port(handle.reference());
                let pumping = task::spawn_local(
                    r.clone()
                        .pump(),
                );
                for _ in 0..3 {
                    assert_eq!(
                        r.read()
                            .await
                            .unwrap(),
                        Read::Data(READ_QUANTUM)
                    );
                }
                assert_eq!(
                    r.start()
                        .distance(r.end()),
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
                        let r = io.port(handle.reference());
                        let pumping = task::spawn_local(
                            r.clone()
                                .pump(),
                        );
                        r.write(b"tail");
                        let mut closing = Box::pin(handle.close(mode));
                        if poll_first {
                            assert!(poll_once(closing.as_mut()).is_pending());
                        }
                        drop(closing);
                        assert!(!r.is_open());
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
                                .contains_key(
                                    r.reference()
                                        .key()
                                )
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
                let r = io.port(handle.reference());
                r.write(b"unsent");
                drop(handle.close(CloseMode::Drain));
                task::spawn_local(
                    r.clone()
                        .pump(),
                )
                .await
                .unwrap();
                assert!(
                    !io.entries
                        .borrow()
                        .contains_key(
                            r.reference()
                                .key()
                        )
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
                assert!(ptr::eq(
                    handle
                        .port()
                        .unwrap()
                        .io(),
                    &*io
                ));
                drop(io);
                assert!(
                    handle
                        .port()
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
