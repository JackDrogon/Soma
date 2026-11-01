//! Pane-owned byte streams and modular consumer positions; parsing and lifecycle policy stay with callers.

use std::collections::VecDeque;
use std::os::fd::BorrowedFd;

use soma_kernel::geometry::Size;
use soma_kernel::pane_buffer_offset::PaneBufferOffset;
use soma_platform::osdep_linux;
use soma_resource_probe::recorder::imp;
use soma_runtime::deadlines::DeadlineDispatchOrder;
use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;

use super::pane_resizes::PaneResize;

/// Raw PTY/pipe ownership retained in the same companion slot as pane process state.
pub struct PaneIo {
    /// Native endpoint of the pane PTY, if the pane has one.
    endpoint: Option<NativeEndpoint>,
    /// Absolute consumed-byte position of the parser.
    offset: PaneBufferOffset,
    /// Absolute position of the first buffered PTY byte.
    base_offset: usize,
    /// Cell-size transitions queued by the model before its dimensions are committed.
    resizes: PaneResizes,
    /// Original first pane deadline rank, retained across respawn.
    resize_deadline_order: Option<DeadlineDispatchOrder>,
    /// Number of nonempty output parses, not PTY reads.
    output_generation: u64,
    /// Unix seconds recorded when the parser takes unconsumed PTY output.
    last_output_time: i64,
    /// Native endpoint of the pipe-pane child, independent of the PTY.
    pipe_endpoint: Option<NativeEndpoint>,
    /// Absolute consumed-byte position of the pipe output consumer.
    pipe_offset: PaneBufferOffset,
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
            endpoint: None,
            offset: PaneBufferOffset::new(0),
            base_offset: 0,
            resizes: PaneResizes::default(),
            resize_deadline_order: None,
            output_generation: 0,
            last_output_time: 0,
            pipe_endpoint: None,
            pipe_offset: PaneBufferOffset::new(0),
        }
    }
}

impl PaneIo {
    /// Installs the pane's original timer rank, which respawn must preserve.
    pub fn set_resize_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.resize_deadline_order = Some(order);
    }

    /// Stable resize dispatch rank, absent until the pane's deadline identity is installed.
    pub fn resize_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.resize_deadline_order
    }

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
        let Some(descriptor) = self.descriptor() else {
            return;
        };
        soma_platform::log_debug!(
            "window_pane_send_resize: %{} resize to {},{}",
            pane_id,
            size.width,
            size.height
        );
        if let Err(error) = osdep_linux::set_terminal_size(descriptor, size, pixels) {
            soma_platform::fatal!(error, "ioctl failed");
        }
    }

    /// Takes ownership of the PTY endpoint; callers retire any previous endpoint before replacement.
    pub fn install_endpoint(&mut self, endpoint: NativeEndpoint) {
        self.endpoint = Some(endpoint);
    }

    /// Transfers PTY ownership to the caller's close barrier, leaving the pane without an endpoint.
    pub fn take_endpoint(&mut self) -> Option<NativeEndpoint> {
        self.endpoint
            .take()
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
    pub fn start_pipe(&mut self, endpoint: NativeEndpoint) {
        self.pipe_offset = self.offset;
        self.pipe_endpoint = Some(endpoint);
    }

    /// Respawn starts the pane, buffer base and pipe at the beginning of the new output.
    pub fn reset_output_offsets(&mut self) {
        self.offset
            .set_used(0);
        self.base_offset = 0;
        self.pipe_offset
            .set_used(0);
    }

    /// Transfers pipe endpoint ownership for closure outside the companion borrow.
    pub fn take_pipe_endpoint(&mut self) -> Option<NativeEndpoint> {
        self.pipe_endpoint
            .take()
    }

    /// Both endpoints at once, PTY first, for a close barrier that walks them together.
    pub fn endpoints_mut(&mut self) -> [Option<&mut NativeEndpoint>; 2] {
        [
            self.endpoint
                .as_mut(),
            self.pipe_endpoint
                .as_mut(),
        ]
    }

    /// Borrow the PTY descriptor for no longer than the endpoint borrow.
    pub fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.endpoint()?
            .descriptor()
    }

    /// Pipe descriptor borrowed no longer than the endpoint; absent without a live descriptor.
    pub fn pipe_descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.pipe_endpoint()?
            .descriptor()
    }

    /// Native endpoint of the pane PTY, if the pane has one.
    pub fn endpoint(&self) -> Option<&NativeEndpoint> {
        self.endpoint
            .as_ref()
    }

    /// Mutable native endpoint of the pane PTY, if the pane has one.
    pub fn endpoint_mut(&mut self) -> Option<&mut NativeEndpoint> {
        self.endpoint
            .as_mut()
    }

    /// Live pipe-pane stream, independent of the pane's PTY endpoint.
    pub fn pipe_endpoint(&self) -> Option<&NativeEndpoint> {
        self.pipe_endpoint
            .as_ref()
    }

    /// Exclusive access to the pipe-pane stream without transferring its ownership.
    pub fn pipe_endpoint_mut(&mut self) -> Option<&mut NativeEndpoint> {
        self.pipe_endpoint
            .as_mut()
    }

    /// Bytes read from the PTY and not yet drained by the minimum consumer.
    pub fn input_len(&self) -> usize {
        match self.endpoint() {
            Some(endpoint) => endpoint
                .ingress()
                .len(),
            None => 0,
        }
    }

    /// Consumes a prepared PTY-ingress prefix when an endpoint exists; the caller updates absolute offsets.
    pub fn drain_input(&mut self, length: usize) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.consume_ingress(length);
        }
    }

    /// Enables or pauses PTY ingress for backpressure; a pane without an endpoint is unchanged.
    pub fn set_read_enabled(&mut self, enabled: bool) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.set_read_enabled(enabled);
        }
    }

    /// Queue bytes for the pane PTY.
    /// Does nothing without an endpoint; endpoint writes enqueue and wake the role, not synchronous PTY I/O.
    pub fn write(&mut self, bytes: &[u8]) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.write(bytes);
        }
    }

    /// Bytes queued for the pipe-pane child but not yet written.
    pub fn pipe_queue(&self) -> usize {
        match self.pipe_endpoint() {
            Some(endpoint) => endpoint.pending_write_bytes(),
            None => 0,
        }
    }

    /// Port of `window_pane_get_new_data()`; borrows output after a consumer's modular absolute position.
    /// Clamps consumption to current ingress length; no endpoint or a fully consumed buffer yields an empty slice.
    pub fn new_data(&self, offset: PaneBufferOffset) -> &[u8] {
        let Some(endpoint) = self.endpoint() else {
            return &[];
        };
        let input_length = endpoint
            .ingress()
            .len();
        let consumed = Self::consumed_input(self.base_offset(), offset, input_length);
        &endpoint.ingress()[consumed..]
    }

    /// Reads the consumed prefix from a buffer snapshot without retaining the endpoint borrow.
    pub fn consumed_input(base_offset: usize, offset: PaneBufferOffset, input_length: usize) -> usize {
        // Absolute PTY byte counters can wrap while a consumer's relative offset remains valid.
        offset
            .used()
            .wrapping_sub(base_offset)
            .min(input_length)
    }

    /// Computes unread output using tmux's modular absolute-offset accounting, without advancing the consumer.
    /// The consumer position must describe this pane's current buffer; unlike `new_data`, this is not clamped.
    pub fn unread_len(&self, offset: PaneBufferOffset) -> usize {
        // Keep the same modulo byte accounting as the absolute consumer and base counters.
        let consumed = offset
            .used()
            .wrapping_sub(self.base_offset());
        self.input_len()
            .wrapping_sub(consumed)
    }

    /// Queues the pipe consumer's unread PTY bytes when both endpoints exist, leaving ingress/offsets intact.
    /// The caller advances the pipe offset after enqueueing; writes do not re-enter pane callbacks.
    fn enqueue_new_pipe_data(&mut self) {
        let (Some(endpoint), Some(pipe)) = (&self.endpoint, &mut self.pipe_endpoint) else {
            return;
        };
        let consumed = Self::consumed_input(
            self.base_offset,
            self.pipe_offset,
            endpoint
                .ingress()
                .len(),
        );
        pipe.write(&endpoint.ingress()[consumed..]);
    }

    /// Forward pipe input while borrowing both endpoints in place, preserving the pipe's read allocation.
    pub fn forward_pipe_input(&mut self) {
        let Some(pipe) = &mut self.pipe_endpoint else {
            return;
        };
        // Endpoint writes only enqueue bytes and wake the role; they do not re-enter the pane.
        if let Some(endpoint) = &mut self.endpoint {
            endpoint.write(pipe.ingress());
        }
        pipe.consume_ingress(
            pipe.ingress()
                .len(),
        );
    }

    /// Copies unread PTY output to the pipe-pane child and logs what stays buffered.
    /// The caller supplies the public pane number for logging/probes, not a model lookup.
    pub fn forward_output_to_pipe(&mut self, pane_id: u32) {
        let has_pipe_descriptor = self
            .pipe_descriptor()
            .is_some();
        if has_pipe_descriptor {
            let new_size = self
                .new_data(*self.pipe_offset())
                .len();
            if new_size > 0 {
                let probe_pipe_before = imp::measure(|| self.pipe_queue());
                self.enqueue_new_pipe_data();
                imp::observe_pipe_enqueue(pane_id, new_size, probe_pipe_before, || self.pipe_queue());
                let unread = self.unread_len(*self.pipe_offset());
                self.pipe_offset
                    .advance(unread, new_size);
            }
        }
        soma_platform::log_debug!("%{} has {} bytes", pane_id, self.input_len());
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
        use std::os::unix::net::UnixStream;

        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;

        use super::super::PaneIo;

        /// Given partially consumed binary output, forwarding preserves PTY ingress and queues only new bytes.
        #[test]
        fn forwarding_keeps_ingress_and_advances_the_pipe_offset_once() {
            // Given: output already read from the PTY is the endpoint's ingress; how it was read is not under test.
            let mut pane = PaneIo::default();
            let (pty, _pty_peer) = UnixStream::pair().expect("PTY socket");
            let (pipe, _pipe_peer) = UnixStream::pair().expect("pipe socket");
            pane.install_endpoint(NativeEndpoint::create(pty.into(), true, true));
            let output = b"old\0\xffnew";
            pane.set_base_offset(7);
            pane.endpoint_mut()
                .expect("PTY endpoint")
                .restore_ingress(output[..3].to_vec());
            pane.output_offset_mut()
                .advance(10, 10);
            pane.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
            let endpoint = pane
                .endpoint_mut()
                .expect("PTY endpoint");
            let mut ingress = endpoint.take_ingress();
            ingress.extend_from_slice(&output[3..]);
            endpoint.restore_ingress(ingress);

            // When
            pane.forward_output_to_pipe(0);

            // Then
            assert_eq!(
                pane.endpoint()
                    .expect("PTY endpoint")
                    .ingress(),
                output
            );
            assert_eq!(pane.pipe_queue(), output.len() - 3);
            assert_eq!(
                pane.pipe_offset()
                    .used(),
                pane.base_offset() + output.len()
            );
            pane.forward_output_to_pipe(0);
            assert_eq!(pane.pipe_queue(), output.len() - 3, "already forwarded bytes must not be queued again");
            assert_eq!(
                pane.endpoint()
                    .expect("PTY endpoint")
                    .ingress(),
                output
            );
        }
    }

    use soma_kernel::pane_buffer_offset::PaneBufferOffset;
    use soma_runtime::deadlines::DeadlineDispatchOrder;

    use super::PaneIo;
    use crate::pane::pane_resizes::PaneResize;

    /// Respawn's stream reset must not reset output history, pending resizes or the original deadline rank.
    #[test]
    fn stream_reset_preserves_resize_and_output_metadata() {
        let mut io = PaneIo::default();
        assert_eq!(io.resize_deadline_order(), None);
        assert_eq!(io.output_generation(), 0);
        assert_eq!(io.last_output_time(), 0);
        assert!(!io.has_pending_resizes());
        let order = DeadlineDispatchOrder::new(4).unwrap();
        let resize = PaneResize::new(90, 30, 80, 24);
        io.set_resize_deadline_order(order);
        io.queue_resize(resize);
        io.record_output_time(123);
        io.bump_output_generation();
        io.set_base_offset(10);
        io.reset_output_offsets();
        assert_eq!(io.resize_deadline_order(), Some(order));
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
            io.endpoint()
                .is_none()
        );
        assert!(
            io.pipe_endpoint()
                .is_none()
        );
        io.set_base_offset(usize::MAX - 1);
        io.output_offset_mut()
            .set_used(1);
        let offset = *io.output_offset();
        assert_eq!(PaneIo::consumed_input(io.base_offset(), offset, 5), 3);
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
        assert_eq!(io.new_data(PaneBufferOffset::new(usize::MAX)), b"");
    }
}
