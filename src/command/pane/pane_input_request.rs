use crate::client::file::{ClientFileEvent, ClientFiles};
use crate::client::{ClientBorrow, ClientView};
use crate::command::CommandBorrow;
use crate::command::file_operations::FileOperation;
use crate::command::queue::queues::CommandQueues;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{MuxError, Result};
use crate::kernel::model_key::{ClientFileKey, ClientKey, PaneKey};
use crate::kernel::queue_item::QueueItemId;
use crate::mux::window::PaneFlags;
use std::cell::Cell as FileKeyCell;
use std::io;
use std::rc::Rc;

/// A borrowed stdin event; completion bytes are drained but never parsed.
enum PaneInputEvent<'a> {
    Data {
        bytes: &'a [u8],
    },
    Done {
        result: io::Result<&'a [u8]>,
    },
    WriteProgress,
}

/// The target decision to apply before inspecting the retained client's flags.
struct PaneInputTarget {
    exists: bool,
    request_client_exit: bool,
}

/// A stdin stream's callback-owned pane, queue item and retained client.
/// Mirrors `struct window_pane_input_data`; pane/item keys are non-owning, while one client pin
/// is acquired before file callbacks can run and explicitly released at the terminal consumption point.
pub(crate) struct PaneInputRequest {
    item: QueueItemId,
    pane: PaneKey,
    client: ClientKey,
    file: Rc<FileKeyCell<Option<ClientFileKey>>>,
}

impl PaneInputRequest {
    /// Starts stdin for an empty pane; `false` means the command must not wait for input.
    /// Port of `window_pane_start_input()`; requires a live pane and queue item with a client.
    /// `PaneNotEmpty` takes precedence over dead/exited/attached-client rejection. On admission,
    /// retains the client before scheduling the read, which may complete synchronously during shutdown.
    /// # Panics
    /// The queue item must have a client, and the pane and client must remain registered during admission.
    pub(crate) fn start(command: CommandBorrow<'_>, pane: PaneKey, item: QueueItemId) -> Result<bool> {
        let client = CommandQueues::new(command)
            .item(item)
            .client_key();
        let client = client.expect("stdin command has no client");
        let admitted = command
            .clients()
            .with_registry_and_clients(|models, clients| -> Result<bool> {
                let pane = models
                    .pane(pane)
                    .expect("stdin pane disappeared");
                if !pane
                    .flags()
                    .contains(PaneFlags::EMPTY)
                {
                    return Err(MuxError::PaneNotEmpty.into());
                }
                let client = clients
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
        };
        // Reads can complete synchronously during shutdown, so the callback must already own its pin.
        ClientView::new(command.clients(), client).retain();
        let operation = FileOperation::PaneInput {
            request,
        };
        let admission = ClientFiles::new(command.clients()).read(Some(client), b"-", true);
        file.set(operation.admit(command, Some(client), admission));
        Ok(true)
    }

    /// Balances the request's client pin at its terminal consumption point, outside file storage borrows.
    pub(crate) fn release(self, clients: ClientBorrow<'_>) {
        ClientView::new(clients, self.client).release();
    }

    /// Port of `window_pane_input_callback()`; parses data only while the indexed pane and client remain live.
    /// Cancels on missing/detached pane or dead client, requests client exit for a missing pane,
    /// and resumes a current queue item on completion/error without parsing leftover completion bytes.
    /// Returns the byte count to drain; write-progress events return zero without looking up owners.
    /// # Panics
    /// The retained client must remain registered, and the queue item must exist when completion inspects it.
    fn handle_event(&self, command: CommandBorrow<'_>, event: PaneInputEvent<'_>) -> usize {
        let (buffer, completed) = match event {
            PaneInputEvent::Data {
                bytes,
                ..
            } => (bytes, false),
            PaneInputEvent::Done {
                result,
                ..
            } => (result.unwrap_or(&[]), true),
            PaneInputEvent::WriteProgress => return 0,
        };
        let file = FileKeyCell::get(&self.file);
        let clients = command.clients();
        let cancel = clients.with_registry_and_clients_mut(|models, clients| {
            let target = {
                // Detached storage is no longer a live input target, even before it is reclaimed.
                let exists = models
                    .pane(self.pane)
                    .is_some_and(|pane| models.pane_key_by_id(pane.id()) == Some(self.pane));
                PaneInputTarget {
                    exists,
                    request_client_exit: file.is_some() && !exists,
                }
            };
            let client = clients
                .client_mut(self.client)
                .expect("retained stdin client disappeared");
            if target.request_client_exit {
                client.set_exit_status(1);
                client.request_exit();
            }
            let flags = client.flags();
            !target.exists || flags.contains(ClientFlags::DEAD)
        });
        if let Some(file) = file
            && cancel
        {
            ClientFiles::new(clients).cancel(file);
        } else if file.is_none() || completed {
            let item = CommandQueues::new(command).item(self.item);
            if item.is_current() {
                clients
                    .queue()
                    .continue_item(self.item);
            }
        } else {
            crate::server::pane_input::parse_buffer(command.server(), self.pane, buffer);
        }
        buffer.len()
    }
}

/// Converts the file protocol event without changing the pane-input callback's data or completion path.
pub(in crate::command) fn on_file_input(
    command: CommandBorrow<'_>,
    request: &PaneInputRequest,
    _client: Option<ClientKey>,
    event: ClientFileEvent<'_>,
) -> usize {
    let event = match event {
        ClientFileEvent::Data {
            bytes,
        } => PaneInputEvent::Data {
            bytes,
        },
        ClientFileEvent::Done {
            result,
            ..
        } => PaneInputEvent::Done {
            result,
        },
        ClientFileEvent::WriteProgress => PaneInputEvent::WriteProgress,
    };
    request.handle_event(command, event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::client::ExitReply;
    use crate::kernel::error::Message;
    use crate::kernel::key::Key;
    use crate::mux::window::{Pane, PaneRecordsMut};

    /// An unrun global or client command item, without a command parser or peer.
    fn stdin_item(core: &CoreState, client: Option<ClientKey>) -> QueueItemId {
        core.client_borrow()
            .admission()
            .append(client, crate::command::test_support::empty_command(core))
    }

    /// An indexed empty pane that is eligible for stdin admission.
    fn empty_pane(core: &CoreState) -> PaneKey {
        core.mux_borrow()
            .with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.insert_flags(PaneFlags::EMPTY);
                PaneRecordsMut::new(registry).create_pane(pane)
            })
    }

    mod stdin_admission {
        use super::*;
        use crate::command::queue::cmdq_next;

        /// Given a nonempty pane, when stdin streaming starts, then the original error is returned.
        #[test]
        fn nonempty_pane_refused() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = crate::control::test_support::queued_client(core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .mark_dead()
                    });
                let item = stdin_item(core, Some(client));
                let pane = core
                    .mux_borrow()
                    .with_registry_mut(|registry| {
                        let pane = Box::new(Pane::empty());
                        PaneRecordsMut::new(registry).create_pane(pane)
                    });

                // When
                let result = PaneInputRequest::start(core.command_borrow(), pane, item);

                // Then
                assert_eq!(
                    result
                        .unwrap_err()
                        .message(),
                    b"pane is not empty",
                    "nonempty pane takes precedence over dead client"
                );
                cmdq_next(core.command_borrow(), Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given an empty pane and an exited client, when stdin starts, then no request is scheduled.
        #[test]
        fn an_exited_client_does_not_start_streaming() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = crate::control::test_support::queued_client(core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .mark_exited()
                    });
                let item = stdin_item(core, Some(client));
                let pane = empty_pane(core);

                // When
                let result = PaneInputRequest::start(core.command_borrow(), pane, item);

                // Then
                assert!(!result.unwrap(), "exited client must not wait for stdin or produce an error");
                assert_eq!(
                    core.client_borrow()
                        .files()
                        .with_registry(|registry| registry
                            .client_file_keys_all()
                            .count()),
                    0,
                    "an exited client must not schedule a read"
                );
                cmdq_next(core.command_borrow(), Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given shutdown, when stdin completes synchronously, then its client pin is already owned and released.
        #[test]
        fn synchronous_completion_balances_the_request_pin() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = crate::control::test_support::queued_client(core);
                let item = stdin_item(core, Some(client));
                let pane = empty_pane(core);
                let clients = core.client_borrow();
                let pins = clients.with_clients(|clients| clients.client_pins(client));
                core.begin_shutdown();

                // When
                let result = PaneInputRequest::start(core.command_borrow(), pane, item);

                // Then
                assert!(result.unwrap(), "admitted stdin still returns wait on immediate completion");
                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    pins,
                    "request pin leaked"
                );
                assert_eq!(
                    clients
                        .files()
                        .with_registry(|registry| registry
                            .client_file_keys_all()
                            .count()),
                    0
                );
                cmdq_next(core.command_borrow(), Some(client), &mut io);
            })
            .unwrap();
        }

        /// Given no peer, when an admitted read fails, then completion is deferred and releases both file and request.
        #[test]
        fn a_deferred_read_error_releases_the_callback_and_client_pins() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                let (client, pins) = {
                    let client = crate::control::test_support::queued_client(core);
                    let item = stdin_item(core, Some(client));
                    let pane = empty_pane(core);
                    let pins = clients.with_clients(|clients| {
                        clients
                            .client_pins(client)
                            .unwrap()
                    });

                    // When
                    let result = PaneInputRequest::start(core.command_borrow(), pane, item);

                    // Then
                    assert!(result.unwrap(), "a read error must not change command admission");
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins + 2));
                    (client, pins)
                };
                let mut remaining = driver.file_done_turn_cutoff();
                driver.dispatch_file_work(&mut remaining);
                let mut io = driver.io_context();
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins));
                assert_eq!(
                    clients
                        .files()
                        .with_registry(|registry| registry
                            .client_file_keys_all()
                            .count()),
                    0
                );
                cmdq_next(core.command_borrow(), Some(client), &mut io);
            })
            .unwrap();
        }
    }

    mod stdin_events {
        use super::*;
        use crate::command::test_support::{completed_item, drain_global_queue};
        use crate::emulator::test_support::input::PaneFixture;

        /// Callback state for a live stdin file; the peerless read is not dispatched by these direct event tests.
        fn request(core: &CoreState, pane: PaneKey) -> PaneInputRequest {
            request_for_item(core, pane, stdin_item(core, None))
        }

        /// Callback state for a live stdin file whose command item is `item`.
        fn request_for_item(core: &CoreState, pane: PaneKey, item: QueueItemId) -> PaneInputRequest {
            let client = crate::control::test_support::queued_client(core);
            let clients = core.client_borrow();
            let _ = ClientFiles::new(clients).read(Some(client), b"-", false);
            let file = clients
                .files()
                .with_registry(|registry| {
                    registry
                        .client_file_keys_all()
                        .next()
                        .unwrap()
                });
            ClientView::new(clients, client).retain();
            PaneInputRequest {
                item,
                pane,
                client,
                file: Rc::new(FileKeyCell::new(Some(file))),
            }
        }

        /// Given chunked UTF-8 and an escape sequence, when stdin data arrives, then the pane parser retains both states.
        #[test]
        fn data_events_preserve_chunked_utf8_and_escape_sequences() {
            // Given: data events only reach the parser, so the request needs no queued stdin item to drain later.
            let item = completed_item();
            let mut builder = tokio::runtime::Builder::new_current_thread();
            let runtime = builder
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let request = request_for_item(fixture.core(), fixture.pane(), item);

            // When
            for bytes in [b"A\xe7".as_slice(), b"\x95\x8c\x1b[6", b"n"] {
                let consumed = request.handle_event(
                    fixture
                        .core()
                        .command_borrow(),
                    PaneInputEvent::Data {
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
            core.mux_borrow()
                .with_registry_mut(|registry| registry.detach_pane_index(pane));

            // When
            let consumed = request.handle_event(
                core.command_borrow(),
                PaneInputEvent::Data {
                    bytes: b"\xff\0",
                },
            );

            // Then
            assert_eq!(consumed, 2, "cancelled input must still be drained");
            let (reply, flags) = core
                .client_borrow()
                .with_clients(|clients| {
                    let client = clients
                        .client(request.client)
                        .unwrap();
                    (
                        client
                            .exit_reply()
                            .clone(),
                        client.flags(),
                    )
                });
            assert!(
                matches!(
                    reply,
                    ExitReply::Exit {
                        status: 1,
                        ..
                    }
                ),
                "a vanished pane must fail the client"
            );
            assert!(flags.contains(ClientFlags::EXIT), "a vanished pane must request client exit");
            drain_global_queue(core);
        }

        /// Given a dead client and a live pane, when data arrives, then cancellation does not mark the pane as missing.
        #[test]
        fn a_dead_client_cancels_without_a_missing_pane_exit() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(request.client)
                        .unwrap()
                        .mark_dead();
                });

            // When
            let consumed = request.handle_event(
                core.command_borrow(),
                PaneInputEvent::Data {
                    bytes: b"ignored",
                },
            );

            // Then
            assert_eq!(consumed, 7, "dead-client input must still be drained");
            let (reply, flags) = core
                .client_borrow()
                .with_clients(|clients| {
                    let client = clients
                        .client(request.client)
                        .unwrap();
                    (
                        client
                            .exit_reply()
                            .clone(),
                        client.flags(),
                    )
                });
            assert!(
                matches!(
                    reply,
                    ExitReply::Exit {
                        status: 0,
                        ..
                    }
                ),
                "dead client must not acquire a missing-pane error"
            );
            assert!(!flags.contains(ClientFlags::EXIT), "live pane must not request client exit");
            drain_global_queue(core);
        }

        /// Given a completed stream, when success or error is delivered, then remaining bytes are drained, not parsed.
        #[test]
        fn completion_never_parses_remaining_bytes_and_drop_releases_the_pin() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            let client = request.client;
            let clients = core.client_borrow();
            let pins = clients.with_clients(|clients| {
                clients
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
                        core.command_borrow(),
                        PaneInputEvent::Done {
                            result,
                        }
                    ),
                    expected,
                    "completion must consume exactly the successful result bytes"
                );
            }
            request.release(clients);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins - 1));
            drain_global_queue(core);
        }

        /// Given a missing pane, when a write-progress event arrives, then it is ignored before any target lookup.
        #[test]
        fn write_progress_does_not_touch_the_input_target() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = empty_pane(&core);
            let request = request(&core, pane);
            core.mux_borrow()
                .with_registry_mut(|registry| registry.detach_pane_index(pane));

            // When
            let consumed = request.handle_event(core.command_borrow(), PaneInputEvent::WriteProgress);

            // Then
            assert_eq!(consumed, 0);
            let flags = core
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(request.client)
                        .unwrap()
                        .flags()
                });
            assert!(!flags.contains(ClientFlags::EXIT), "write progress must not run stdin cancellation");
            drain_global_queue(core);
        }
    }

    mod key_routing {
        use super::*;
        use crate::command::interaction::pane_input::send_key;
        use crate::emulator::keys::UnencodableKey;
        use crate::mux::pane_input_modes::PaneKeyInput;

        /// Given an input-disabled pane, when an ordinary key arrives, then it stays disabled and ignores it.
        #[test]
        fn input_disabled_panes_preserve_their_flags() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let pane = core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    let mut pane = Box::new(Pane::empty());
                    pane.insert_flags(PaneFlags::INPUTOFF);
                    PaneRecordsMut::new(registry).create_pane(pane)
                });

            // When
            let result = send_key(core.command_borrow(), pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "disabled input is ignored, not rejected");
            assert!(
                core.mux_borrow()
                    .with_registry(|registry| registry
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
            let pane = core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    PaneRecordsMut::new(registry).create_pane(Box::new(Pane::empty()))
                });

            // When
            let result = send_key(core.command_borrow(), pane, application_key(Key::from_char('x')));

            // Then
            assert_eq!(result, Ok(()), "a missing PTY must not reject an ordinary key");
        }

        /// Given a mouse key without its event, when routed, then it is rejected before pane lookup.
        #[test]
        fn a_mouse_key_requires_its_event() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let (pane, owner) = core
                .mux_borrow()
                .with_registry_mut(|registry| {
                    let pane = PaneRecordsMut::new(registry).create_pane(Box::new(Pane::empty()));
                    registry
                        .unpin_pane(pane)
                        .unwrap();
                    let owner = registry
                        .remove_pane(pane)
                        .unwrap();
                    (pane, owner)
                });
            drop(
                core.ui_borrow()
                    .panes()
                    .take(pane),
            );
            drop(owner);

            // When
            let result = send_key(core.command_borrow(), pane, application_key(Key::MOUSE));

            // Then
            assert_eq!(result, Err(UnencodableKey), "mouse input without an event is invalid");
        }

        /// A key sent directly to the application, without a client or mouse event.
        fn application_key(key: Key) -> PaneKeyInput<'static> {
            PaneKeyInput {
                client: None,
                key,
                mouse: None,
            }
        }
    }
}
