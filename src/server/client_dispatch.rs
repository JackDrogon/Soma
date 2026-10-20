use crate::client::file::{FileScope, file_read_data, file_read_done, file_write_done, file_write_ready};
use crate::client::{
    ClientMessage, ClientView, CommandHandoff, FileFrame, IdentifiedClient, InstalledTerminal,
    dispatch_client_message, finish_identified_client, install_identified_terminal, redraw_resized_client,
    resume_client,
};
use crate::control::ControlClients;
use crate::events::{Notification, NotificationData};
use crate::ipc::{PeerMessage, decode_file_message, decode_file_result};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::Result;
use crate::kernel::model_key::ClientKey;
use crate::mux::session::Sessions;
use crate::process::MessageType;
use crate::process::ProcessIo;
use crate::runtime::IoContext;
use crate::server::ServerBorrow;
use crate::server::client_terminal;
use crate::server::window_resizes::WindowResizes;
use crate::server::{server_client_lost, set_client_session, update_latest_client};

/// Dispatches one retained client's peer frame, completing its effects before the next frame.
/// Dead clients ignore input; peer loss and malformed frames retain their original teardown points.
/// Command admission or startup work is returned to the role driver at this same point.
pub fn server_client_dispatch(
    server: ServerBorrow<'_>,
    key: ClientKey,
    message: Option<&mut PeerMessage>,
    io: &mut ProcessIo<'_>,
) -> Option<CommandHandoff> {
    // Step 1: handle loss before decoding frames; dead clients remain inert.
    let client = ClientView::new(server.clients(), key);
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::DEAD)
    }) {
        return None;
    }
    let Some(message) = message else {
        server_client_lost(server, key);
        return None;
    };
    let header = message.header();
    let Ok(message_type) = MessageType::try_from(header.message_type) else {
        return None;
    };
    // Step 2: client decoding finishes before the server executes cross-context effects.
    let result = dispatch_client_message(&client, message_type, message, io)
        .and_then(|request| dispatch_request(server, key, &client, request, message, io));
    match result {
        Ok(work) => return work,
        Err(_) => {
            // Preserve the invalid-frame diagnostic before peer teardown.
            let peer_id = client.read(|client| {
                crate::log_debug!("client {client:p} invalid message type {}", header.message_type);
                client
                    .peer_id()
                    .expect("live client is missing its peer")
            });
            io.process()
                .kill_peer(peer_id);
        }
    }
    None
}

/// Executes the decoded work at its original frame point; all failures share peer rejection above.
fn dispatch_request(
    server: ServerBorrow<'_>,
    key: ClientKey,
    client: &ClientView<'_>,
    request: Option<ClientMessage>,
    message: &PeerMessage,
    io: &mut ProcessIo<'_>,
) -> Result<Option<CommandHandoff>> {
    match request {
        Some(ClientMessage::Resize) => dispatch_resize(server, key, io.io()),
        Some(ClientMessage::Exiting) => dispatch_exiting(server, key),
        Some(ClientMessage::Wakeup) => dispatch_wakeup(server, key),
        Some(ClientMessage::Identified(identified)) => {
            let terminal = identify_transport(server, key, client, identified, io.io())?;
            return Ok(dispatch_identified(server, key, client, terminal, io.io()));
        }
        Some(ClientMessage::File(frame)) => {
            let scope = FileScope::Client(key);
            let borrow = server.clients();
            let invalid =
                || crate::kernel::error::Error::from(crate::kernel::error::IpcError::ClientMessageInvalid);
            let payload = message.payload();
            if let FileFrame::Read = frame {
                let ([stream], data) = decode_file_message(payload).ok_or_else(invalid)?;
                return Ok(file_read_data(borrow, scope, stream, data).map(CommandHandoff::FileData));
            }
            let (stream, result) = decode_file_result(payload).ok_or_else(invalid)?;
            match frame {
                FileFrame::WriteReady => file_write_ready(borrow, scope, stream, result),
                FileFrame::WriteDone => file_write_done(borrow, scope, stream, result),
                FileFrame::ReadDone => file_read_done(borrow, scope, stream, result),
                FileFrame::Read => unreachable!("MSG_READ returned above"),
            }
            return Ok(None);
        }
        Some(ClientMessage::Handoff(work)) => return Ok(Some(work)),
        None => {}
    }
    Ok(None)
}

/// Starts the selected transport immediately after identify commits its fields and transfers stdin.
/// Returns the terminal token which must be consumed after server-side resize.
pub(crate) fn identify_transport(
    server: ServerBorrow<'_>,
    key: ClientKey,
    client: &ClientView<'_>,
    identified: IdentifiedClient,
    io: &mut IoContext<'_>,
) -> Result<Option<InstalledTerminal>> {
    match identified {
        IdentifiedClient::Control => {
            ControlClients::new(server.control())
                .context(key)
                .start();
            Ok(None)
        }
        IdentifiedClient::Terminal(stdin) => install_identified_terminal(client, stdin, io),
    }
}

/// Captures the client target before reading public notification fields, without retaining client borrows.
pub(crate) fn client_notification(server: ServerBorrow<'_>, key: ClientKey) -> Box<NotificationData> {
    let target = ClientView::new(server.clients(), key).notification_target();
    NotificationData::for_client(
        server
            .control()
            .events(),
        key,
        target,
    )
}

/// Samples old geometry before latest-client effects, TTY resize, recalculation and synchronous notice.
/// The client decoder has validated an empty payload; control clients intentionally do nothing.
fn dispatch_resize(server: ServerBorrow<'_>, key: ClientKey, io: &mut IoContext<'_>) {
    let client = ClientView::new(server.clients(), key);
    let (flags, old_width, old_height) = client.read(|client| {
        let size = client
            .tty()
            .size();
        (client.flags(), size.width, size.height)
    });
    if flags.contains(ClientFlags::CONTROL) {
        return;
    }
    update_latest_client(server, key);
    client_terminal::resize(server, key, io.resources());
    client_terminal::repeat_requests(server, key, false);
    WindowResizes::new(server).recalculate_all(false);
    if redraw_resized_client(&client) {
        fire_resized(server, key, old_width, old_height);
    }
}

/// Publishes old and new terminal sizes after releasing the client borrow.
/// Port of `server_client_fire_resized()`; the target is resolved before the new size is read.
fn fire_resized(server: ServerBorrow<'_>, key: ClientKey, old_width: u32, old_height: u32) {
    let client = ClientView::new(server.clients(), key);
    let mut event = client_notification(server, key);
    let size = client.read(|client| {
        client
            .tty()
            .size()
    });
    event.set_uint(b"width", size.width);
    event.set_uint(b"height", size.height);
    event.set_uint(b"old_width", old_width);
    event.set_uint(b"old_height", old_height);
    crate::server::event_dispatch::fire(server, Notification::ClientResized(event));
}

/// Publishes client-created for a control or terminal client, then lets the client expire paste and
/// select first-client configuration; C fires the event before both, in the same identify frame.
fn dispatch_identified(
    server: ServerBorrow<'_>,
    key: ClientKey,
    client: &ClientView<'_>,
    terminal: Option<InstalledTerminal>,
    io: &IoContext<'_>,
) -> Option<CommandHandoff> {
    // Step 1: resize before marking TERMINAL and closing identify stdout.
    if let Some(terminal) = terminal {
        client_terminal::resize(server, key, io.resources());
        terminal.finish(client);
    }
    // Step 2: observers see the identified client before paste expiry and configuration selection.
    if client.read(|client| {
        client
            .flags()
            .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    }) {
        crate::server::event_dispatch::fire(
            server,
            Notification::ClientCreated(client_notification(server, key)),
        );
    }
    // Step 3: return the client's configuration work directly to the driver.
    finish_identified_client(client)
}

/// Detaches and recalculates before closing the TTY or acknowledging a non-TTY client.
fn dispatch_exiting(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    set_client_session(server, key, None);
    WindowResizes::new(server).recalculate_all(false);
    let terminal = client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::TERMINAL)
    });
    if terminal {
        client_terminal::close(server, key);
    } else {
        let _ = client.send(MessageType::MSG_EXITED, &[]);
    }
}

/// Commits wakeup state before size recalculation and session activity propagation.
fn dispatch_wakeup(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    let Some((session, now)) = resume_client(&client) else {
        return;
    };
    WindowResizes::new(server).recalculate_all(false);
    Sessions::new(server.mux()).update_activity(session, Some(now));
}

/// Port of `server_client_command_done()`: requests exit for an unattached
/// command client; otherwise enables control reads and sends terminal requests.
/// Runs after the command batch with its client still retained by the queue.
pub fn server_client_command_done(server: ServerBorrow<'_>, client_key: ClientKey) {
    // Step 1: finish the command client's attachment and exit decision.
    let flags = ClientView::new(server.clients(), client_key).update(|client| {
        if !client
            .flags()
            .contains(ClientFlags::ATTACHED)
        {
            client.apply_flags(ClientFlags::EXIT, ClientFlags::empty());
        }
        client.flags()
    });
    // Step 2: enable control reads before sending terminal requests for surviving clients.
    if !flags.contains(ClientFlags::EXIT) {
        if flags.contains(ClientFlags::CONTROL) {
            ControlClients::new(server.control())
                .context(client_key)
                .ready();
        }
        client_terminal::send_requests(server, client_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::driver::RoleDriver;
    use crate::client::Client;
    use crate::client::test_support::register_test_client_with_flags_and_session;
    use crate::events::{Events, probe};
    use crate::ipc::PeerMessageHeader;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::kernel::error::{Code, IpcError};
    use crate::kernel::geometry::Size;

    fn wire_message(message_type: MessageType, payload: &[u8]) -> PeerMessage {
        PeerMessage::new(
            PeerMessageHeader {
                message_type: u32::from(message_type),
                encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
                peer_id: 0,
                process_id: 0,
            },
            payload,
            None,
        )
    }

    /// C server-client.c:2598-2644 validates empty payloads before any resize/exit/resume effects.
    #[test]
    fn lifecycle_decoding_rejects_payloads_and_returns_requests_without_effects() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let key = register_test_client_with_flags_and_session(&core, b"decode", ClientFlags::SUSPENDED, None);
        let client = ClientView::new(core.client_borrow(), key);
        for message_type in
            [MessageType::MSG_RESIZE, MessageType::MSG_EXITING, MessageType::MSG_WAKEUP, MessageType::MSG_UNLOCK]
        {
            let mut io = driver.io_context();
            let rejected = dispatch_client_message(
                &client,
                message_type,
                &mut wire_message(message_type, b"x"),
                io.process_io(),
            );
            assert!(
                matches!(rejected, Err(error) if matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)))
            );
            let request = dispatch_client_message(
                &client,
                message_type,
                &mut wire_message(message_type, &[]),
                io.process_io(),
            )
            .unwrap();
            assert!(matches!(
                (message_type, request),
                (MessageType::MSG_RESIZE, Some(ClientMessage::Resize))
                    | (MessageType::MSG_EXITING, Some(ClientMessage::Exiting))
                    | (MessageType::MSG_WAKEUP | MessageType::MSG_UNLOCK, Some(ClientMessage::Wakeup))
            ));
            assert_eq!(client.read(Client::flags), ClientFlags::SUSPENDED);
        }
    }

    /// C server-client.c:2602-2612 skips control clients and marks ordinary clients after TTY resizing.
    #[test]
    fn resize_preserves_control_geometry_and_redraws_an_ordinary_client() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let size = Size {
            width: 37,
            height: 11,
        };
        for control in [true, false] {
            let flags = if control {
                ClientFlags::CONTROL
            } else {
                ClientFlags::empty()
            };
            let key = register_test_client_with_flags_and_session(&core, b"resize", flags, None);
            let client = ClientView::new(core.client_borrow(), key);
            client.update(|client| {
                client
                    .tty_mut()
                    .set_size(size, Size::default())
            });
            server_client_dispatch(
                core.server_borrow(),
                key,
                Some(&mut wire_message(MessageType::MSG_RESIZE, &[])),
                driver
                    .io_context()
                    .process_io(),
            );
            assert_eq!(
                client.read(|client| client
                    .tty()
                    .size()),
                if control {
                    size
                } else {
                    Size {
                        width: 80,
                        height: 24,
                    }
                }
            );
            assert_eq!(
                client
                    .read(Client::flags)
                    .contains(ClientFlags::ALL_REDRAW),
                !control
            );
        }
    }

    /// C server-client.c:2923-2944 fires client-created before paste expiry and first-client configuration.
    #[test]
    fn identify_publishes_created_before_paste_expiry_and_configuration() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let pasting = ClientFlags::BRACKET_PASTING;
        let key = crate::client::test_support::register_test_client_with_flags(
            &core,
            b"created",
            ClientFlags::CONTROL | pasting,
        );
        // Paste started at server second zero, so it has expired by the identify frame.
        core.turn_clock()
            .sample(100);
        let observed = Rc::new(RefCell::new(Vec::new()));
        let recorded = Rc::clone(&observed);
        let sink = Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(
            b"client-created",
            probe::sink(move |context| {
                let server = context.server();
                let clients = server.clients();
                let mux = server.mux();
                let flags = ClientView::new(clients, key).read(Client::flags);
                recorded
                    .borrow_mut()
                    .push((
                        flags.contains(pasting),
                        mux.globals()
                            .cfg_client(),
                    ));
            }),
        );

        let handoff = server_client_dispatch(
            core.server_borrow(),
            key,
            Some(&mut wire_message(MessageType::MSG_IDENTIFY_DONE, &[])),
            driver
                .io_context()
                .process_io(),
        );

        assert_eq!(*observed.borrow(), [(true, None)]);
        assert!(
            !ClientView::new(core.client_borrow(), key)
                .read(Client::flags)
                .contains(pasting)
        );
        assert!(matches!(handoff, Some(CommandHandoff::StartConfig)));
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .remove_sink(sink);
    }

    /// C server-client.c:2912-2924 resizes before TERMINAL, stdout close and client-created.
    #[test]
    fn identify_resizes_and_closes_stdout_before_client_created() {
        use crate::runtime::witness::Descriptor;
        use std::cell::RefCell;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let key = crate::client::test_support::register_test_client(&core, b"terminal-created");
        let client = ClientView::new(core.client_borrow(), key);
        let size = Size {
            width: 132,
            height: 43,
        };
        let pty = crate::platform::pty::open_pty(
            None,
            Some(rustix::termios::Winsize {
                ws_col: size.width as u16,
                ws_row: size.height as u16,
                ws_xpixel: 924,
                ws_ypixel: 559,
            }),
        )
        .unwrap();
        let (_master, slave) = pty.into_parts();
        let (stdout, _stdout_peer) = UnixStream::pair().unwrap();
        client.update(|client| {
            client
                .identified()
                .replace_stdin(Some(Descriptor::owned(slave)));
            client
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())));
        });
        let observed = Rc::new(RefCell::new(Vec::new()));
        let recorded = Rc::clone(&observed);
        let sink = Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(
            b"client-created",
            probe::sink(move |context| {
                let server = context.server();
                let client = ClientView::new(server.clients(), key);
                let (flags, size, pixels) = client.read(|client| {
                    (
                        client.flags(),
                        client
                            .tty()
                            .size(),
                        client
                            .tty()
                            .cell_pixels(),
                    )
                });
                let stdout_open = client.update(|client| {
                    client
                        .identified()
                        .has_stdout()
                });
                recorded
                    .borrow_mut()
                    .push((flags.contains(ClientFlags::TERMINAL), size, pixels, stdout_open));
            }),
        );

        let handoff = server_client_dispatch(
            core.server_borrow(),
            key,
            Some(&mut wire_message(MessageType::MSG_IDENTIFY_DONE, &[])),
            driver
                .io_context()
                .process_io(),
        );

        assert_eq!(
            *observed.borrow(),
            [(
                true,
                size,
                Size {
                    width: 7,
                    height: 13
                },
                false
            )]
        );
        assert!(matches!(handoff, Some(CommandHandoff::StartConfig)));
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .remove_sink(sink);
    }

    /// Given a registered client, when a resize is published, then old and new sizes are retained
    /// and the subscriber can re-enter the registry without a live sender borrow.
    #[test]
    fn resize_payload_keeps_sizes_and_allows_subscriber_reentry() {
        use std::cell::RefCell;
        use std::collections::BTreeMap;
        use std::rc::Rc;

        // Given
        let core = test_core();
        let key = crate::client::test_support::register_test_client(&core, b"resized");
        let client = core
            .client_borrow()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                tty.set_size(
                    Size {
                        width: 100,
                        height: 30,
                    },
                    tty.cell_pixels(),
                );
                key
            });
        let values = Rc::new(RefCell::new(BTreeMap::new()));
        let received = Rc::clone(&values);
        let sink = Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(
            b"client-resized",
            probe::sink(move |context| {
                let server = context.server();
                let clients = server.clients();
                assert_eq!(
                    context
                        .data()
                        .client_key(b"client"),
                    Some(client)
                );
                for field in context
                    .data()
                    .public_fields()
                {
                    received
                        .borrow_mut()
                        .insert(
                            field
                                .name()
                                .to_vec(),
                            field
                                .render(
                                    server
                                        .control()
                                        .events(),
                                )
                                .into_owned(),
                        );
                }
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .set_focused(true);
                });
            }),
        );

        // When
        fire_resized(core.server_borrow(), client, 80, 24);

        // Then
        let values = values.borrow();
        for (name, expected) in [
            (b"width".as_slice(), b"100".as_slice()),
            (b"height", b"30"),
            (b"old_width", b"80"),
            (b"old_height", b"24"),
        ] {
            assert_eq!(
                values
                    .get(name)
                    .map(Vec::as_slice),
                Some(expected),
                "resize field {name:?}"
            );
        }
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .remove_sink(sink);
        let client = core
            .client_borrow()
            .with_clients_mut(|clients| {
                assert_eq!(clients.client_pins(client), Some(1), "payload retained a client pin");
                assert!(
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::FOCUSED)
                );
                assert!(clients.detach_client(client));
                assert_eq!(clients.unpin_client(client), Ok(0));
                clients
                    .remove_client(client)
                    .unwrap()
            });
        drop(client);
    }
}
