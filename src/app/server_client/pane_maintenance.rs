use super::*;

fn server_client_repeat_deadline(core: &CoreState, key: ClientKey) {
    let repeating = core.with_registry(|registry| {
        let client = registry
            .client(key)
            .expect("deadline client disappeared");
        client
            .flags()
            .contains(ClientFlags::REPEAT)
    });
    if !repeating {
        return;
    }
    let name = ClientView::new(core, key).default_key_table();
    let table = ClientKeys::activate_table(core, &name);
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(key)
            .expect("deadline client disappeared");
        client.set_key_table(table);
        client.set_repeating(false);
        client.request_status_redraw();
    });
}

fn server_client_click_deadline(core: &CoreState, key: ClientKey) {
    crate::log_debug!("click timer expired");
    let click = core.with_registry(|registry| {
        let client = registry.client(key)?;
        client
            .flags()
            .contains(ClientFlags::TRIPLE_CLICK)
            .then_some(client.click_event())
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
            client.set_click_pending(ClientFlags::empty());
        }
    });
}

fn server_client_exit_deadline(core: &CoreState, key: ClientKey) {
    let Some(flags) = core.with_registry(|registry| {
        let client = registry.client(key)?;
        let flags = client.flags();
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
        ClientView::new(core, key).lost();
    } else if flags.contains(ClientFlags::EXIT) {
        ClientView::new(core, key).check_exit(true);
    }
}

pub(crate) fn server_client_handle_deadline(core: &CoreState, key: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(key), "client deadline owner changed");
    match due.kind {
        DeadlineKind::ClientOverlay => {
            ClientView::new(core, key).clear_overlay();
        }
        DeadlineKind::ClientKeyRepeat => {
            server_client_repeat_deadline(core, key);
        }
        DeadlineKind::ClientClick => server_client_click_deadline(core, key),
        DeadlineKind::ClientExit => server_client_exit_deadline(core, key),
        _ => panic!("unexpected client deadline kind: {:?}", due.kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;
    use crate::mux::model::PaneKey;
    use std::os::unix::net::UnixStream;

    mod mouse_pane_removal {
        use super::*;

        /// Given clients dragging different panes, when one pane is removed, then only its routing is cleared.
        #[test]
        fn removal_forgets_only_the_matching_pane_and_keeps_the_drag() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let removed = test_support::register_test_client(&core, b"removed");
            let retained = test_support::register_test_client(&core, b"retained");
            for (key, pane) in [(removed, 42), (retained, 43)] {
                ClientView::new(&core, key).update(|client| {
                    let tty = client.tty_mut();
                    tty.note_drag(
                        crate::terminal::tty_keys::mouse_button::LEFT,
                        Point {
                            x: 3,
                            y: 4,
                        },
                    );
                    tty.set_last_mouse_pane(pane);
                    tty.set_drag_update(Some(update));
                    tty.set_drag_release(Some(update));
                    tty.grab_slider(7);
                });
            }

            // When
            ServerActions::new(&core).remove_pane(PaneId::new(42));

            // Then
            for (key, matches) in [(removed, true), (retained, false)] {
                ClientView::new(&core, key).read(|client| {
                    let tty = client.tty();
                    assert_eq!(tty.last_mouse_pane(), if matches { None } else { Some(43) });
                    assert_eq!(
                        tty.drag_update()
                            .is_none(),
                        matches
                    );
                    assert_eq!(tty.is_slider_scrolling(), !matches);
                    assert!(tty.is_dragging(), "pane removal ended the button drag");
                    assert!(
                        tty.drag_release()
                            .is_some(),
                        "pane removal cleared the release handler"
                    );
                    assert_eq!(tty.slider_grab(), 7);
                });
            }
        }

        fn update(_: &CoreState, _: ClientKey, _: &MouseEvent) {}
    }

    mod buffer_consumers {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};

        /// A pane with six binary bytes, four consumed by the parser and two by an optional pipe.
        async fn buffered_pane(core: &CoreState, driver: &mut RoleDriver, with_pipe: bool) -> PaneKey {
            let mut pane = Pane::empty();
            let (pty, mut peer) = UnixStream::pair().unwrap();
            let mut endpoint = crate::app::endpoint::test_support::pending_endpoint(pty.into(), true, false);
            crate::app::endpoint::test_support::receive_input(
                driver,
                |edit| edit(&mut endpoint),
                &mut peer,
                b"a\0\xffbcd",
            )
            .await;
            endpoint.set_read_enabled(false);
            pane.install_endpoint(*endpoint);
            pane.set_base_offset(100);
            if with_pipe {
                pane.output_offset_mut()
                    .used = 102;
                let (pipe, _peer) = UnixStream::pair().unwrap();
                pane.start_pipe(*crate::app::endpoint::test_support::pending_endpoint(
                    pipe.into(),
                    false,
                    false,
                ));
            }
            pane.output_offset_mut()
                .used = 104;
            core.with_registry_mut(|registry| {
                let key = registry.insert_pane(Box::new(pane));
                registry
                    .pane_mut(key)
                    .unwrap()
                    .bind(PaneId::new(0), key);
                key
            })
        }

        /// Given no attached clients, when maintaining output, then parser-consumed bytes drain exactly once.
        #[test]
        fn no_clients_drain_only_parser_consumed_bytes() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("test driver");
                let pane = buffered_pane(&core, &mut driver, false).await;

                // When
                ServerActions::new(&core).check_pane_buffer(pane);
                ServerActions::new(&core).check_pane_buffer(pane);

                // Then
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert_eq!(pane.base_offset(), 104);
                    assert_eq!(pane.new_data(*pane.output_offset()), b"cd");
                    assert_eq!(pane.input_len(), 2);
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given a slower pipe consumer, when maintaining output, then its unread binary bytes remain buffered.
        #[test]
        fn pipe_cursor_limits_the_drain() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("test driver");
                let pane = buffered_pane(&core, &mut driver, true).await;

                // When
                ServerActions::new(&core).check_pane_buffer(pane);

                // Then
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert_eq!(pane.base_offset(), 102);
                    assert_eq!(pane.new_data(*pane.pipe_offset()), b"\xffbcd");
                    assert_eq!(pane.input_len(), 4);
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given an unattached control client, when maintaining output, then it cannot retain pane bytes.
        #[test]
        fn unattached_control_client_does_not_retain_output() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).expect("test driver");
                let _client =
                    test_support::register_test_client_with_flags(&core, b"control", ClientFlags::CONTROL);
                let pane = buffered_pane(&core, &mut driver, false).await;

                // When
                ServerActions::new(&core).check_pane_buffer(pane);

                // Then
                core.with_registry(|registry| {
                    let pane = registry
                        .pane(pane)
                        .unwrap();
                    assert_eq!(pane.base_offset(), 104);
                    assert_eq!(pane.input_len(), 2);
                });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }
    }

    mod resize_deadlines {
        use super::*;

        /// Given an empty resize queue, when checking it, then no resize deadline is armed.
        #[test]
        fn empty_queue_does_not_arm_a_timer() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (_, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .clear_pending_resizes()
            });

            // When
            ServerActions::new(&core).check_pane_resize(pane, Size::default());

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
            let core = crate::app::core::test_support::test_core();
            let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            core.with_registry_mut(|registry| {
                registry
                    .pin_window(window)
                    .unwrap();
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .clear_pending_resizes();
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
                ServerActions::new(&core).check_pane_resize(pane, Size::default());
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
            ServerActions::new(&core).check_pane_resize(pane, Size::default());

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
