#![allow(unsafe_code)]

use super::*;
use crate::runtime::probe;
use std::os::fd::BorrowedFd;

impl Pane {
    /// Borrow the PTY descriptor for no longer than the pane endpoint borrow.
    pub(crate) fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.endpoint()?
            .descriptor()
    }

    pub(crate) fn pipe_descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.pipe_endpoint()?
            .descriptor()
    }

    /// Native endpoint of the pane PTY, if the pane has one.
    pub(crate) fn endpoint(&self) -> Option<&NativeEndpoint> {
        self.endpoint
            .as_ref()
    }

    /// Mutable native endpoint of the pane PTY, if the pane has one.
    pub(crate) fn endpoint_mut(&mut self) -> Option<&mut NativeEndpoint> {
        self.endpoint
            .as_mut()
    }

    pub(crate) fn pipe_endpoint(&self) -> Option<&NativeEndpoint> {
        self.pipe_endpoint
            .as_ref()
    }

    pub(crate) fn pipe_endpoint_mut(&mut self) -> Option<&mut NativeEndpoint> {
        self.pipe_endpoint
            .as_mut()
    }

    /// Bytes read from the PTY and not yet drained by the minimum consumer.
    pub(crate) fn input_len(&self) -> usize {
        match self.endpoint() {
            Some(endpoint) => endpoint
                .ingress
                .len(),
            None => 0,
        }
    }

    pub(crate) fn drain_input(&mut self, length: usize) {
        if let Some(endpoint) = self.endpoint_mut() {
            let length = length.min(
                endpoint
                    .ingress
                    .len(),
            );
            endpoint
                .ingress
                .drain(..length);
        }
    }

    pub(crate) fn set_read_enabled(&mut self, enabled: bool) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.set_read_enabled(enabled);
        }
    }

    /// Queue bytes for the pane PTY.
    pub fn write(&mut self, bytes: &[u8]) {
        if let Some(endpoint) = self.endpoint_mut() {
            endpoint.write(bytes);
        }
    }

    /// Bytes queued for the pipe-pane child but not yet written.
    pub(crate) fn pipe_queue(&self) -> usize {
        match self.pipe_endpoint() {
            Some(endpoint) => endpoint.pending_write_bytes(),
            None => 0,
        }
    }

    pub fn new_data(&self, offset: PaneBufferOffset) -> &[u8] {
        let Some(endpoint) = self.endpoint() else {
            return &[];
        };
        let input_length = endpoint
            .ingress
            .len();
        let consumed = Self::consumed_input(self.base_offset, offset, input_length);
        &endpoint.ingress[consumed..]
    }

    /// Reads the consumed prefix from a buffer snapshot without retaining the pane borrow.
    pub(crate) fn consumed_input(base_offset: usize, offset: PaneBufferOffset, input_length: usize) -> usize {
        offset
            .used
            .wrapping_sub(base_offset)
            .min(input_length)
    }

    pub(crate) fn unread_len(&self, offset: PaneBufferOffset) -> usize {
        let consumed = offset
            .used
            .wrapping_sub(self.base_offset);
        self.input_len()
            .wrapping_sub(consumed)
    }

    fn enqueue_new_pipe_data(&mut self) {
        let (Some(endpoint), Some(pipe)) = (&self.endpoint, &mut self.pipe_endpoint) else {
            return;
        };
        let consumed = Self::consumed_input(
            self.base_offset,
            self.pipe_offset,
            endpoint
                .ingress
                .len(),
        );
        pipe.write(&endpoint.ingress[consumed..]);
    }

    /// Copies unread PTY output to the pipe-pane child and logs what stays buffered.
    fn forward_output_to_pipe(&mut self) {
        let has_pipe_descriptor = self
            .pipe_descriptor()
            .is_some();
        if has_pipe_descriptor {
            let new_size = self
                .new_data(self.pipe_offset)
                .len();
            if new_size > 0 {
                let probe_pipe_before = probe::measure(|| self.pipe_queue());
                self.enqueue_new_pipe_data();
                probe::observe_pipe_enqueue(
                    self.id
                        .get(),
                    new_size,
                    probe_pipe_before,
                    || self.pipe_queue(),
                );
                let unread = self.unread_len(self.pipe_offset);
                self.pipe_offset
                    .advance(unread, new_size);
            }
        }
        crate::log_debug!(
            "%{} has {} bytes",
            self.id
                .get(),
            self.input_len()
        );
    }

    /// Installs the pane endpoint and binds its parser without looking the pane up again.
    pub(crate) fn set_event(&mut self, core: &CoreState, descriptor: Option<OwnedFd>) {
        if let Some(descriptor) = descriptor {
            self.endpoint = Some(NativeEndpoint::create(descriptor, ModelLink::Pane(self.id), true, true));
        }
        self.ictx = Some(InputParser::new(core, crate::terminal::input::InputOwner::Pane(self.model_key())));
    }
}

impl PaneBufferOffset {
    pub(crate) fn advance(&mut self, unread: usize, size: usize) {
        self.used = self
            .used
            .wrapping_add(size.min(unread));
    }
}

/// Route an endpoint event to the pane owning `source`.
pub(crate) fn window_pane_endpoint_event(
    io: &mut IoContext<'_>,
    key: PaneKey,
    source: ResourceEpoch,
    event: &EndpointEvent,
) {
    let core = io.core();
    let destroy = core.with_registry_mut(|registry| {
        let pane = registry.pane_mut(key)?;
        if !pane
            .endpoint()
            .is_some_and(|endpoint| endpoint.is_source(source))
        {
            return None;
        }
        match event {
            EndpointEvent::Output => {
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::pane__output__consumed!(|| (
                    source
                        .resource()
                        .slot(),
                    source
                        .resource()
                        .generation(),
                    source
                        .epoch()
                        .get(),
                ));
                pane.forward_output_to_pipe();
                Some(false)
            }
            EndpointEvent::WriteProgress {
                ..
            } => Some(false),
            EndpointEvent::Terminal {
                ..
            } => {
                crate::log_debug!(
                    "%{} error",
                    pane.id
                        .get()
                );
                pane.flags
                    .insert(PaneFlags::EXITED);
                Some(window_pane_destroy_ready(pane))
            }
        }
    });
    let Some(destroy) = destroy else { return };

    // Control output, parsing and destruction may re-enter or remove the pane.
    if matches!(event, EndpointEvent::Output) {
        let clients = core.with_registry(|registry| registry.client_keys());
        for client in clients {
            let receives_control_output = core.with_registry(|registry| {
                let Some(owner) = registry.active_client(client) else {
                    return false;
                };
                registry
                    .client_session(client)
                    .is_some()
                    && owner
                        .flags
                        .intersects(crate::app::server_client::ClientFlags::CONTROL)
            });
            if receives_control_output {
                core.control_clients()
                    .context(client)
                    .write_output(key);
            }
        }
        input_parse_pane(core, key);
        core.with_registry_mut(|registry| {
            if let Some(pane) = registry.pane_mut(key)
                && let Some(endpoint) = pane.endpoint_mut()
                && endpoint.is_source(source)
            {
                endpoint.set_read_enabled(false);
            }
        });
    }
    if destroy {
        crate::app::server_actions::ServerActions::new(core).destroy_pane(key, true);
    }
}

pub fn window_pane_resize(core: &CoreState, key: PaneKey, size: crate::geometry::Size) {
    let crate::geometry::Size {
        width,
        height,
    } = size;
    let changed = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("resized pane disappeared");
        width != pane.sx || height != pane.sy
    });
    if !changed {
        return;
    }
    let pane_pointer = resolve_mode_pane(core.handle(), Some(key));
    // SAFETY: the sync-stop adapter runs on retained pane storage, before any resize borrow starts.
    unsafe { screen_write_stop_sync(pane_pointer) };
    let (resize, mode_id) = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("resized pane disappeared");
        let resize = pane.queue_resize(width, height);
        crate::log_debug!(
            "window_pane_resize: %{} resize {}x{}",
            pane.id
                .get(),
            width,
            height
        );
        let reflow = pane
            .base()
            .saved_grid
            .is_none();
        pane.base_mut()
            .resize(width, height, reflow);
        (resize, pane.current_mode_id())
    });
    if let Some(mode_id) = mode_id {
        core.modes()
            .with_mode(mode_id, |mode| mode.resize(width, height));
    }
    let window = core.with_registry(|registry| {
        registry
            .pane(key)
            .expect("resized pane disappeared")
            .window_key()
            .expect("resized pane has no window")
    });
    let mut payload = pane_notification_data(core, key, window);
    payload.set_uint(b"width", width);
    payload.set_uint(b"height", height);
    let (old_width, old_height) = resize.old_size();
    payload.set_uint(b"old_width", old_width);
    payload.set_uint(b"old_height", old_height);
    core.events()
        .fire(Notification::PaneResized(payload));
}

#[cfg(test)]
mod tests {
    use super::*;

    mod pipe_output {
        use super::*;
        use std::os::unix::net::UnixStream;

        /// Given partially consumed binary output, forwarding preserves PTY ingress and queues only new bytes.
        #[test]
        fn forwarding_keeps_ingress_and_advances_the_pipe_offset_once() {
            // Given
            let mut pane = Pane::empty();
            let (pty, _pty_peer) = UnixStream::pair().expect("PTY socket");
            let (pipe, _pipe_peer) = UnixStream::pair().expect("pipe socket");
            pane.endpoint = Some(NativeEndpoint::create(pty.into(), ModelLink::Pane(pane.id), true, true));
            pane.pipe_endpoint = Some(NativeEndpoint::create(pipe.into(), ModelLink::Pane(pane.id), true, true));
            let output = b"old\0\xffnew";
            pane.endpoint_mut()
                .expect("PTY endpoint")
                .ingress
                .extend_from_slice(output);
            pane.base_offset = 7;
            pane.pipe_offset = PaneBufferOffset {
                used: 10,
            };

            // When
            pane.forward_output_to_pipe();

            // Then
            assert_eq!(
                pane.endpoint()
                    .expect("PTY endpoint")
                    .ingress,
                output
            );
            assert_eq!(pane.pipe_queue(), output.len() - 3);
            assert_eq!(
                pane.pipe_offset
                    .used,
                pane.base_offset + output.len()
            );
            pane.forward_output_to_pipe();
            assert_eq!(pane.pipe_queue(), output.len() - 3, "already forwarded bytes must not be queued again");
            assert_eq!(
                pane.endpoint()
                    .expect("PTY endpoint")
                    .ingress,
                output
            );
        }
    }

    #[test]
    fn new_data_consumption_stays_clamped_to_the_input_length() {
        let offset = PaneBufferOffset {
            used: 14,
        };
        assert_eq!(Pane::consumed_input(10, offset, 3), 3);
    }

    #[test]
    fn advancing_an_offset_clamps_the_size_and_preserves_wrapping() {
        let mut offset = PaneBufferOffset {
            used: usize::MAX - 1,
        };
        offset.advance(3, usize::MAX);
        assert_eq!(offset.used, 1);
    }
}
