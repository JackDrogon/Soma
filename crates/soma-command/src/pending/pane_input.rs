use std::cell::Cell as FileKeyCell;
use std::io;
use std::rc::Rc;

use soma_client::client_flags::ClientFlags;
use soma_client::file::client_file::ClientFileEvent;
use soma_client::file::client_files::ClientFiles;
use soma_error::error::{MuxError, Result};
use soma_id::model_key::{ClientFileKey, ClientKey, PaneKey};
use soma_id::queue_item::QueueItemId;
use soma_mux::window::flags::PaneFlags;
use soma_server::pane_input;
use soma_turn::completion::{self, Completer, Completion};

use crate::command_borrow::CommandBorrow;
use crate::pending::file_operation::FileOperation;
use crate::queue::command_pins::CommandPins;
use crate::queue::queues::CommandQueues;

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
/// is acquired before file callbacks can run and returned through the next safe release boundary.
pub struct PaneInputRequest {
    item: QueueItemId,
    pane: PaneKey,
    pins: CommandPins,
    file: Rc<FileKeyCell<Option<ClientFileKey>>>,
    sender: Option<Completer<()>>,
}

impl PaneInputRequest {
    /// Starts stdin for an empty pane; `None` means the command must not wait for input.
    /// Port of `window_pane_start_input()`; requires a live pane and queue item with a client.
    /// `PaneNotEmpty` takes precedence over dead/exited/attached-client rejection. On admission,
    /// retains the client before scheduling the read, which may complete synchronously during shutdown.
    /// # Panics
    /// The queue item must have a client, and the pane and client must remain registered during admission.
    pub fn start(
        command: CommandBorrow<'_>,
        pane: PaneKey,
        item: QueueItemId,
    ) -> Result<Option<Completion<()>>> {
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
            return Ok(None);
        }

        let (sender, receiver) = completion::completion();
        // Admission and callbacks share the file identity without retaining the request itself.
        let file = Rc::new(FileKeyCell::new(None));
        let request = Self {
            item,
            pane,
            pins: CommandPins::retain(command, Some(client), None, b"window_pane_start_input"),
            file: Rc::clone(&file),
            sender: Some(sender),
        };

        let operation = FileOperation::PaneInput {
            request,
        };
        let admission =
            ClientFiles::new(command.clients()).read(Some(client), b"-", /* continuation */ true);
        file.set(operation.admit(command, Some(client), admission));

        Ok(Some(receiver))
    }

    /// Port of `window_pane_input_callback()`; parses data only while the indexed pane and client remain live.
    /// Cancels on missing/detached pane or dead client, requests client exit for a missing pane,
    /// and signals a current queue item on completion/error without parsing leftover completion bytes.
    /// Returns the byte count to drain; write-progress events return zero without looking up owners.
    /// # Panics
    /// The retained client must remain registered, and the queue item must exist when completion inspects it.
    fn handle_event(&mut self, command: CommandBorrow<'_>, event: PaneInputEvent<'_>) -> usize {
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
        let client = self
            .pins
            .client()
            .expect("stdin request retains its client");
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
                .client_mut(client)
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
            if item.is_current()
                && let Some(sender) = self
                    .sender
                    .take()
            {
                sender.complete(());
            }
        } else {
            pane_input::parse_buffer(command.server(), self.pane, buffer);
        }

        buffer.len()
    }
}

/// Converts the file protocol event without changing the pane-input callback's data or completion path.
pub(crate) fn on_file_input(
    command: CommandBorrow<'_>,
    request: &mut PaneInputRequest,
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
    use soma_cell::geometry::Size;
    use soma_client::exit_reply::ExitReply;
    use soma_error::error::Message;
    use soma_mux::window::panes::Panes;

    use super::*;
    use crate::test_fixtures;
    use crate::test_fixtures::{CommandFixture, root};

    /// Both file terminal paths must drop the callback owner without synchronously unpinning its client.
    enum StreamEnd {
        Completion,
        Cancellation,
    }

    impl StreamEnd {
        /// `item` is a completed identity: only the pin's release point is under test, and the fixture's queue must
        /// be empty when it drops.
        fn exercise(self, item: QueueItemId) {
            use soma_client::file::client_files::FileAdmission;

            use crate::pending::file_operation;
            use crate::test_fixtures::root::{PaneFixture, control};

            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let command = core.command_borrow();
            let pane = fixture.pane();
            let client = control::queued_client(core);
            let clients = command.clients();
            let pins = clients
                .with_clients(|clients| clients.client_pins(client))
                .unwrap();
            let files = ClientFiles::new(clients);
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
            let admission = files.read(None, path.as_bytes(), /* continuation */ true);
            let FileAdmission::Admitted {
                file,
                ..
            } = &admission
            else {
                panic!("a local stream must be admitted");
            };
            let file = *file;
            let request = PaneInputRequest {
                item,
                pane,
                pins: CommandPins::retain(command, Some(client), None, b"window_pane_start_input"),
                file: Rc::new(FileKeyCell::new(Some(file))),
                sender: Some(completion::completion().0),
            };
            FileOperation::PaneInput {
                request,
            }
            .admit(command, None, admission);

            assert!(files.pending_bytes(file) > 0);
            file_operation::deliver_data(command, file);
            assert_eq!(files.pending_bytes(file), 0);
            command
                .command_state()
                .apply_releases(command);
            assert_eq!(
                clients.with_clients(|clients| clients.client_pins(client)),
                Some(pins + 1),
                "streaming keeps the input request's client pinned"
            );

            if matches!(self, Self::Cancellation) {
                files.cancel(file);
            }
            assert!(file_operation::deliver_completion(command, file));
            assert!(!file_operation::deliver_completion(command, file));
            assert_eq!(
                clients.with_clients(|clients| clients.client_pins(client)),
                Some(pins + 1),
                "operation destruction only queues the pin release"
            );

            command
                .command_state()
                .apply_releases(command);

            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins));
        }
    }

    #[test]
    fn streaming_completion_releases_the_request_pin_at_the_next_safe_boundary() {
        use soma_test_harness::local_runtime;

        let item = test_fixtures::completed_item();
        local_runtime::run_local(|| async { StreamEnd::Completion.exercise(item) }).unwrap();
    }

    #[test]
    fn cancelled_stream_releases_the_request_pin_at_the_next_safe_boundary() {
        use soma_test_harness::local_runtime;

        let item = test_fixtures::completed_item();
        local_runtime::run_local(|| async { StreamEnd::Cancellation.exercise(item) }).unwrap();
    }

    /// An unrun global or client command item, without a command parser or peer.
    fn stdin_item(core: &CommandFixture, client: Option<ClientKey>) -> QueueItemId {
        core.client_borrow()
            .admission()
            .append(client, test_fixtures::empty_command(core.client_borrow()))
    }

    /// An indexed empty pane that is eligible for stdin admission.
    fn empty_pane(core: &CommandFixture) -> PaneKey {
        let pane = root::pane(
            core,
            Size {
                width: 20,
                height: 5,
            },
        );
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::EMPTY);
            });
        pane
    }

    mod stdin_admission {
        use soma_test_harness::local_runtime;

        use super::*;
        use crate::queue::queues::cmdq_next;

        /// Given a nonempty pane, when stdin streaming starts, then the original error is returned.
        #[test]
        fn nonempty_pane_refused() {
            use crate::test_fixtures;
            use crate::test_fixtures::root::control;

            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = control::queued_client(core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::DEAD, ClientFlags::empty());
                    });
                let item = stdin_item(core, Some(client));
                let pane = root::pane(
                    core,
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(pane)
                            .unwrap()
                            .remove_flags(PaneFlags::EMPTY);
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
            use crate::test_fixtures;
            use crate::test_fixtures::root::control;

            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = control::queued_client(core);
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
                assert!(
                    result
                        .unwrap()
                        .is_none(),
                    "exited client must not wait for stdin or produce an error"
                );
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
            use crate::test_fixtures;
            use crate::test_fixtures::root::control;

            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let mut io = driver.io_context();
                let client = control::queued_client(core);
                let item = stdin_item(core, Some(client));
                let pane = empty_pane(core);
                let clients = core.client_borrow();
                let pins = clients.with_clients(|clients| clients.client_pins(client));
                core.begin_shutdown();

                // When
                let result = PaneInputRequest::start(core.command_borrow(), pane, item);

                // Then
                assert!(
                    result
                        .unwrap()
                        .is_some(),
                    "admitted stdin still returns wait on immediate completion"
                );
                assert_eq!(
                    clients.with_clients(|clients| clients.client_pins(client)),
                    pins.map(|pins| pins + 1)
                );
                core.command_borrow()
                    .command_state()
                    .apply_releases(core.command_borrow());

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
    }

    mod stdin_events {
        use super::*;
        use crate::test_fixtures::root::{PaneFixture, control};
        use crate::test_fixtures::{completed_item, drain_global_queue};

        /// Callback state for a live stdin file; the peerless read is not dispatched by these direct event tests.
        fn request(core: &CommandFixture, pane: PaneKey) -> PaneInputRequest {
            request_for_item(core, pane, stdin_item(core, None))
        }

        /// Callback state for a live stdin file whose command item is `item`.
        fn request_for_item(core: &CommandFixture, pane: PaneKey, item: QueueItemId) -> PaneInputRequest {
            let client = control::queued_client(core);
            let clients = core.client_borrow();
            let _ = ClientFiles::new(clients).read(Some(client), b"-", /* continuation */ false);
            let file = clients
                .files()
                .with_registry(|registry| {
                    registry
                        .client_file_keys_all()
                        .next()
                        .unwrap()
                });

            PaneInputRequest {
                item,
                pane,
                pins: CommandPins::retain(core.command_borrow(), Some(client), None, b"window_pane_start_input"),
                file: Rc::new(FileKeyCell::new(Some(file))),
                sender: Some(completion::completion().0),
            }
        }

        /// Given chunked UTF-8 and an escape sequence, when stdin data arrives, then the pane parser retains both states.
        #[test]
        fn data_events_preserve_chunked_utf8_and_escape_sequences() {
            use soma_test_harness::local_runtime;
            // Given: data events only reach the parser, so the request needs no queued stdin item to drain later.
            let item = completed_item();
            local_runtime::run_local(|| async {
                let fixture = PaneFixture::new(0);
                let mut request = request_for_item(fixture.core(), fixture.pane(), item);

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
            })
            .unwrap();
        }

        /// Given a detached pane whose storage remains live, when data arrives, then stdin is cancelled and the client exits.
        #[test]
        fn detached_pane_storage_is_not_an_input_target() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let pane = empty_pane(&core);
            let mut request = request(&core, pane);
            Panes::new(core.mux_borrow()).detach_destroyed_pane(pane);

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
                        .client(
                            request
                                .pins
                                .client()
                                .unwrap(),
                        )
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
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let pane = empty_pane(&core);
            let mut request = request(&core, pane);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(
                            request
                                .pins
                                .client()
                                .unwrap(),
                        )
                        .unwrap()
                        .apply_flags(ClientFlags::DEAD, ClientFlags::empty());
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
                        .client(
                            request
                                .pins
                                .client()
                                .unwrap(),
                        )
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
            use rustix::io as rustix_io;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let pane = empty_pane(&core);
            let mut request = request(&core, pane);
            let client = request
                .pins
                .client()
                .unwrap();
            let clients = core.client_borrow();
            let pins = clients.with_clients(|clients| {
                clients
                    .client_pins(client)
                    .unwrap()
            });

            // When / Then
            for result in [Ok(b"not parsed".as_slice()), Err(io::Error::from(rustix_io::Errno::IO))] {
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
            drop(request);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins));
            core.command_borrow()
                .command_state()
                .apply_releases(core.command_borrow());

            assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(pins - 1));
            drain_global_queue(core);
        }

        /// Given a missing pane, when a write-progress event arrives, then it is ignored before any target lookup.
        #[test]
        fn write_progress_does_not_touch_the_input_target() {
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let pane = empty_pane(&core);
            let mut request = request(&core, pane);
            Panes::new(core.mux_borrow()).detach_destroyed_pane(pane);

            // When
            let consumed = request.handle_event(core.command_borrow(), PaneInputEvent::WriteProgress);

            // Then
            assert_eq!(consumed, 0);
            let flags = core
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(
                            request
                                .pins
                                .client()
                                .unwrap(),
                        )
                        .unwrap()
                        .flags()
                });
            assert!(!flags.contains(ClientFlags::EXIT), "write progress must not run stdin cancellation");
            drain_global_queue(core);
        }
    }
}
