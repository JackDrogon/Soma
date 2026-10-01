#![allow(unsafe_code)]

use super::*;
use crate::geometry::Size;

/// TTY event dispatch over stable client identities, ending each borrow before key or output dispatch.
pub(crate) struct ClientTtyEvents<'a> {
    core: &'a CoreState,
    key: ClientKey,
}

impl ClientTtyEvents<'_> {
    /// Processes the driver's bounded TTY turn in its original input/ack/terminal order.
    pub(crate) fn dispatch_turn(driver: &mut crate::app::driver::RoleDriver) {
        driver.dispatch_tty_turn(|io, event| {
            let source = match &event {
                TtyDriverEvent::Input {
                    source,
                    ..
                }
                | TtyDriverEvent::Ack {
                    source,
                    ..
                }
                | TtyDriverEvent::Terminal {
                    source,
                    ..
                } => *source,
            };
            let key = io
                .core()
                .with_registry(|registry| {
                    registry
                        .client_keys()
                        .into_iter()
                        .find(|&key| {
                            registry
                                .client(key)
                                .expect("active client disappeared")
                                .tty
                                .native
                                .source
                                == Some(source)
                        })
                });
            if let Some(key) = key {
                ClientTtyEvents {
                    core: io.core(),
                    key,
                }
                .handle(event);
            }
        });
    }

    fn handle(&self, event: TtyDriverEvent) {
        match event {
            TtyDriverEvent::Input {
                bytes,
                ..
            } => {
                let fed = self
                    .core
                    .with_registry_mut(|registry| {
                        let client = registry
                            .client_mut(self.key)
                            .expect("TTY client disappeared");
                        crate::terminal::tty_keys::tty_keys_feed(
                            &mut client
                                .tty
                                .input,
                            &bytes,
                        )
                    });
                if fed.is_err() {
                    crate::fatalx!("out of memory");
                }
                while crate::terminal::tty_keys::TtyKeys::new(self.core, self.key).next() {}
            }
            TtyDriverEvent::Ack {
                bytes,
                ..
            } => {
                let check_block = self
                    .core
                    .with_registry_mut(|registry| {
                        let client = registry
                            .client_mut(self.key)
                            .expect("TTY client disappeared");
                        if client.redraw == 0 {
                            return true;
                        }
                        client.redraw = client
                            .redraw
                            .saturating_sub(bytes);
                        false
                    });
                if check_block {
                    dispatch_client_tty_output(self.core, self.key, TtyOutputCommand::Block);
                }
            }
            TtyDriverEvent::Terminal {
                cause,
                ..
            } => {
                if matches!(cause, TtyTerminalCause::Cancelled) {
                    return;
                }
                let requested_stop = self
                    .core
                    .with_registry(|registry| {
                        registry
                            .client(self.key)
                            .expect("TTY client disappeared")
                            .tty
                            .native
                            .requested_stop
                    });
                if requested_stop.is_none() {
                    server_client_lost(self.core, self.key);
                }
            }
        }
    }
}

pub(crate) fn server_client_loop(core: &CoreState, driver: &mut crate::app::driver::RoleDriver) {
    driver.dispatch_deadline_turn(|io, due| {
        let core = io.core();
        match due.owner {
            DeadlineOwner::Tty {
                resource,
                epoch,
            } => {
                let client = core.with_registry(|registry| {
                    registry
                        .clients()
                        .find_map(|client| {
                            let tty = &client
                                .tty
                                .native;
                            (tty.resource == Some(resource)
                                && tty
                                    .source
                                    .is_some_and(|source| source.epoch() == epoch))
                            .then_some(
                                client
                                    .model_key
                                    .expect("TTY client key"),
                            )
                        })
                });
                if let Some(client) = client {
                    TtyClient::new(core, client).handle_deadline(due);
                }
            }
            DeadlineOwner::Input(_) => {
                input_handle_deadline(core, due);
            }
            DeadlineOwner::Client(key) => {
                let exists = core.with_registry(|registry| {
                    registry
                        .client(key)
                        .is_some()
                });
                if exists {
                    match due.kind {
                        DeadlineKind::ClientOverlay
                        | DeadlineKind::ClientKeyRepeat
                        | DeadlineKind::ClientClick
                        | DeadlineKind::ClientExit => server_client_handle_deadline(core, key, due),
                        DeadlineKind::ClientStatus | DeadlineKind::ClientMessage => {
                            status_handle_deadline(core, key, due)
                        }
                        DeadlineKind::ClientFormatCycle => {
                            crate::format::format_handle_cycle_due(core, key, due)
                        }
                        _ => {}
                    }
                }
            }
            DeadlineOwner::Session(_) => core
                .sessions()
                .handle_deadline(due),
            DeadlineOwner::Window(key) => {
                let exists = core.with_registry(|registry| {
                    let Some(window) = registry.window(key) else {
                        return false;
                    };
                    if due.kind == DeadlineKind::WindowName {
                        crate::mux::names::names_handle_due(window, due);
                    }
                    true
                });
                if exists {
                    match due.kind {
                        DeadlineKind::WindowSilenceAlert => {
                            crate::mux::alerts::alerts_handle_silence_due(core, key, due)
                        }
                        DeadlineKind::WindowOffset => {
                            crate::terminal::screen_write::screen_write_handle_offset_due(core, key, due)
                        }
                        _ => {}
                    }
                }
            }
            DeadlineOwner::Pane(key) => match due.kind {
                DeadlineKind::PaneResize => core.with_registry(|registry| {
                    if let Some(pane) = registry.pane(key) {
                        server_client_handle_resize_due(pane, due);
                    }
                }),
                DeadlineKind::PaneSynchronizedOutput => {
                    let pane = core.with_registry_mut(|registry| {
                        registry
                            .pane_mut(key)
                            .map(|pane| pane as *mut Pane)
                    });
                    if let Some(pane) = pane {
                        // SAFETY: the registered pane stays live during this synchronous call;
                        // the registry borrow ends before synchronized output can re-enter it.
                        unsafe {
                            crate::terminal::screen_write::screen_write_handle_synchronized_output_due(
                                core, pane, due,
                            )
                        };
                    }
                }
                DeadlineKind::PaneScrollbar => {
                    let exists = core.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    });
                    if exists {
                        crate::mux::window::window_pane_handle_scrollbar_due(core, key, due)
                    }
                }
                _ => {}
            },
            DeadlineOwner::Role if due.kind == DeadlineKind::AlertsDispatch => {
                crate::mux::alerts::alerts_handle_dispatch_due(core, due);
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::ServerTidy => {
                crate::app::server::server_handle_tidy_due(core);
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::Redraw => {
                server_client_handle_redraw_due(due);
            }
            DeadlineOwner::RunShell(_) => {
                crate::command::cmd_run_shell::cmd_run_shell_handle_deadline(io, due);
            }
            DeadlineOwner::Monitor(_) => {
                crate::events::monitor::monitor_handle_deadline(io, due);
            }
            DeadlineOwner::UiMode {
                pane: key,
                instance,
            } => {
                let mode = core.with_registry(|registry| {
                    registry
                        .pane(key)
                        .and_then(|pane| pane.mode_id(instance))
                });
                if let Some(mode) = mode {
                    match due.kind {
                        DeadlineKind::WindowClock => {
                            crate::ui::window_clock::window_clock_handle_deadline(core, mode, due)
                        }
                        DeadlineKind::DisplayPanes => {
                            crate::ui::window_panes::window_panes_handle_deadline(core, mode, due)
                        }
                        DeadlineKind::CopyDrag | DeadlineKind::CopyRefresh => {
                            crate::ui::window_copy::window_copy_handle_deadline(core, mode, due)
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    });
    for window_key in core
        .windows()
        .keys()
    {
        server_client_check_window_resize(core, window_key);
    }
    let windows = core
        .windows()
        .keys();
    for key in windows {
        let panes = core.with_registry(|registry| {
            let Some(window) = registry.window(key) else {
                return smallvec::SmallVec::<[_; 8]>::new();
            };
            window
                .pane_keys()
                .collect()
        });
        for key in panes {
            let mode_id = core.with_registry(|registry| {
                let pane = registry.pane(key)?;
                if pane
                    .flags
                    .contains(PaneFlags::STYLECHANGED)
                {
                    pane.current_mode_id()
                } else {
                    None
                }
            });
            if let Some(mode_id) = mode_id {
                core.modes()
                    .with_mode(mode_id, |mode| mode.style_changed());
            }
        }
    }
    for key in active_client_keys(core) {
        let Some(terminal) = core.with_registry(|registry| {
            Some(
                registry
                    .client(key)?
                    .flags
                    .contains(ClientFlags::TERMINAL),
            )
        }) else {
            continue;
        };
        let client = ClientView::new(core, key);
        if terminal {
            match TtyDriver::new(core, key, driver).drive() {
                crate::terminal::tty::TtyDriveOutcome::Suspended => {
                    let lock = client.update(|client| {
                        client
                            .flags
                            .insert(ClientFlags::SUSPENDED);
                        client
                            .tty
                            .native
                            .pending_lock
                            .take()
                    });
                    if let Some(command) = lock {
                        let _ = client.send(MessageType::MSG_LOCK, &command);
                    } else {
                        let _ = client.send(MessageType::MSG_SUSPEND, &[]);
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::Closed {
                    notify_peer,
                } => {
                    if notify_peer {
                        let _ = client.send(MessageType::MSG_EXITED, &[]);
                    }
                    if client.read(|client| {
                        client
                            .flags
                            .contains(ClientFlags::DEAD)
                    }) {
                        server_client_lost_finish(core, key);
                        continue;
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::None => {}
            }
        }
        core.server_state()
            .with_process(|process| {
                server_client_check_exit(core, key, process, false);
            });
        let has_current = core.with_registry(|registry| {
            registry
                .client_session(key)
                .is_some_and(|session| {
                    session
                        .current_key()
                        .and_then(|key| registry.winlink(key))
                        .is_some()
                })
        });
        if has_current {
            Client::check_modes(core, key);
            ClientRedraw::new(core, key).check();
            server_client_reset_state(core, key);
            client.update(|client| {
                if client
                    .flags
                    .contains(ClientFlags::TERMINAL)
                    && !client
                        .flags
                        .contains(ClientFlags::CONTROL)
                {
                    client
                        .tty
                        .submit_output();
                }
            });
        }
    }
    for window_key in core
        .windows()
        .keys()
    {
        let Some((pixels, panes)) = core.with_registry(|registry| {
            let window = registry.window(window_key)?;
            let pixels = Size {
                width: window.xpixel,
                height: window.ypixel,
            };
            let panes: smallvec::SmallVec<[_; 8]> = window
                .pane_keys()
                .collect();
            Some((pixels, panes))
        }) else {
            continue;
        };
        for pane_key in panes {
            let has_descriptor = core.with_registry(|registry| {
                let pane = registry
                    .pane(pane_key)
                    .expect("maintained pane disappeared");
                pane.descriptor()
                    .is_some()
            });
            if has_descriptor {
                check_pane_resize(core, pane_key, pixels);
                check_pane_buffer(core, pane_key);
            }
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("maintained pane disappeared");
                pane.flags
                    .remove(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::ACTIVITY);
            });
        }
        check_window_name(core, window_key);
    }
    for window_key in core
        .windows()
        .keys()
    {
        let panes = core.with_registry(|registry| {
            let Some(window) = registry.window(window_key) else {
                return smallvec::SmallVec::<[_; 8]>::new();
            };
            window
                .pane_keys()
                .collect()
        });
        for pane_key in panes {
            let exists = core.with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .is_some()
            });
            if exists {
                window_pane_send_theme_update(core, pane_key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod window_order {
        /// Given two registered windows, when taking the loop snapshot, then public ID order is preserved.
        #[test]
        fn snapshots_follow_public_window_order() {
            // Given
            let core = crate::app::core::test_core();
            let (first, _, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);
            let (second, _, _) = crate::mux::layout::test_support::split_window(&core, 81, 24);

            // When
            let keys = core
                .windows()
                .keys();

            // Then
            assert_eq!(keys.as_slice(), [first, second]);
            assert_eq!(
                keys,
                core.windows()
                    .keys()
            );
        }
    }

    mod tty_dispatch {
        use super::*;
        use crate::runtime::flow::ResourceEpoch;
        use crate::runtime::identity::{IoEpoch, ResourceId};

        /// Given pending redraw bytes, when an oversized ack and cancellation arrive, then neither blocks output nor tears down the client.
        #[test]
        fn redraw_ack_saturates_and_cancellation_does_not_restart_teardown() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
            let source = ResourceEpoch::new(ResourceId::new(1, 1).unwrap(), IoEpoch::INITIAL);
            let key = crate::control::test_support::queued_client(
                driver
                    .io_context()
                    .core(),
            );
            driver
                .io_context()
                .core()
                .with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    client.redraw = 4;
                    client
                        .tty
                        .flags
                        .insert(TtyFlags::NO_BLOCK);
                    client
                        .tty
                        .native
                        .source = Some(source);
                });
            let events = driver
                .io_context()
                .tty_events();
            events
                .try_send(TtyDriverEvent::Ack {
                    source,
                    bytes: 12,
                })
                .unwrap_or_else(|_| panic!("ack queue full"));
            events
                .try_send(TtyDriverEvent::Terminal {
                    source,
                    cause: TtyTerminalCause::Cancelled,
                })
                .unwrap_or_else(|_| panic!("terminal queue full"));

            // When
            ClientTtyEvents::dispatch_turn(&mut driver);

            // Then
            driver
                .io_context()
                .core()
                .with_registry(|registry| {
                    let client = registry
                        .client(key)
                        .unwrap();
                    assert_eq!(client.redraw, 0);
                    assert!(
                        client
                            .tty
                            .flags
                            .contains(TtyFlags::NO_BLOCK),
                        "redraw ack attempted output blocking"
                    );
                    assert!(!client.teardown_started, "cancelled event started teardown");
                });
        }
    }
}
