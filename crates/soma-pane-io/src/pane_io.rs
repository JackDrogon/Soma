//! Pane-owned byte streams and modular consumer positions; parsing and lifecycle policy stay with callers.

use std::collections::VecDeque;
use std::os::fd::BorrowedFd;

use bytes::BytesMut;
use soma_cell::geometry::Size;
use soma_platform::osdep_linux;
use soma_resource::handle::{Handle, Ref};
use soma_resource::kind::{Fd, Pty};
use soma_resource_probe::recorder::imp;
use soma_turn::condition::{CondRef, Conditions};
use soma_turn::scope::Scope;

use crate::pane_buffer_offset::PaneBufferOffset;
use crate::pane_resizes::PaneResize;
use crate::pane_stream::PaneStream;

/// Raw PTY/pipe ownership retained in the same companion slot as pane process state.
pub struct PaneIo {
    /// PTY ownership and task cancellation, if the pane has a terminal stream.
    pty: Option<PaneStream<Pty>>,
    /// Whether maintenance permits the next PTY read.
    reads_wanted: bool,
    /// Absolute consumed-byte position of the parser.
    offset: PaneBufferOffset,
    /// Absolute position of the first buffered PTY byte.
    base_offset: usize,
    /// Cell-size transitions queued by the model before its dimensions are committed.
    resizes: PaneResizes,
    /// Number of nonempty output parses, not PTY reads.
    output_generation: u64,
    /// Unix seconds recorded when the parser takes unconsumed PTY output.
    last_output_time: i64,
    /// Pipe-pane stream ownership, independent of the PTY.
    pipe: Option<PaneStream<Fd>>,
    /// Whether the pipe child's output is forwarded to the pane (`-I`).
    pipe_reads: bool,
    /// Absolute consumed-byte position of the pipe output consumer.
    pipe_offset: PaneBufferOffset,
}

/// Unstarted streams whose pane has passed its lifecycle open gate.
pub struct StreamsToStart<'a> {
    /// PTY reference, read condition and cancellation scope for its pump and session.
    pub pty: Option<(Ref<Pty>, CondRef, &'a mut Scope)>,
    /// Pipe reference, read-direction flag and cancellation scope for its tasks.
    pub pipe: Option<(Ref<Fd>, bool, &'a mut Scope)>,
}

/// PTY size transitions, including the intermediate resize needed when a batch returns to its start.
/// Owns the pending `struct window_pane_resize` equivalents for one pane; enqueuing changes no PTY state.
#[derive(Default)]
struct PaneResizes {
    pending: VecDeque<PaneResize>,
}

impl PaneResizes {
    fn push(&mut self, resize: PaneResize) {
        self.pending
            .push_back(resize);
    }

    fn is_empty(&self) -> bool {
        self.pending
            .is_empty()
    }

    fn iter(&self) -> impl Iterator<Item = &PaneResize> {
        self.pending
            .iter()
    }

    fn clear(&mut self) {
        self.pending
            .clear();
    }

    /// Coalesces pending transitions as in `server_client_check_pane_resize()` in `server-client.c`.
    /// Returns `None` for an empty queue. A batch returning to its initial size first yields
    /// the penultimate transition and retains the last, with `true` requesting a 10 ms follow-up.
    fn take_next(&mut self) -> Option<(PaneResize, bool)> {
        let first = self
            .pending
            .front()
            .copied()?;
        if self
            .pending
            .len()
            == 1
        {
            let resize = self
                .pending
                .pop_front()
                .expect("pending resize disappeared");
            return Some((resize, false));
        }

        let last = self
            .pending
            .back()
            .copied()
            .expect("pending resize disappeared");
        if last.size() != first.old_size() {
            self.pending
                .clear();
            return Some((last, false));
        }

        let previous = self.pending[self
            .pending
            .len()
            - 2];
        self.pending
            .clear();
        self.pending
            .push_back(last);
        Some((previous, true))
    }
}

impl Default for PaneIo {
    fn default() -> Self {
        Self {
            pty: None,
            reads_wanted: true,
            offset: PaneBufferOffset::new(0),
            base_offset: 0,
            resizes: PaneResizes::default(),
            output_generation: 0,
            last_output_time: 0,
            pipe: None,
            pipe_reads: false,
            pipe_offset: PaneBufferOffset::new(0),
        }
    }
}

impl PaneIo {
    /// Queues the model's old/new transition before the caller commits its cell size.
    pub fn queue_resize(&mut self, resize: PaneResize) {
        self.resizes
            .push(resize);
    }

    /// Whether this pane has a size transition waiting for the PTY.
    #[inline]
    pub fn has_pending_resizes(&self) -> bool {
        !self
            .resizes
            .is_empty()
    }

    /// Iterates over pending PTY size transitions in arrival order.
    #[inline]
    pub fn pending_resizes(&self) -> impl Iterator<Item = &PaneResize> {
        self.resizes
            .iter()
    }

    /// Discards all pending PTY size transitions.
    #[inline]
    pub fn clear_pending_resizes(&mut self) {
        self.resizes
            .clear();
    }

    /// Returns the next PTY size and whether the final resize needs a follow-up check after 10 ms.
    pub fn take_pending_resize(&mut self) -> Option<(PaneResize, bool)> {
        self.resizes
            .take_next()
    }

    /// Number of nonempty output parses, independent of PTY read boundaries.
    pub fn output_generation(&self) -> u64 {
        self.output_generation
    }

    /// Unix seconds of the last output timestamp; zero means no output has been recorded.
    pub fn last_output_time(&self) -> i64 {
        self.last_output_time
    }

    /// A PTY read produced bytes (C `window_pane_read_callback` stamps the time).
    pub fn record_output_time(&mut self, now: i64) {
        self.last_output_time = now;
    }

    /// One parse of new output (C `input_parse_buffer` bumps the generation).
    pub fn bump_output_generation(&mut self) {
        self.output_generation += 1;
    }

    /// Sends a size transition to the PTY, doing nothing when the pane has no descriptor.
    /// Port of `window_pane_send_resize()`; the caller supplies cell dimensions, pixels and public pane number.
    /// An ioctl error is fatal rather than returned, matching the fixed Linux upstream path.
    pub fn send_resize(&self, pane_id: u32, size: Size, pixels: Size) {
        self.with_pty_fd(|fd| {
            soma_log::log_debug!(
                "window_pane_send_resize: %{} resize to {},{}",
                pane_id,
                size.width,
                size.height
            );
            let cells = (size.width, size.height);
            let cell_pixels = (pixels.width, pixels.height);
            if let Err(error) = osdep_linux::set_terminal_size(fd, cells, cell_pixels) {
                soma_log::fatal!(error, "ioctl failed");
            }
        });
    }

    /// Allocates the read condition next to the new PTY; callers retire the previous stream first.
    pub fn install_pty(&mut self, handle: Handle<Pty>, gates: &Conditions) {
        self.pty = Some(PaneStream::new(handle, Some(gates.insert())));
        self.reads_wanted = true;
    }

    /// Removes the read condition and transfers ownership for closure outside the companion borrow.
    pub fn take_pty(&mut self, gates: &Conditions) -> Option<PaneStream<Pty>> {
        let pty = self
            .pty
            .take()?;
        let gate = pty
            .read_gate()
            .expect("PTY streams have a read condition");
        gates.remove(gate);
        Some(pty)
    }

    /// Parser's modular absolute byte position in this pane's current output stream.
    pub fn output_offset(&self) -> &PaneBufferOffset {
        &self.offset
    }

    /// Exclusive parser position for advancing consumption after processing the corresponding bytes.
    pub fn output_offset_mut(&mut self) -> &mut PaneBufferOffset {
        &mut self.offset
    }

    /// Modular absolute byte position of the first buffered PTY byte.
    pub fn base_offset(&self) -> usize {
        self.base_offset
    }

    /// Commits the buffer's new modular byte origin after the caller drains a consumed prefix.
    pub fn set_base_offset(&mut self, offset: usize) {
        self.base_offset = offset;
    }

    /// Pipe consumer's modular absolute byte position in the same stream as the parser.
    pub fn pipe_offset(&self) -> &PaneBufferOffset {
        &self.pipe_offset
    }

    /// Starts piping from the current output position (C `cmd_pipe_pane_exec`).
    pub fn start_pipe(&mut self, handle: Handle<Fd>, reads: bool, writes: bool) {
        self.pipe_offset = self.offset;
        if !writes && let Some(io) = handle.io() {
            io.set_writable(handle.reference(), false);
        }
        self.pipe = Some(PaneStream::new(handle, None));
        self.pipe_reads = reads;
    }

    /// Respawn starts the pane, buffer base and pipe at the beginning of the new output.
    pub fn reset_output_offsets(&mut self) {
        self.offset
            .set_used(0);
        self.base_offset = 0;
        self.pipe_offset
            .set_used(0);
    }

    /// Transfers pipe ownership for closure outside the companion borrow.
    pub fn take_pipe(&mut self) -> Option<PaneStream<Fd>> {
        self.pipe
            .take()
    }

    /// Marks each installed stream started once, lending its scope to the caller's task starter.
    pub fn streams_to_start(&mut self) -> StreamsToStart<'_> {
        let pty = self
            .pty
            .as_mut()
            .and_then(|pty| {
                let gate = pty
                    .read_gate()
                    .expect("PTY streams have a read condition");
                pty.start()
                    .map(|(r, tasks)| (r, gate, tasks))
            });
        let pipe_reads = self.pipe_reads;
        let pipe = self
            .pipe
            .as_mut()
            .and_then(|pipe| {
                pipe.start()
                    .map(|(r, tasks)| (r, pipe_reads, tasks))
            });
        StreamsToStart {
            pty,
            pipe,
        }
    }

    /// Borrows the PTY descriptor only within a synchronous control operation.
    /// The callback must not reenter the resource table or drop a stream handle.
    pub fn with_pty_fd<R>(&self, f: impl FnOnce(BorrowedFd<'_>) -> R) -> Option<R> {
        let pty = self
            .pty
            .as_ref()?;
        pty.io()?
            .with_fd(pty.reference(), f)
    }

    /// Whether the installed PTY still has an open entry in its resource table.
    pub fn has_live_pty(&self) -> bool {
        let Some(pty) = &self.pty else {
            return false;
        };
        pty.io()
            .is_some_and(|io| io.is_open(pty.reference()))
    }

    /// Whether the installed pipe still has an open entry in its resource table.
    pub fn has_live_pipe(&self) -> bool {
        let Some(pipe) = &self.pipe else {
            return false;
        };
        pipe.io()
            .is_some_and(|io| io.is_open(pipe.reference()))
    }

    /// Non-owning reference to the pane's PTY, if installed.
    pub fn pty(&self) -> Option<Ref<Pty>> {
        self.pty
            .as_ref()
            .map(PaneStream::reference)
    }

    /// Non-owning reference to the pipe-pane stream, independent of the PTY.
    pub fn pipe(&self) -> Option<Ref<Fd>> {
        self.pipe
            .as_ref()
            .map(PaneStream::reference)
    }

    /// The read condition lives exactly as long as the installed PTY stream.
    pub fn read_gate(&self) -> Option<CondRef> {
        self.pty
            .as_ref()?
            .read_gate()
    }

    /// Borrows the whole retained PTY log, or an empty slice without a PTY.
    /// The callback must not reenter the resource table or drop a stream handle.
    pub fn with_ingress<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        let Some(pty) = &self.pty else {
            return f(&[]);
        };
        let Some(io) = pty.io() else {
            return f(&[]);
        };
        let r = pty.reference();
        io.with_unread(r, io.start(r), f)
    }

    /// Length of the PTY ingress still held for the slowest consumer.
    pub fn input_len(&self) -> usize {
        let Some(pty) = &self.pty else {
            return 0;
        };
        let Some(io) = pty.io() else {
            return 0;
        };
        let r = pty.reference();
        io.start(r)
            .distance(io.end(r))
    }

    /// Consumes a prepared PTY-log prefix when a stream exists; the caller updates modular offsets.
    pub fn drain_input(&mut self, length: usize) {
        let Some(pty) = &self.pty else {
            return;
        };
        let Some(io) = pty.io() else {
            return;
        };
        let r = pty.reference();
        io.consume(
            r,
            io.start(r)
                .advanced(length),
        );
    }

    /// Whether maintenance permits the PTY session to request its next read.
    pub fn reads_wanted(&self) -> bool {
        self.reads_wanted
    }

    /// Sets backpressure state; callers notify the read condition after opening the gate.
    pub fn set_reads_wanted(&mut self, wanted: bool) {
        self.reads_wanted = wanted;
    }

    /// Moves retained PTY input out so parsing may write back into the same resource table.
    pub fn take_unread(&mut self) -> BytesMut {
        let Some(pty) = &self.pty else {
            return BytesMut::new();
        };
        let Some(io) = pty.io() else {
            return BytesMut::new();
        };
        io.take_unread(pty.reference())
    }

    /// Restores taken input ahead of bytes read meanwhile, leaving modular offsets unchanged.
    pub fn restore_unread(&mut self, taken: BytesMut) {
        let Some(pty) = &self.pty else {
            return;
        };
        if let Some(io) = pty.io() {
            io.restore_unread(pty.reference(), taken);
        }
    }

    /// Queue bytes for the pane PTY.
    /// Does nothing without a stream; writes enqueue and wake the pump, not synchronous PTY I/O.
    pub fn write(&mut self, bytes: &[u8]) {
        let Some(pty) = &self.pty else {
            return;
        };
        if let Some(io) = pty.io() {
            io.write(pty.reference(), bytes);
        }
    }

    /// Bytes queued for the pipe-pane child but not yet written.
    pub fn pipe_queue(&self) -> usize {
        let Some(pipe) = &self.pipe else {
            return 0;
        };
        let Some(io) = pipe.io() else {
            return 0;
        };
        io.pending_write(pipe.reference())
    }

    /// Port of `window_pane_get_new_data()`: the PTY output after a consumer's position, empty when it is
    /// fully consumed or the pane has no stream. The callback must not reenter the resource table.
    pub fn with_new_data<R>(&self, offset: PaneBufferOffset, f: impl FnOnce(&[u8]) -> R) -> R {
        self.with_ingress(|ingress| f(offset.unread_in(self.base_offset, ingress)))
    }

    /// Unread output in tmux's modular accounting, without advancing the consumer; unlike `with_new_data`, not
    /// clamped, so the consumer must describe this pane's current buffer.
    pub fn unread_len(&self, offset: PaneBufferOffset) -> usize {
        offset.unread_len(self.base_offset, self.input_len())
    }

    /// Queues the pipe consumer's unread PTY bytes when both streams exist, leaving ingress/offsets intact.
    /// The caller advances the pipe offset after enqueueing; writes do not re-enter pane callbacks.
    fn enqueue_new_pipe_data(&mut self) {
        let (Some(pty), Some(pipe)) = (&self.pty, &self.pipe) else {
            return;
        };
        let (Some(pty_io), Some(pipe_io)) = (pty.io(), pipe.io()) else {
            return;
        };
        // Both streams share a table: release its input borrow before enqueueing, then restore the log.
        let ingress = pty_io.take_unread(pty.reference());
        pipe_io.write(
            pipe.reference(),
            self.pipe_offset
                .unread_in(self.base_offset, &ingress),
        );
        pty_io.restore_unread(pty.reference(), ingress);
    }

    /// Forwards and consumes the pipe's whole unread log without borrowing the table during a PTY write.
    pub fn forward_pipe_input(&mut self) {
        let Some(pipe) = &self.pipe else {
            return;
        };
        let Some(io) = pipe.io() else {
            return;
        };
        let ingress = io.take_unread(pipe.reference());
        self.write(&ingress);
    }

    /// Copies unread PTY output to the pipe-pane child and logs what stays buffered.
    /// The caller supplies the public pane number for logging/probes, not a model lookup.
    pub fn forward_output_to_pipe(&mut self, pane_id: u32) {
        let has_pipe_descriptor = self.has_live_pipe();
        if has_pipe_descriptor {
            let new_size = self.with_new_data(*self.pipe_offset(), |bytes| bytes.len());
            if new_size > 0 {
                let probe_pipe_before = imp::measure(|| self.pipe_queue());
                self.enqueue_new_pipe_data();
                imp::observe_pipe_enqueue(pane_id, new_size, probe_pipe_before, || self.pipe_queue());
                let unread = self.unread_len(*self.pipe_offset());
                self.pipe_offset
                    .advance(unread, new_size);
            }
        }
        soma_log::log_debug!("%{} has {} bytes", pane_id, self.input_len());
    }
}

#[cfg(test)]
mod tests {
    mod pane_resizes {
        use super::super::{PaneResize, PaneResizes};

        #[test]
        fn pending_resizes_keep_fifo_order_and_handle_empty_and_single_queues() {
            let mut resizes = PaneResizes::default();
            assert_eq!(resizes.take_next(), None);

            let only = PaneResize::new(90, 30, 80, 24);
            resizes.push(only);
            assert_eq!(only.old_size(), (80, 24));
            assert_eq!(only.size(), (90, 30));
            assert_eq!(resizes.take_next(), Some((only, false)));
            assert!(resizes.is_empty());

            let first = PaneResize::new(100, 35, 90, 30);
            let second = PaneResize::new(110, 40, 100, 35);
            resizes.push(first);
            resizes.push(second);
            assert_eq!(first.old_size(), (90, 30));
            assert_eq!(second.old_size(), (100, 35));
            let queued = resizes
                .iter()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(queued, vec![first, second]);
            resizes.clear();
            assert!(resizes.is_empty());
        }

        #[test]
        fn pending_resizes_coalesce_to_the_latest_different_size() {
            let mut resizes = PaneResizes::default();
            resizes.push(PaneResize::new(100, 30, 80, 24));
            let latest = PaneResize::new(120, 40, 100, 30);
            resizes.push(latest);

            assert_eq!(resizes.take_next(), Some((latest, false)));
            assert!(resizes.is_empty());
        }

        #[test]
        fn pending_resizes_keep_the_final_resize_after_returning_to_the_start() {
            let mut resizes = PaneResizes::default();
            let intermediate = PaneResize::new(100, 30, 80, 24);
            let final_resize = PaneResize::new(80, 24, 100, 30);
            resizes.push(intermediate);
            resizes.push(final_resize);

            assert_eq!(resizes.take_next(), Some((intermediate, true)));
            assert_eq!(
                resizes
                    .iter()
                    .copied()
                    .collect::<Vec<_>>(),
                vec![final_resize]
            );
            assert_eq!(resizes.take_next(), Some((final_resize, false)));
            assert!(resizes.is_empty());
        }
    }

    mod pipe_output {
        use std::rc::Rc;

        use bytes::BytesMut;
        use soma_resource::io::Io;
        use soma_turn::condition::Conditions;

        use super::super::PaneIo;
        use crate::test_fixtures;

        /// Given partially consumed binary output, forwarding preserves PTY ingress and queues only new bytes.
        #[test]
        fn forwarding_keeps_ingress_and_advances_the_pipe_offset_once() {
            // Given: output already read from the PTY is retained; how it was read is not under test.
            let io = Rc::new(Io::default());
            let gates = Conditions::default();
            let mut pane = PaneIo::default();
            let (pty, _pty_peer) = test_fixtures::open(&io);
            let (pipe, mut pipe_peer) = test_fixtures::open(&io);
            pane.install_pty(pty, &gates);
            let output = b"old\0\xffnew";
            pane.set_base_offset(7);
            pane.restore_unread(BytesMut::from(&output[..3]));
            pane.output_offset_mut()
                .advance(10, 10);
            pane.start_pipe(pipe, true, true);
            let mut ingress = pane.take_unread();
            ingress.extend_from_slice(&output[3..]);
            pane.restore_unread(ingress);

            // When
            pane.forward_output_to_pipe(0);

            // Then
            pane.with_ingress(|ingress| assert_eq!(ingress, output));
            assert_eq!(pane.pipe_queue(), output.len() - 3);
            assert_eq!(
                pane.pipe_offset()
                    .used(),
                pane.base_offset() + output.len()
            );
            pane.forward_output_to_pipe(0);
            assert_eq!(pane.pipe_queue(), output.len() - 3, "already forwarded bytes must not be queued again");
            pane.with_ingress(|ingress| assert_eq!(ingress, output));
            test_fixtures::assert_output(
                &io,
                pane.pipe()
                    .expect("pipe reference"),
                &mut pipe_peer,
                &output[3..],
            );
        }
    }

    use super::PaneIo;
    use crate::pane_buffer_offset::PaneBufferOffset;
    use crate::pane_resizes::PaneResize;

    /// Respawn's stream reset must not reset output history or pending resizes.
    #[test]
    fn stream_reset_preserves_resize_and_output_metadata() {
        let mut io = PaneIo::default();
        assert_eq!(io.output_generation(), 0);
        assert_eq!(io.last_output_time(), 0);
        assert!(!io.has_pending_resizes());
        let resize = PaneResize::new(90, 30, 80, 24);
        io.queue_resize(resize);
        io.record_output_time(123);
        io.bump_output_generation();
        io.set_base_offset(10);
        io.reset_output_offsets();
        assert_eq!(io.output_generation(), 1);
        assert_eq!(io.last_output_time(), 123);
        assert_eq!(io.take_pending_resize(), Some((resize, false)));
        assert!(!io.has_pending_resizes());
    }

    /// Empty stream ownership and reset retain the original modular offset rules.
    #[test]
    fn offsets_reset_without_changing_modular_consumption() {
        let mut io = PaneIo::default();
        assert_eq!(
            io.output_offset()
                .used(),
            0
        );
        assert_eq!(
            io.pipe_offset()
                .used(),
            0
        );
        assert_eq!(io.base_offset(), 0);
        assert!(
            io.pty()
                .is_none()
        );
        assert!(
            io.pipe()
                .is_none()
        );
        io.set_base_offset(usize::MAX - 1);
        io.output_offset_mut()
            .set_used(1);
        let offset = *io.output_offset();
        assert_eq!(io.unread_len(offset), 0usize.wrapping_sub(3));
        io.reset_output_offsets();
        assert_eq!(io.base_offset(), 0);
        assert_eq!(
            io.output_offset()
                .used(),
            0
        );
        assert_eq!(
            io.pipe_offset()
                .used(),
            0
        );
        io.with_new_data(PaneBufferOffset::new(usize::MAX), |bytes| assert_eq!(bytes, b""));
    }

    /// A pipe read is consumed even without a PTY, and each binary byte is forwarded only once.
    #[test]
    fn pipe_input_is_consumed_once_with_or_without_a_pty() {
        use std::rc::Rc;

        use bytes::BytesMut;
        use soma_resource::io::Io;
        use soma_turn::condition::Conditions;

        use crate::test_fixtures;

        let io = Rc::new(Io::default());
        let gates = Conditions::default();
        let mut pane = PaneIo::default();
        let (pipe, _pipe_peer) = test_fixtures::open(&io);
        let pipe_ref = pipe.reference();
        pane.start_pipe(pipe, true, false);
        io.restore_unread(pipe_ref, BytesMut::from(&b"discarded"[..]));
        pane.forward_pipe_input();
        io.with_unread(pipe_ref, io.start(pipe_ref), |bytes| assert!(bytes.is_empty()));

        let (pty, mut pty_peer) = test_fixtures::open(&io);
        pane.install_pty(pty, &gates);
        let payload = b"in\0\xffput";
        io.restore_unread(pipe_ref, BytesMut::from(&payload[..]));
        pane.forward_pipe_input();
        pane.forward_pipe_input();
        io.with_unread(pipe_ref, io.start(pipe_ref), |bytes| assert!(bytes.is_empty()));
        test_fixtures::assert_output(
            &io,
            pane.pty()
                .expect("PTY reference"),
            &mut pty_peer,
            payload,
        );
    }

    /// Moving input out permits replies, and restoring preserves old bytes ahead of new input.
    #[test]
    fn taken_input_can_be_replied_to_restored_and_drained() {
        use std::rc::Rc;

        use bytes::BytesMut;
        use soma_resource::io::Io;
        use soma_turn::condition::Conditions;

        use crate::test_fixtures;

        let io = Rc::new(Io::default());
        let gates = Conditions::default();
        let mut pane = PaneIo::default();
        let (pty, mut peer) = test_fixtures::open(&io);
        pane.install_pty(pty, &gates);
        pane.set_base_offset(usize::MAX - 1);
        pane.restore_unread(BytesMut::from(&b"ab\0"[..]));
        let taken = pane.take_unread();
        assert_eq!(pane.input_len(), 0);
        pane.write(b"reply");
        pane.restore_unread(BytesMut::from(&b"\xffcd"[..]));
        pane.restore_unread(taken);
        assert_eq!(pane.input_len(), 6);
        pane.with_new_data(PaneBufferOffset::new(1), |bytes| assert_eq!(bytes, b"\xffcd"));
        pane.drain_input(3);
        pane.set_base_offset(1);
        assert_eq!(pane.input_len(), 3);
        pane.with_ingress(|bytes| assert_eq!(bytes, b"\xffcd"));
        test_fixtures::assert_output(
            &io,
            pane.pty()
                .expect("PTY reference"),
            &mut peer,
            b"reply",
        );
    }

    /// Task admission is per stream, and taking the PTY removes its wait condition before closure.
    #[test]
    fn streams_start_once_and_pty_replacement_resets_its_read_gate() {
        use std::pin::pin;
        use std::rc::Rc;

        use soma_resource::io::Io;
        use soma_turn::condition::Conditions;

        use crate::test_fixtures;

        let io = Rc::new(Io::default());
        let gates = Conditions::default();
        let mut pane = PaneIo::default();
        assert!(pane.reads_wanted());
        let (pty, _peer) = test_fixtures::open(&io);
        let r = pty.reference();
        pane.install_pty(pty, &gates);
        let gate = pane
            .read_gate()
            .expect("PTY read gate");
        pane.set_reads_wanted(false);
        let start = pane.streams_to_start();
        let (started_ref, started_gate, tasks) = start
            .pty
            .expect("unstarted PTY");
        assert_eq!(started_ref, r);
        assert_eq!(started_gate, gate);
        assert!(tasks.is_empty());
        assert!(
            start
                .pipe
                .is_none()
        );
        assert!(
            pane.streams_to_start()
                .pty
                .is_none()
        );

        let (pipe, _pipe_peer) = test_fixtures::open(&io);
        pane.start_pipe(pipe, false, true);
        let start = pane.streams_to_start();
        assert!(
            start
                .pty
                .is_none()
        );
        assert!(
            !start
                .pipe
                .expect("unstarted pipe")
                .1
        );
        assert!(
            pane.streams_to_start()
                .pipe
                .is_none()
        );

        let mut wait = pin!(gates.until(gate, || false));
        assert!(test_fixtures::poll_once(wait.as_mut()).is_pending());
        let retired = pane
            .take_pty(&gates)
            .expect("installed PTY");
        assert!(test_fixtures::poll_once(wait.as_mut()).is_ready());
        assert!(
            pane.read_gate()
                .is_none()
        );
        assert!(!pane.has_live_pty());
        assert!(io.is_open(r), "the returned stream owns the fd until dropped");
        drop(retired);
        assert!(!io.is_open(r));
        assert!(pane.has_live_pipe());
        let (replacement, _replacement_peer) = test_fixtures::open(&io);
        pane.install_pty(replacement, &gates);
        assert!(pane.reads_wanted());
        assert_ne!(pane.read_gate(), Some(gate));
        assert!(
            pane.streams_to_start()
                .pty
                .is_some()
        );
        let retired_pipe = pane
            .take_pipe()
            .expect("installed pipe");
        let pipe_ref = retired_pipe.reference();
        drop(retired_pipe);
        assert!(!io.is_open(pipe_ref));
    }

    /// Disabling pipe writes retains queued output until the resource write gate is reopened.
    #[test]
    fn input_only_pipe_retains_output_behind_its_write_gate() {
        use std::pin::pin;
        use std::rc::Rc;

        use bytes::BytesMut;
        use soma_resource::io::Io;
        use soma_resource::pump;
        use soma_turn::condition::Conditions;

        use crate::test_fixtures;

        let io = Rc::new(Io::default());
        let gates = Conditions::default();
        let mut pane = PaneIo::default();
        let (pty, _pty_peer) = test_fixtures::open(&io);
        let (pipe, mut peer) = test_fixtures::open(&io);
        let r = pipe.reference();
        pane.install_pty(pty, &gates);
        pane.start_pipe(pipe, true, false);
        pane.restore_unread(BytesMut::from(&b"queued"[..]));
        pane.forward_output_to_pipe(0);
        // The test retains the table while the independently polled pump borrows its entries.
        let mut pumping = pin!(pump::pump(Rc::clone(&io), r));
        assert!(test_fixtures::poll_once(pumping.as_mut()).is_pending());
        assert_eq!(pane.pipe_queue(), 6);
        io.set_writable(r, true);
        test_fixtures::assert_output(&io, r, &mut peer, b"queued");
    }
}
