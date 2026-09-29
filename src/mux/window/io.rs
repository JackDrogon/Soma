use super::*;
use crate::runtime::probe;

/// Native endpoint of the pane PTY, if the pane has one.
pub(crate) unsafe fn window_pane_endpoint<'a>(pane_pointer: *mut Pane) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*pane_pointer)
        .endpoint
        .get();
    if endpoint.is_null() { None } else { Some(&mut *endpoint) }
}

/// Raw descriptor borrowed from the pane endpoint; absence replaces the old -1 sentinel.
pub(crate) unsafe fn window_pane_fd(pane_pointer: *mut Pane) -> Option<i32> {
    let endpoint = window_pane_endpoint(pane_pointer)?;
    let descriptor = endpoint.descriptor()?;
    Some(descriptor.as_raw_fd())
}

pub(crate) unsafe fn window_pane_pipe_endpoint<'a>(pane_pointer: *mut Pane) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*pane_pointer)
        .pipe_endpoint
        .get();
    if endpoint.is_null() { None } else { Some(&mut *endpoint) }
}

/// Raw descriptor borrowed from the pane's pipe endpoint.
pub(crate) unsafe fn window_pane_pipe_fd(pane_pointer: *mut Pane) -> Option<i32> {
    let endpoint = window_pane_pipe_endpoint(pane_pointer)?;
    let descriptor = endpoint.descriptor()?;
    Some(descriptor.as_raw_fd())
}

/// Bytes read from the PTY and not yet drained by the minimum consumer.
pub(crate) unsafe fn window_pane_input_len(pane_pointer: *mut Pane) -> usize {
    match window_pane_endpoint(pane_pointer) {
        Some(endpoint) => endpoint
            .ingress
            .len(),
        None => 0,
    }
}

pub(crate) unsafe fn window_pane_drain_input(pane_pointer: *mut Pane, length: usize) {
    if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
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

pub(crate) unsafe fn window_pane_set_read_enabled(pane_pointer: *mut Pane, enabled: bool) {
    if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
        endpoint.set_read_enabled(enabled);
    }
}

/// Queue bytes for the pane PTY.
pub unsafe fn window_pane_write(pane_pointer: *mut Pane, bytes: &[u8]) {
    if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
        endpoint.write(bytes);
    }
}

pub(crate) unsafe fn window_pane_write_raw(pane_pointer: *mut Pane, data: *const c_void, length: usize) {
    if length != 0 && !data.is_null() {
        window_pane_write(pane_pointer, std::slice::from_raw_parts(data.cast::<u8>(), length));
    }
}

/// Bytes queued for the pipe-pane child but not yet written.
pub(crate) unsafe fn window_pane_pipe_queue(pane_pointer: *mut Pane) -> usize {
    match window_pane_pipe_endpoint(pane_pointer) {
        Some(endpoint) => endpoint.pending_write_bytes(),
        None => 0,
    }
}

unsafe fn window_pane_read_turn(pane_pointer: *mut Pane) {
    let pipe_offset = &raw mut (*pane_pointer).pipe_offset;
    if window_pane_pipe_fd(pane_pointer).is_some() {
        let mut new_size = 0;
        let new_data = window_pane_get_new_data(pane_pointer, pipe_offset, &raw mut new_size).cast::<u8>();
        if new_size > 0 {
            let probe_pipe_before = probe::measure(|| window_pane_pipe_queue(pane_pointer));
            if let Some(pipe) = window_pane_pipe_endpoint(pane_pointer) {
                pipe.write(std::slice::from_raw_parts(new_data, new_size));
            }
            probe::observe_pipe_enqueue(
                (*pane_pointer)
                    .id
                    .get(),
                new_size,
                probe_pipe_before,
                || window_pane_pipe_queue(pane_pointer),
            );
            window_pane_update_used_data(pane_pointer, pipe_offset, new_size);
        }
    }
    crate::log_debug!(
        "%{} has {} bytes",
        (*pane_pointer)
            .id
            .get(),
        window_pane_input_len(pane_pointer)
    );
    for client_pointer in server_clients!(snapshot) {
        if !(*client_pointer)
            .session()
            .is_null()
            && (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            control_write_output(client_pointer, pane_pointer);
        }
    }
    input_parse_pane(pane_pointer);
    window_pane_set_read_enabled(pane_pointer, false);
}

/// Route an endpoint event to the pane owning `source`.
pub(crate) unsafe fn window_pane_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &EndpointEvent,
) -> bool {
    let model = io.model_handle();
    let panes = model.with_registry(|registry| registry.pane_pointers());
    for pane_pointer in panes {
        if let Some(endpoint) = window_pane_endpoint(pane_pointer)
            && endpoint.is_source(source)
        {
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
                    window_pane_read_turn(pane_pointer);
                }
                EndpointEvent::WriteProgress {
                    ..
                } => {}
                EndpointEvent::Terminal {
                    ..
                } => {
                    crate::log_debug!(
                        "%{} error",
                        (*pane_pointer)
                            .id
                            .get()
                    );
                    (*pane_pointer)
                        .flags
                        .insert(PaneFlags::EXITED);
                    if window_pane_destroy_ready(pane_pointer) != 0 {
                        server_destroy_pane(pane_pointer, true);
                    }
                }
            }
            return true;
        }
    }
    false
}

pub unsafe fn window_pane_set_event(pane_pointer: *mut Pane, descriptor: Option<OwnedFd>) {
    if let Some(descriptor) = descriptor {
        (*pane_pointer).endpoint = EndpointHandle::new(NativeEndpoint::create(
            descriptor,
            ModelLink::Pane((*pane_pointer).id),
            true,
            true,
        ));
    }
    (*pane_pointer).ictx = Some(input_init(
        (*pane_pointer).model(),
        pane_pointer,
        &raw mut (*pane_pointer).palette,
        ptr::null_mut(),
    ));
}

pub unsafe fn window_pane_resize(pane_pointer: *mut Pane, width: u32, height: u32) {
    let mut target = FindState::default();
    if width == (*pane_pointer).sx && height == (*pane_pointer).sy {
        return;
    }
    screen_write_stop_sync(pane_pointer);
    let resize = (&mut *pane_pointer).queue_resize(width, height);
    crate::log_debug!(
        "window_pane_resize: %{} resize {}x{}",
        (*pane_pointer)
            .id
            .get(),
        width,
        height
    );
    (*pane_pointer)
        .base
        .resize(
            width,
            height,
            (*pane_pointer)
                .base
                .saved_grid
                .is_none(),
        );
    if let Some(mode_id) = (*pane_pointer).current_mode_id() {
        (*pane_pointer)
            .model()
            .state()
            .with_mode(mode_id, |mode| mode.resize(width, height));
    }
    let mut payload = NotificationData::new();
    cmd_find_from_pane(&mut target, pane_pointer, FindFlags::empty());
    payload.set_target(&target);
    let payload_ref = &mut *payload;
    payload_ref.set_pane(b"pane", &mut *pane_pointer);
    payload_ref.set_window(b"window", &*(&*pane_pointer).window());
    payload_ref.set_uint(b"width", width);
    payload_ref.set_uint(b"height", height);
    let (old_width, old_height) = resize.old_size();
    payload_ref.set_uint(b"old_width", old_width);
    payload_ref.set_uint(b"old_height", old_height);
    events_fire(Notification::PaneResized(payload));
}

pub unsafe fn window_pane_get_new_data(
    pane: *mut Pane,
    offset: *mut PaneBufferOffset,
    size: *mut usize,
) -> *mut u8 {
    let Some(endpoint) = window_pane_endpoint(pane) else {
        *size = 0;
        return ptr::null_mut();
    };
    let input_length = endpoint
        .ingress
        .len();
    let consumed = (*offset)
        .used
        .wrapping_sub((*pane).base_offset)
        .min(input_length);
    *size = input_length - consumed;
    endpoint
        .ingress
        .as_mut_ptr()
        .add(consumed)
}

pub unsafe fn window_pane_update_used_data(pane: *mut Pane, offset: *mut PaneBufferOffset, mut size: usize) {
    let consumed = (*offset)
        .used
        .wrapping_sub((*pane).base_offset);
    let input_length = window_pane_input_len(pane);
    let available = input_length.wrapping_sub(consumed);
    if size > available {
        size = available;
    }
    (*offset).used = (*offset)
        .used
        .wrapping_add(size);
}
