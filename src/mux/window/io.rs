use super::*;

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
                // The usdt provider macro expands to an unsafe block at the call site.
                #[cfg(feature = "usdt-probes")]
                #[allow(unsafe_code)]
                {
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
                }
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
                    pane.id()
                        .get()
                );
                pane.insert_flags(PaneFlags::EXITED);
                Some(pane.is_destroy_ready())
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
                        .flags()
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
        pane.size() != size
    });
    if !changed {
        return;
    }
    screen_write_stop_sync(core, key);
    let (resize, mode_id) = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("resized pane disappeared");
        let resize = pane.queue_resize(width, height);
        crate::log_debug!(
            "window_pane_resize: %{} resize {}x{}",
            pane.id()
                .get(),
            width,
            height
        );
        let reflow = pane
            .base()
            .saved_grid()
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
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core())
                        .expect("test driver");
                let mut pane = Pane::empty();
                let (pty, mut pty_peer) = UnixStream::pair().expect("PTY socket");
                let (pipe, _pipe_peer) = UnixStream::pair().expect("pipe socket");
                pane.install_endpoint(NativeEndpoint::create(
                    pty.into(),
                    ModelLink::Pane(pane.id()),
                    true,
                    true,
                ));
                let output = b"old\0\xffnew";
                pane.set_base_offset(7);
                crate::app::endpoint::test_support::receive_input(
                    &mut driver,
                    |edit| {
                        edit(
                            pane.endpoint_mut()
                                .expect("PTY endpoint"),
                        )
                    },
                    &mut pty_peer,
                    &output[..3],
                )
                .await;
                pane.output_offset_mut()
                    .advance(10, 10);
                pane.start_pipe(NativeEndpoint::create(pipe.into(), ModelLink::Pane(pane.id()), true, true));
                crate::app::endpoint::test_support::receive_input(
                    &mut driver,
                    |edit| {
                        edit(
                            pane.endpoint_mut()
                                .expect("PTY endpoint"),
                        )
                    },
                    &mut pty_peer,
                    &output[3..],
                )
                .await;

                // When
                pane.forward_output_to_pipe();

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
                        .used,
                    pane.base_offset() + output.len()
                );
                pane.forward_output_to_pipe();
                assert_eq!(
                    pane.pipe_queue(),
                    output.len() - 3,
                    "already forwarded bytes must not be queued again"
                );
                assert_eq!(
                    pane.endpoint()
                        .expect("PTY endpoint")
                        .ingress(),
                    output
                );
                crate::app::endpoint::begin_close_set(
                    &mut driver.io_context(),
                    &mut [pane
                        .endpoint_mut()
                        .expect("PTY endpoint")],
                )
                .expect("PTY endpoint close");
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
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
