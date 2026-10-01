use super::*;
use crate::app::server_client::{ClientFlags, server_client_add_ref};
use crate::terminal::input_keys::UnencodableKey;
use smallvec::SmallVec;
use std::{cell::Cell as FileKeyCell, sync::Weak};

fn log_window_pane_input(operation: &str, bytes: &[u8]) {
    if !crate::app::log::log_enabled() {
        return;
    }
    let visible_length = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    crate::log_debug!("{}: {}", operation, LogBytes(&bytes[..visible_length]));
}

fn synchronized_panes(core: &CoreState, source: PaneKey) -> SmallVec<[PaneKey; 8]> {
    core.with_registry(|registry| {
        let source_pane = registry
            .pane(source)
            .expect("input source disappeared");
        let window = registry
            .window_storage(
                source_pane
                    .window_key()
                    .expect("input source has no window"),
            )
            .expect("input window disappeared");
        window
            .pane_keys()
            .filter(|&key| {
                let candidate = registry
                    .pane(key)
                    .expect("ordered pane disappeared");
                key != source
                    && candidate
                        .current_mode_id()
                        .is_none()
                    && candidate
                        .descriptor()
                        .is_some()
                    && !candidate
                        .flags
                        .contains(PaneFlags::INPUTOFF)
                    && candidate.is_visible(window)
            })
            .collect()
    })
}

fn window_pane_copy_paste(core: &CoreState, source: PaneKey, bytes: &[u8]) {
    for key in synchronized_panes(core, source) {
        if option_number(core, OptionOwner::Pane(key), b"synchronize-panes") != 0 {
            log_window_pane_input("window_pane_copy_paste", bytes);
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .expect("synchronized pane disappeared");
                pane.write(bytes);
            });
        }
    }
}

fn window_pane_copy_key(core: &CoreState, source: PaneKey, key: Key) {
    for candidate in synchronized_panes(core, source) {
        if option_number(core, OptionOwner::Pane(candidate), b"synchronize-panes") != 0 {
            let _ = input_key_pane(core, candidate, key, None);
        }
    }
}

pub fn window_pane_paste(core: &CoreState, pane_key: PaneKey, key: Key, bytes: &[u8]) {
    let accepts_paste = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("paste pane disappeared");
        if pane
            .current_mode_id()
            .is_some()
            || pane
                .descriptor()
                .is_none()
            || pane
                .flags
                .contains(PaneFlags::INPUTOFF)
        {
            return false;
        }
        // With no mode installed, the selected screen is the pane-owned base screen.
        if key.is_paste()
            && !pane
                .base()
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            return false;
        }
        true
    });
    if !accepts_paste {
        return;
    }
    log_window_pane_input("window_pane_paste", bytes);
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("paste pane disappeared");
        pane.write(bytes);
    });
    if option_number(core, OptionOwner::Pane(pane_key), b"synchronize-panes") != 0 {
        window_pane_copy_paste(core, pane_key, bytes);
    }
}

/// Routes a key to the pane's current mode or application without retaining a registry borrow.
pub(crate) fn window_pane_key(
    core: &CoreState,
    pane_key: PaneKey,
    mut args: ModeKeyArgs<'_>,
) -> Result<(), UnencodableKey> {
    let key = args.key;
    if key.is_mouse()
        && args
            .mouse
            .is_none()
    {
        return Err(UnencodableKey);
    }
    let (mode_id, accepts_input) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("key routing pane disappeared");
        (
            pane.current_mode_id(),
            pane.descriptor()
                .is_some()
                && !pane
                    .flags
                    .contains(PaneFlags::INPUTOFF),
        )
    });
    if let Some(mode_id) = mode_id {
        if !key.is_type(KeyType::MouseMove)
            && args
                .client
                .is_some()
        {
            args.key = key.without_flags();
            core.modes()
                .with_mode(mode_id, |mode| mode.key(args));
        }
        return Ok(());
    }
    if !accepts_input {
        return Ok(());
    }
    input_key_pane(
        core,
        pane_key,
        key,
        args.mouse
            .as_deref(),
    )?;
    if key.is_mouse() {
        return Ok(());
    }
    if option_number(core, OptionOwner::Pane(pane_key), b"synchronize-panes") != 0 {
        window_pane_copy_key(core, pane_key, key);
    }
    Ok(())
}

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
    pub(crate) fn start(core: &CoreState, pane: PaneKey, item: QueueItemId) -> Result<bool, &'static str> {
        let client = core
            .command_queues()
            .item(item)
            .client_key();
        let client = client.expect("stdin command has no client");
        let admitted = core.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("stdin pane disappeared");
            let flags = pane.flags;
            if !flags.contains(PaneFlags::EMPTY) {
                return Err("pane is not empty");
            }
            let client = registry
                .client(client)
                .expect("stdin client disappeared");
            let flags = client.flags;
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
        server_client_add_ref(core, client);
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
                .is_some_and(|pane| registry.pane_key_by_id(pane.id) == Some(self.pane));
            let client = registry
                .client_mut(self.client)
                .expect("retained stdin client disappeared");
            let flags = &mut client.flags;
            if file.is_some() && !pane_exists {
                client.retval = 1;
                flags.insert(ClientFlags::EXIT);
            }
            !pane_exists || flags.contains(ClientFlags::DEAD)
        });
        if let Some(file) = file
            && cancel
        {
            file_cancel(core, file);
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
            server_client_unref(&core, self.client);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bstr::BStr;
    use nix::errno::Errno;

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
            pane.flags
                .insert(PaneFlags::EMPTY);
            PaneRecordsMut::new(registry).create_pane(pane)
        })
    }

    mod stdin_admission {
        use super::*;

        /// Given a nonempty pane, when stdin streaming starts, then the original error is returned.
        #[test]
        fn a_nonempty_pane_rejects_stdin_before_client_exit_checks() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
                let mut io = driver.io_context();
                let core = io.core();
                let client = crate::control::test_support::queued_client(core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .flags
                        .insert(crate::app::server_client::ClientFlags::DEAD)
                });
                let item = stdin_item(core, Some(client));
                let pane = core.with_registry_mut(|registry| {
                    let pane = Box::new(Pane::empty());
                    PaneRecordsMut::new(registry).create_pane(pane)
                });

                // When
                let result = PaneInputRequest::start(core, pane, item);

                // Then
                assert_eq!(result, Err("pane is not empty"), "nonempty pane takes precedence over dead client");
                crate::command::cmd_queue::cmdq_next(Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given an empty pane and an exited client, when stdin starts, then no request is scheduled.
        #[test]
        fn an_exited_client_does_not_start_streaming() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
                let mut io = driver.io_context();
                let core = io.core();
                let client = crate::control::test_support::queued_client(core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .flags
                        .insert(crate::app::server_client::ClientFlags::EXITED)
                });
                let item = stdin_item(core, Some(client));
                let pane = empty_pane(core);

                // When
                let result = PaneInputRequest::start(core, pane, item);

                // Then
                assert_eq!(result, Ok(false), "exited client must not wait for stdin or produce an error");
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
                let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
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
                assert_eq!(result, Ok(true), "admitted stdin still returns wait on immediate completion");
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
                let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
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
                    assert_eq!(result, Ok(true), "a read error must not change command admission");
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
            let client = crate::control::test_support::queued_client(core);
            let item = stdin_item(core, None);
            let _ = ClientFiles::new(core).read(Some(client), b"-", None);
            let file = core.with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .next()
                    .unwrap()
            });
            server_client_add_ref(core, client);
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
            // Given
            let mut builder = tokio::runtime::Builder::new_current_thread();
            let runtime = builder
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = crate::terminal::input::test_support::PaneFixture::new(0);
            let request = request(fixture.core(), fixture.pane());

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
            let core = crate::app::core::test_core();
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
                (client.retval, client.flags)
            });
            assert_eq!(retval, 1, "a vanished pane must fail the client");
            assert!(flags.contains(ClientFlags::EXIT), "a vanished pane must request client exit");
            core.command_state()
                .discard_global_queue();
        }

        /// Given a dead client and a live pane, when data arrives, then cancellation does not mark the pane as missing.
        #[test]
        fn a_dead_client_cancels_without_a_missing_pane_exit() {
            // Given
            let core = crate::app::core::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(request.client)
                    .unwrap()
                    .flags
                    .insert(ClientFlags::DEAD);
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
                (client.retval, client.flags)
            });
            assert_eq!(retval, 0, "dead client must not acquire a missing-pane error");
            assert!(!flags.contains(ClientFlags::EXIT), "live pane must not request client exit");
            core.command_state()
                .discard_global_queue();
        }

        /// Given a completed stream, when success or error is delivered, then remaining bytes are drained, not parsed.
        #[test]
        fn completion_never_parses_remaining_bytes_and_drop_releases_the_pin() {
            // Given
            let core = crate::app::core::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            let client = request.client;
            let pins = core.with_registry(|registry| {
                registry
                    .client_pins(client)
                    .unwrap()
            });

            // When / Then
            for result in [Ok(b"not parsed".as_slice()), Err(Errno::EIO)] {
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
            core.command_state()
                .discard_global_queue();
        }

        /// Given a missing pane, when a write-progress event arrives, then it is ignored before any target lookup.
        #[test]
        fn write_progress_does_not_touch_the_input_target() {
            // Given
            let core = crate::app::core::test_core();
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
                    .flags
            });
            assert!(!flags.contains(ClientFlags::EXIT), "write progress must not run stdin cancellation");
            core.command_state()
                .discard_global_queue();
        }
    }

    mod key_routing {
        use super::*;

        /// Given an input-disabled pane, when an ordinary key arrives, then it stays disabled and ignores it.
        #[test]
        fn input_disabled_panes_preserve_their_flags() {
            // Given
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.flags
                    .insert(PaneFlags::INPUTOFF);
                PaneRecordsMut::new(registry).create_pane(pane)
            });

            // When
            let result = window_pane_key(&core, pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "disabled input is ignored, not rejected");
            assert!(
                core.with_registry(|registry| registry
                    .pane(pane)
                    .unwrap()
                    .flags
                    .contains(PaneFlags::INPUTOFF)),
                "key routing must preserve input-off"
            );
        }

        /// Given a registered pane without a PTY, when ordinary input arrives, then it is ignored.
        #[test]
        fn an_endpointless_pane_ignores_ordinary_keys() {
            // Given
            let core = crate::app::core::test_core();
            let pane = core.with_registry_mut(|registry| {
                PaneRecordsMut::new(registry).create_pane(Box::new(Pane::empty()))
            });

            // When
            let result = window_pane_key(&core, pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "a missing PTY must not reject an ordinary key");
        }

        /// Given a mouse key without its event, when routed, then it is rejected before pane lookup.
        #[test]
        fn a_mouse_key_requires_its_event() {
            // Given
            let core = crate::app::core::test_core();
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
            let result = window_pane_key(&core, pane, application_key(Key::MOUSE));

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
