use super::*;
use crate::app::server_client::{ClientFlags, ClientView};
use crate::error::{MuxError, Result};
use std::{cell::Cell as FileKeyCell, sync::Weak};

/// A stdin stream's callback-owned pane, queue item and retained client.
pub(crate) struct PaneInputRequest {
    item: QueueItemId,
    pane: PaneKey,
    client: ClientKey,
    file: Rc<FileKeyCell<Option<ClientFileKey>>>,
    cleanup: Weak<CoreState>,
}

impl PaneInputRequest {
    /// Starts stdin for an empty pane; `false` means the command must not wait for input.
    pub(crate) fn start(core: &CoreState, pane: PaneKey, item: QueueItemId) -> Result<bool> {
        let client = core
            .command_queues()
            .item(item)
            .client_key();
        let client = client.expect("stdin command has no client");
        let admitted = core.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("stdin pane disappeared");
            let flags = pane.flags();
            if !flags.contains(PaneFlags::EMPTY) {
                return Err(MuxError::PaneNotEmpty);
            }
            let client = registry
                .client(client)
                .expect("stdin client disappeared");
            let flags = client.flags();
            let session = client.session_key();
            Ok(!flags.intersects(ClientFlags::DEAD | ClientFlags::EXITED) && session.is_none())
        })?;
        if !admitted {
            return Ok(false);
        }

        let file = Rc::new(FileKeyCell::new(None));
        let request = Self {
            item,
            pane,
            client,
            file: Rc::clone(&file),
            cleanup: core.cleanup_token(),
        };
        // Reads can complete synchronously during shutdown, so the callback must already own its pin.
        ClientView::new(core, client).retain();
        file.set(ClientFiles::new(core).read(
            Some(client),
            b"-",
            Some(Box::new(move |core, _, event| request.handle_event(core, event))),
        ));
        Ok(true)
    }

    fn handle_event(&self, core: &CoreState, event: ClientFileEvent<'_>) -> usize {
        let (buffer, completed) = match event {
            ClientFileEvent::Data {
                bytes,
                ..
            } => (bytes, false),
            ClientFileEvent::Done {
                result,
                ..
            } => (result.unwrap_or(&[]), true),
            ClientFileEvent::WriteProgress => return 0,
        };
        let file = FileKeyCell::get(&self.file);
        let cancel = core.with_registry_mut(|registry| {
            // Detached storage is no longer a live input target, even before it is reclaimed.
            let pane_exists = registry
                .pane(self.pane)
                .is_some_and(|pane| registry.pane_key_by_id(pane.id()) == Some(self.pane));
            let client = registry
                .client_mut(self.client)
                .expect("retained stdin client disappeared");
            if file.is_some() && !pane_exists {
                client.set_exit_status(1);
                client.request_exit();
            }
            !pane_exists
                || client
                    .flags()
                    .contains(ClientFlags::DEAD)
        });
        if let Some(file) = file
            && cancel
        {
            ClientFiles::new(core).cancel(file);
        } else if file.is_none() || completed {
            let item = core
                .command_queues()
                .item(self.item);
            if item.is_current() {
                core.command_queues()
                    .continue_item(self.item);
            }
        } else {
            input_parse_buffer(core, self.pane, buffer);
        }
        buffer.len()
    }
}

impl Drop for PaneInputRequest {
    fn drop(&mut self) {
        if let Some(core) = Weak::upgrade(&self.cleanup) {
            ClientView::new(&core, self.client).release();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;
    use bstr::BStr;

    /// An unrun global or client command item, without a command parser or peer.
    fn stdin_item(core: &CoreState, client: Option<ClientKey>) -> QueueItemId {
        core.command_queues()
            .append(
                client,
                crate::command::cmd_queue::QueueItemBatch::callback(b"stdin", |_, _| Ok(CmdFlow::Normal)),
            )
    }

    /// An indexed empty pane that is eligible for stdin admission.
    fn empty_pane(core: &CoreState) -> PaneKey {
        core.with_registry_mut(|registry| {
            let mut pane = Box::new(Pane::empty());
            pane.insert_flags(PaneFlags::EMPTY);
            PaneRecordsMut::new(registry).create_pane(pane)
        })
    }

    mod stdin_admission {
        use super::*;

        /// Given a nonempty pane, when stdin streaming starts, then the original error is returned.
        #[test]
        fn nonempty_pane_refused() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let mut io = driver.io_context();
                let core = io.core();
                let client = crate::control::test_support::queued_client(core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .mark_dead()
                });
                let item = stdin_item(core, Some(client));
                let pane = core.with_registry_mut(|registry| {
                    let pane = Box::new(Pane::empty());
                    PaneRecordsMut::new(registry).create_pane(pane)
                });

                // When
                let result = PaneInputRequest::start(core, pane, item);

                // Then
                assert_eq!(
                    result
                        .unwrap_err()
                        .message(),
                    b"pane is not empty",
                    "nonempty pane takes precedence over dead client"
                );
                crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given an empty pane and an exited client, when stdin starts, then no request is scheduled.
        #[test]
        fn an_exited_client_does_not_start_streaming() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let mut io = driver.io_context();
                let core = io.core();
                let client = crate::control::test_support::queued_client(core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .mark_exited()
                });
                let item = stdin_item(core, Some(client));
                let pane = empty_pane(core);

                // When
                let result = PaneInputRequest::start(core, pane, item);

                // Then
                assert!(!result.unwrap(), "exited client must not wait for stdin or produce an error");
                assert_eq!(
                    core.with_registry(|registry| registry
                        .client_file_keys_all()
                        .count()),
                    0,
                    "an exited client must not schedule a read"
                );
                crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given shutdown, when stdin completes synchronously, then its client pin is already owned and released.
        #[test]
        fn synchronous_completion_balances_the_request_pin() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let mut io = driver.io_context();
                let core = io.core();
                let client = crate::control::test_support::queued_client(core);
                let item = stdin_item(core, Some(client));
                let pane = empty_pane(core);
                let pins = core.with_registry(|registry| registry.client_pins(client));
                core.begin_shutdown();

                // When
                let result = PaneInputRequest::start(core, pane, item);

                // Then
                assert!(result.unwrap(), "admitted stdin still returns wait on immediate completion");
                assert_eq!(
                    core.with_registry(|registry| registry.client_pins(client)),
                    pins,
                    "request pin leaked"
                );
                assert_eq!(
                    core.with_registry(|registry| registry
                        .client_file_keys_all()
                        .count()),
                    0
                );
                crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given no peer, when an admitted read fails, then completion is deferred and releases both file and request.
        #[test]
        fn a_deferred_read_error_releases_the_callback_and_client_pins() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let (client, pins) = {
                    let io = driver.io_context();
                    let core = io.core();
                    let client = crate::control::test_support::queued_client(core);
                    let item = stdin_item(core, Some(client));
                    let pane = empty_pane(core);
                    let pins = core.with_registry(|registry| {
                        registry
                            .client_pins(client)
                            .unwrap()
                    });

                    // When
                    let result = PaneInputRequest::start(core, pane, item);

                    // Then
                    assert!(result.unwrap(), "a read error must not change command admission");
                    assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(pins + 2));
                    (client, pins)
                };
                let mut remaining = driver.file_done_turn_cutoff();
                crate::app::file::file_dispatch(&mut driver, &mut remaining);
                let mut io = driver.io_context();
                let core = io.core();
                assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(pins));
                assert_eq!(
                    core.with_registry(|registry| registry
                        .client_file_keys_all()
                        .count()),
                    0
                );
                crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
            })
            .unwrap();
        }
    }

    mod stdin_events {
        use super::*;

        /// Callback state for a live stdin file; the peerless read is not dispatched by these direct event tests.
        fn request(core: &CoreState, pane: PaneKey) -> PaneInputRequest {
            request_for_item(core, pane, stdin_item(core, None))
        }

        /// Callback state for a live stdin file whose command item is `item`.
        fn request_for_item(core: &CoreState, pane: PaneKey, item: QueueItemId) -> PaneInputRequest {
            let client = crate::control::test_support::queued_client(core);
            let _ = ClientFiles::new(core).read(Some(client), b"-", None);
            let file = core.with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .next()
                    .unwrap()
            });
            ClientView::new(core, client).retain();
            PaneInputRequest {
                item,
                pane,
                client,
                file: Rc::new(FileKeyCell::new(Some(file))),
                cleanup: core.cleanup_token(),
            }
        }

        /// Given chunked UTF-8 and an escape sequence, when stdin data arrives, then the pane parser retains both states.
        #[test]
        fn data_events_preserve_chunked_utf8_and_escape_sequences() {
            // Given: data events only reach the parser, so the request needs no queued stdin item to drain later.
            let item = crate::command::cmd_queue::test_support::completed_item();
            let mut builder = tokio::runtime::Builder::new_current_thread();
            let runtime = builder
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let request = request_for_item(fixture.core(), fixture.pane(), item);

            // When
            for bytes in [b"A\xe7".as_slice(), b"\x95\x8c\x1b[6", b"n"] {
                let consumed = request.handle_event(
                    fixture.core(),
                    ClientFileEvent::Data {
                        bytes,
                    },
                );
                assert_eq!(consumed, bytes.len(), "stdin must drain each complete data event");
            }

            // Then
            assert_eq!(fixture.replies(), b"\x1b[1;4R", "wide character or cursor-report parsing changed");
        }

        /// Given a detached pane whose storage remains live, when data arrives, then stdin is cancelled and the client exits.
        #[test]
        fn detached_pane_storage_is_not_an_input_target() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            core.with_registry_mut(|registry| registry.detach_pane_index(pane));

            // When
            let consumed = request.handle_event(
                &core,
                ClientFileEvent::Data {
                    bytes: b"\xff\0",
                },
            );

            // Then
            assert_eq!(consumed, 2, "cancelled input must still be drained");
            let (retval, flags) = core.with_registry(|registry| {
                let client = registry
                    .client(request.client)
                    .unwrap();
                (client.exit_status(), client.flags())
            });
            assert_eq!(retval, 1, "a vanished pane must fail the client");
            assert!(flags.contains(ClientFlags::EXIT), "a vanished pane must request client exit");
            crate::command::cmd_queue::test_support::drain_global_queue(core);
        }

        /// Given a dead client and a live pane, when data arrives, then cancellation does not mark the pane as missing.
        #[test]
        fn a_dead_client_cancels_without_a_missing_pane_exit() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(request.client)
                    .unwrap()
                    .mark_dead();
            });

            // When
            let consumed = request.handle_event(
                &core,
                ClientFileEvent::Data {
                    bytes: b"ignored",
                },
            );

            // Then
            assert_eq!(consumed, 7, "dead-client input must still be drained");
            let (retval, flags) = core.with_registry(|registry| {
                let client = registry
                    .client(request.client)
                    .unwrap();
                (client.exit_status(), client.flags())
            });
            assert_eq!(retval, 0, "dead client must not acquire a missing-pane error");
            assert!(!flags.contains(ClientFlags::EXIT), "live pane must not request client exit");
            crate::command::cmd_queue::test_support::drain_global_queue(core);
        }

        /// Given a completed stream, when success or error is delivered, then remaining bytes are drained, not parsed.
        #[test]
        fn completion_never_parses_remaining_bytes_and_drop_releases_the_pin() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            let client = request.client;
            let pins = core.with_registry(|registry| {
                registry
                    .client_pins(client)
                    .unwrap()
            });

            // When / Then
            for result in [Ok(b"not parsed".as_slice()), Err(std::io::Error::from(rustix::io::Errno::IO))] {
                let expected = match result {
                    Ok(bytes) => bytes.len(),
                    Err(_) => 0,
                };
                assert_eq!(
                    request.handle_event(
                        &core,
                        ClientFileEvent::Done {
                            path: BStr::new(b"-"),
                            result,
                        }
                    ),
                    expected,
                    "completion must consume exactly the successful result bytes"
                );
            }
            drop(request);
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(pins - 1));
            crate::command::cmd_queue::test_support::drain_global_queue(core);
        }

        /// Given a missing pane, when a write-progress event arrives, then it is ignored before any target lookup.
        #[test]
        fn write_progress_does_not_touch_the_input_target() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            core.with_registry_mut(|registry| registry.detach_pane_index(pane));

            // When
            let consumed = request.handle_event(&core, ClientFileEvent::WriteProgress);

            // Then
            assert_eq!(consumed, 0);
            let flags = core.with_registry(|registry| {
                registry
                    .client(request.client)
                    .unwrap()
                    .flags()
            });
            assert!(!flags.contains(ClientFlags::EXIT), "write progress must not run stdin cancellation");
            crate::command::cmd_queue::test_support::drain_global_queue(core);
        }
    }

    mod key_routing {
        use super::*;
        use crate::terminal::input_keys::UnencodableKey;

        /// Given an input-disabled pane, when an ordinary key arrives, then it stays disabled and ignores it.
        #[test]
        fn input_disabled_panes_preserve_their_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.insert_flags(PaneFlags::INPUTOFF);
                PaneRecordsMut::new(registry).create_pane(pane)
            });

            // When
            let result = core
                .panes()
                .send_key(pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "disabled input is ignored, not rejected");
            assert!(
                core.with_registry(|registry| registry
                    .pane(pane)
                    .unwrap()
                    .flags()
                    .contains(PaneFlags::INPUTOFF)),
                "key routing must preserve input-off"
            );
        }

        /// Given a registered pane without a PTY, when ordinary input arrives, then it is ignored.
        #[test]
        fn an_endpointless_pane_ignores_ordinary_keys() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = core.with_registry_mut(|registry| {
                PaneRecordsMut::new(registry).create_pane(Box::new(Pane::empty()))
            });

            // When
            let result = core
                .panes()
                .send_key(pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "a missing PTY must not reject an ordinary key");
        }

        /// Given a mouse key without its event, when routed, then it is rejected before pane lookup.
        #[test]
        fn a_mouse_key_requires_its_event() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = core.with_registry_mut(|registry| {
                let pane = PaneRecordsMut::new(registry).create_pane(Box::new(Pane::empty()));
                registry
                    .unpin_pane(pane)
                    .unwrap();
                registry
                    .remove_pane(pane)
                    .unwrap();
                pane
            });

            // When
            let result = core
                .panes()
                .send_key(pane, application_key(Key::MOUSE));

            // Then
            assert_eq!(result, Err(UnencodableKey), "mouse input without an event is invalid");
        }

        /// A key sent directly to the application, without a client or mouse event.
        fn application_key(key: Key) -> ModeKeyArgs<'static> {
            ModeKeyArgs {
                client: None,
                key,
                mouse: None,
            }
        }
    }
}
