use super::*;
use crate::geometry::Size;
use crate::mux::model::PaneKey;

pub(super) fn server_client_check_window_resize(core: &CoreState, window_key: WindowKey) {
    let resize = core.with_registry(|registry| {
        let window = registry.window(window_key)?;
        if window.flags & WINDOW_RESIZE == 0 {
            return None;
        }
        let is_shown = window
            .winlink_keys()
            .any(|key| {
                let winlink = registry
                    .winlink(key)
                    .expect("reverse link disappeared");
                let session = registry
                    .session(
                        winlink
                            .session_key()
                            .expect("link owner key"),
                    )
                    .expect("link owner disappeared");
                session.attached != 0 && session.current_key() == Some(key)
            });
        is_shown.then_some((window.id, window.new_sx, window.new_sy, window.new_xpixel, window.new_ypixel))
    });
    let Some((id, width, height, horizontal_pixels, vertical_pixels)) = resize else {
        return;
    };
    crate::log_debug!("server_client_check_window_resize: resizing window @{}", id.get());
    WindowResizes::new(core).resize(
        window_key,
        Size {
            width,
            height,
        },
        horizontal_pixels as i32,
        vertical_pixels as i32,
    );
}

pub(super) fn server_client_handle_resize_due(pane: &Pane, due: DueDeadline) {
    let Some(key) = pane.key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneResize {
        return;
    }
    crate::log_debug!(
        "server_client_handle_resize_due: %{} resize timer expired",
        pane.id
            .get()
    );
}

pub(super) fn check_pane_resize(core: &CoreState, key: PaneKey, pixels: Size) {
    // The ioctl and deadline table do not re-enter the pane registry.
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("maintained pane disappeared");
        let owner = DeadlineOwner::Pane(key);
        if !pane.has_pending_resizes() || core.is_armed(owner, DeadlineKind::PaneResize) {
            return;
        }
        crate::log_debug!(
            "server_client_check_pane_resize: %{} needs to be resized",
            pane.id
                .get()
        );
        for resize in pane.pending_resizes() {
            let (old_width, old_height) = resize.old_size();
            let (width, height) = resize.size();
            crate::log_debug!("queued resize: {old_width}x{old_height} -> {width}x{height}");
        }
        let (resize, needs_follow_up) = pane
            .take_pending_resize()
            .expect("pending resize disappeared");
        let (width, height) = resize.size();
        let size = Size {
            width,
            height,
        };
        window_pane_send_resize(pane, size, pixels);
        let delay = Duration::from_millis(if needs_follow_up { 10 } else { 250 });
        let order = pane
            .resize_deadline_order
            .expect("registered pane has no resize deadline order");
        if core
            .try_arm(owner, DeadlineKind::PaneResize, order, Instant::now() + delay)
            .is_err()
        {
            crate::fatalx!("out of memory");
        }
    });
}

pub(super) fn check_pane_buffer(core: &CoreState, key: PaneKey) {
    let (pane_id, base_offset, mut minimum, input_length, clients) = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("maintained pane disappeared");
        let minimum = if pane
            .pipe_descriptor()
            .is_some()
        {
            pane.offset
                .used
                .min(
                    pane.pipe_offset
                        .used,
                )
        } else {
            pane.offset
                .used
        };
        (pane.id, pane.base_offset, minimum, pane.input_len(), registry.client_keys())
    });

    // Control cursor reads re-enter the registry, so no pane borrow crosses them.
    let mut reads_blocked = true;
    let mut attached_clients = 0;
    for client_key in clients {
        let flags = core.with_registry(|registry| {
            let client = registry.active_client(client_key)?;
            client.session_key()?;
            Some(client.flags)
        });
        let Some(flags) = flags else {
            continue;
        };
        attached_clients += 1;
        if !flags.contains(ClientFlags::CONTROL) {
            reads_blocked = false;
            continue;
        }
        let read_state = core
            .control_clients()
            .context(client_key)
            .pane_offset(pane_id);
        if !read_state.blocked {
            reads_blocked = false;
        }
        let Some(offset) = read_state.offset else {
            continue;
        };
        let new_size = input_length - Pane::consumed_input(base_offset, offset, input_length);
        core.with_registry(|registry| {
            let client = registry
                .client(client_key)
                .expect("buffer client disappeared");
            crate::log_debug!(
                "server_client_check_pane_buffer: {} has {} bytes used and {} left for %{}",
                LogBytes(client.name()),
                offset.used - base_offset,
                new_size,
                pane_id.get(),
            );
        });
        minimum = minimum.min(offset.used);
    }
    if attached_clients == 0 {
        reads_blocked = false;
    }
    minimum -= base_offset;
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("maintained pane disappeared");
        if minimum != 0 {
            crate::log_debug!(
                "server_client_check_pane_buffer: %{} has {} minimum (of {}) bytes used",
                pane_id.get(),
                minimum,
                pane.input_len(),
            );
            pane.drain_input(minimum);
            pane.base_offset += minimum;
        }
        crate::log_debug!(
            "server_client_check_pane_buffer: pane %{} is {}",
            pane_id.get(),
            if reads_blocked { "off" } else { "on" },
        );
        crate::runtime::probe::observe_pane_maintenance(pane_id.get(), attached_clients, reads_blocked, || {
            (
                pane.input_len(),
                pane.pipe_descriptor()
                    .is_some(),
                pane.pipe_queue(),
            )
        });
        pane.set_read_enabled(!reads_blocked);
    });
}

fn server_client_repeat_deadline(core: &CoreState, key: ClientKey) {
    let session = core.with_registry(|registry| {
        let client = registry
            .client(key)
            .expect("deadline client disappeared");
        client
            .flags
            .contains(ClientFlags::REPEAT)
            .then_some(client.session_key())
    });
    let Some(session) = session else { return };
    let name = default_key_table(core, session);
    let table = ClientKeys::activate_table(core, &name);
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(key)
            .expect("deadline client disappeared");
        client.set_key_table(table);
        client
            .flags
            .remove(ClientFlags::REPEAT);
        client
            .flags
            .insert(ClientFlags::REDRAW_STATUS);
    });
}

fn server_client_click_deadline(core: &CoreState, key: ClientKey) {
    crate::log_debug!("click timer expired");
    let click = core.with_registry(|registry| {
        let client = registry.client(key)?;
        client
            .flags
            .contains(ClientFlags::TRIPLE_CLICK)
            .then_some(client.click_event)
    });
    if let Some(mouse) = click {
        let event = KeyEvent {
            key: Key::DOUBLECLICK,
            m: mouse,
            ..KeyEvent::default()
        };
        let _ = server_client_handle_key(core, key, event, None);
    }
    core.with_registry_mut(|registry| {
        if let Some(client) = registry.client_mut(key) {
            client
                .flags
                .remove(ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK);
        }
    });
}

fn server_client_exit_deadline(core: &CoreState, key: ClientKey) {
    let Some(flags) = core.with_registry(|registry| {
        let client = registry.client(key)?;
        let flags = client.flags;
        if flags.intersects(ClientFlags::DEAD | ClientFlags::SUSPENDED) {
            return None;
        }
        if flags.contains(ClientFlags::EXITED) {
            crate::log_debug!("server_client_exit_timer: {} took too long to exit", LogBytes(client.name()));
        } else if flags.contains(ClientFlags::EXIT) {
            crate::log_debug!("server_client_exit_timer: {} took too long to flush", LogBytes(client.name()));
        }
        Some(flags)
    }) else {
        return;
    };
    if flags.contains(ClientFlags::EXITED) {
        server_client_lost(core, key);
    } else if flags.contains(ClientFlags::EXIT) {
        core.server_state()
            .with_process(|process| server_client_check_exit(core, key, process, true));
    }
}

pub(crate) fn server_client_handle_deadline(core: &CoreState, key: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(key), "client deadline owner changed");
    match due.kind {
        DeadlineKind::ClientOverlay => {
            server_client_clear_overlay(core, key);
        }
        DeadlineKind::ClientKeyRepeat => {
            server_client_repeat_deadline(core, key);
        }
        DeadlineKind::ClientClick => server_client_click_deadline(core, key),
        DeadlineKind::ClientExit => server_client_exit_deadline(core, key),
        _ => panic!("unexpected client deadline kind: {:?}", due.kind),
    }
}

pub(super) fn server_client_check_exit(core: &CoreState, key: ClientKey, process: &mut Process, force: bool) {
    let ready = core.with_registry_mut(|registry| {
        let Some(client) = registry.client_mut(key) else {
            return false;
        };
        if client
            .flags
            .intersects(ClientFlags::DEAD | ClientFlags::EXITED)
            || !client
                .flags
                .contains(ClientFlags::EXIT)
        {
            return false;
        }
        if client
            .flags
            .contains(ClientFlags::CONTROL)
        {
            let state = client
                .control_state_mut()
                .expect("control client missing state");
            if force {
                state.discard_all();
            } else {
                state.discard();
                if !state.all_done() {
                    client.start_exit_timer(core);
                    return false;
                }
            }
        }
        true
    });
    if !ready {
        return;
    }
    if !force {
        for file in file_keys(core, FileScope::Client(key)) {
            if file_pending_bytes(core, file) != 0 {
                core.with_registry(|registry| {
                    registry
                        .client(key)
                        .expect("exiting client disappeared")
                        .start_exit_timer(core)
                });
                return;
            }
        }
    }
    core.with_registry_mut(|registry| {
        registry
            .client_mut(key)
            .expect("exiting client disappeared")
            .flags
            .insert(ClientFlags::EXITED)
    });
    core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientExit);
    let (peer, message_type, data) = core.with_registry(|registry| {
        let client = registry
            .client(key)
            .expect("exiting client disappeared");
        client.start_exit_timer(core);
        let (message_type, data) = match client.exit_type {
            ClientExitType::Return => {
                let exit_message = client
                    .exit_message
                    .as_deref();
                let message_size = exit_message.map_or(0, |message| message.len() + 1);
                let mut data = Vec::new();
                if data
                    .try_reserve_exact(size_of::<i32>() + message_size)
                    .is_err()
                {
                    crate::fatalx!("out of memory");
                }
                data.extend_from_slice(
                    &client
                        .retval
                        .to_ne_bytes(),
                );
                if let Some(exit_message) = exit_message {
                    data.extend_from_slice(exit_message);
                    data.push(0);
                }
                (MessageType::MSG_EXIT, data)
            }
            ClientExitType::Shutdown => (MessageType::MSG_SHUTDOWN, Vec::new()),
            ClientExitType::Detach => {
                let session_name = build_c_string_or_fatal(|message| message.bytes(&client.exit_session));
                (client.exit_msgtype, session_name.into_bytes_with_nul())
            }
        };
        (client.peer_id(), message_type, data)
    });
    if let Some(peer) = peer.and_then(|peer| process.peer_mut(peer)) {
        let _ = peer.send(message_type, &data, None);
    }
}

pub fn server_client_remove_pane(core: &CoreState, pane_id: PaneId) {
    let pane_id = pane_id.get() as i32;
    core.with_registry_mut(|registry| {
        for key in registry.client_keys() {
            let client = registry
                .client_mut(key)
                .expect("active client disappeared");
            if client
                .tty
                .mouse_last_pane
                == pane_id
            {
                client
                    .tty
                    .mouse_last_pane = -1;
                client
                    .tty
                    .mouse_drag_update = None;
                client
                    .tty
                    .mouse_scrolling = false;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    mod buffer_consumers {
        use super::*;

        /// A pane with six binary bytes, four consumed by the parser and two by an optional pipe.
        fn buffered_pane(core: &CoreState, with_pipe: bool) -> PaneKey {
            let mut pane = Pane::empty();
            let (pty, _peer) = UnixStream::pair().unwrap();
            let mut endpoint = crate::app::endpoint::test_support::pending_endpoint(pty.into(), false, false);
            endpoint
                .ingress
                .extend_from_slice(b"a\0\xffbcd");
            pane.endpoint = Some(*endpoint);
            pane.base_offset = 100;
            pane.offset
                .used = 104;
            if with_pipe {
                let (pipe, _peer) = UnixStream::pair().unwrap();
                pane.pipe_endpoint =
                    Some(*crate::app::endpoint::test_support::pending_endpoint(pipe.into(), false, false));
                pane.pipe_offset
                    .used = 102;
            }
            core.with_registry_mut(|registry| {
                let key = registry
                    .try_insert_pane(Box::new(pane))
                    .unwrap_or_else(|_| panic!("pane registry full"));
                registry
                    .pane_mut(key)
                    .unwrap()
                    .key = Some(key);
                key
            })
        }

        /// Given no attached clients, when maintaining output, then parser-consumed bytes drain exactly once.
        #[test]
        fn no_clients_drain_only_parser_consumed_bytes() {
            // Given
            let core = crate::app::core::test_core();
            let pane = buffered_pane(&core, false);

            // When
            check_pane_buffer(&core, pane);
            check_pane_buffer(&core, pane);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(pane.base_offset, 104);
                assert_eq!(pane.new_data(pane.offset), b"cd");
                assert_eq!(pane.input_len(), 2);
            });
        }

        /// Given a slower pipe consumer, when maintaining output, then its unread binary bytes remain buffered.
        #[test]
        fn pipe_cursor_limits_the_drain() {
            // Given
            let core = crate::app::core::test_core();
            let pane = buffered_pane(&core, true);

            // When
            check_pane_buffer(&core, pane);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(pane.base_offset, 102);
                assert_eq!(pane.new_data(pane.pipe_offset), b"\xffbcd");
                assert_eq!(pane.input_len(), 4);
            });
        }

        /// Given an unattached control client, when maintaining output, then it cannot retain pane bytes.
        #[test]
        fn unattached_control_client_does_not_retain_output() {
            // Given
            let core = crate::app::core::test_core();
            let client = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .flags
                    .insert(ClientFlags::CONTROL);
            });
            let pane = buffered_pane(&core, false);

            // When
            check_pane_buffer(&core, pane);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                assert_eq!(pane.base_offset, 104);
                assert_eq!(pane.input_len(), 2);
            });
        }
    }

    mod resize_deadlines {
        use super::*;

        /// Given an empty resize queue, when checking it, then no resize deadline is armed.
        #[test]
        fn empty_queue_does_not_arm_a_timer() {
            // Given
            let core = crate::app::core::test_core();
            let (_, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);

            // When
            check_pane_resize(&core, pane, Size::default());

            // Then
            assert!(!core.is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize));
        }

        /// Given a resize returning to its original size, when a timer is armed, then the final resize waits.
        #[test]
        fn returning_to_the_start_waits_for_the_follow_up_timer() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_core();
            let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let order = core
                .allocate_deadline_order()
                .unwrap();
            core.with_registry_mut(|registry| {
                registry
                    .pin_window(window)
                    .unwrap();
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .resize_deadline_order = Some(order);
            });
            for width in [50, 40] {
                crate::mux::window::window_pane_resize(
                    &core,
                    pane,
                    Size {
                        width,
                        height: 24,
                    },
                );
            }

            // When
            for _ in 0..2 {
                check_pane_resize(&core, pane, Size::default());
            }

            // Then
            assert!(core.is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize));
            core.with_registry(|registry| {
                let pane = registry
                    .pane(pane)
                    .unwrap();
                let pending: Vec<_> = pane
                    .pending_resizes()
                    .map(|resize| resize.size())
                    .collect();
                assert_eq!(pending, [(40, 24)]);
            });

            // When
            core.disarm(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize);
            check_pane_resize(&core, pane, Size::default());

            // Then
            core.with_registry(|registry| {
                assert!(
                    !registry
                        .pane(pane)
                        .unwrap()
                        .has_pending_resizes()
                )
            });
            assert!(core.is_armed(DeadlineOwner::Pane(pane), DeadlineKind::PaneResize));
        }
    }
}
