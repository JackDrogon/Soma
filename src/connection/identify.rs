//! Port of C `server_client_dispatch_identify()`: commit fields, then finish the selected transport.

use crate::client::{
    ClientIdentify, ClientView, IdentifiedClient, InstalledTerminal, finish_identified_client,
    install_identified_terminal,
};
use crate::command::CommandBorrow;
use crate::control::ControlClients;
use crate::events::Notification;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, Error, Result};
use crate::kernel::model_key::ClientKey;
use crate::process::ProcessIo;
use crate::runtime::IoContext;
use crate::server::{ServerBorrow, client_notification, client_terminal};
use crate::tmux_transport::PeerMessage;
use soma_tmux_ipc::{MessageType, message};

/// Port of `server_client_dispatch_identify()`: one identify frame, finishing on IDENTIFY_DONE.
pub(super) fn message(
    command: CommandBorrow<'_>,
    key: ClientKey,
    kind: MessageType,
    message: &mut PeerMessage,
    io: &mut ProcessIo<'_>,
) -> Result<()> {
    let identify = ClientIdentify::new(command.clients(), key);
    if identify.is_identified() {
        return Err(ClientError::ConnectionMessageInvalid.into());
    }

    let payload = message.payload();
    let invalid = |_| Error::from(ClientError::ConnectionMessageInvalid);
    match kind {
        MessageType::MSG_IDENTIFY_FEATURES => {
            let field = message::IdentifyFeatures::decode(payload).map_err(invalid)?;
            identify.features(field.features);
        }
        MessageType::MSG_IDENTIFY_FLAGS => {
            let field = message::IdentifyFlags::decode(payload).map_err(invalid)?;
            // C ORs the `int` into a `uint64_t`, sign-extending it.
            identify.flags(ClientFlags::from_bits_retain(field.flags as u64));
        }
        MessageType::MSG_IDENTIFY_LONGFLAGS => {
            let field = message::IdentifyLongFlags::decode(payload).map_err(invalid)?;
            identify.long_flags(ClientFlags::from_bits_retain(field.flags));
        }
        MessageType::MSG_IDENTIFY_TERM => {
            let field = message::IdentifyTerm::decode(payload).map_err(invalid)?;
            identify.term(field.term);
        }
        MessageType::MSG_IDENTIFY_TERMINFO => {
            let field = message::IdentifyTermInfo::decode(payload).map_err(invalid)?;
            identify.terminfo(field.capability);
        }
        MessageType::MSG_IDENTIFY_TTYNAME => {
            let field = message::IdentifyTtyName::decode(payload).map_err(invalid)?;
            identify.ttyname(field.name);
        }
        MessageType::MSG_IDENTIFY_CWD => {
            let field = message::IdentifyCwd::decode(payload).map_err(invalid)?;
            identify.cwd(field.cwd);
        }
        MessageType::MSG_IDENTIFY_STDIN => {
            message::IdentifyStdin::decode(payload).map_err(invalid)?;
            identify.stdin(message.take_descriptor());
        }
        MessageType::MSG_IDENTIFY_STDOUT => {
            message::IdentifyStdout::decode(payload).map_err(invalid)?;
            identify.stdout(message.take_descriptor());
        }
        MessageType::MSG_IDENTIFY_ENVIRON => {
            let field = message::IdentifyEnviron::decode(payload).map_err(invalid)?;
            identify.environ(field.entry);
        }
        MessageType::MSG_IDENTIFY_CLIENTPID => {
            let field = message::IdentifyClientPid::decode(payload).map_err(invalid)?;
            identify.client_pid(field.pid);
        }
        MessageType::MSG_IDENTIFY_DONE => {
            // C never examines the DONE payload.
            done(command, key, io.io())?;
        }
        _ => {}
    }
    Ok(())
}

/// Finishes `IDENTIFY_DONE` in C order: commit identity → control start or terminal install → resize →
/// TERMINAL and identify-stdout close → client-created → paste expiry → first-client configuration.
fn done(command: CommandBorrow<'_>, key: ClientKey, io: &mut IoContext<'_>) -> Result<()> {
    let server = command.server();
    let clients = command.clients();
    let view = ClientView::new(clients, key);
    let identified = ClientIdentify::new(clients, key).finish();
    let terminal = transport(server, key, &view, identified, io)?;

    // Resize before marking TERMINAL and closing identify stdout.
    if let Some(terminal) = terminal {
        client_terminal::resize(server, key, io.resources());
        terminal.finish(&view);
    }
    // Observers see the identified client before paste expiry and configuration selection.
    if view.read(|client| {
        client
            .flags()
            .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    }) {
        crate::server::event_dispatch::fire(
            server,
            Notification::ClientCreated(client_notification(server, key)),
        );
    }
    if finish_identified_client(&view) {
        crate::command::configuration::start_cfg(command);
    }
    Ok(())
}

/// Starts the transport the identity selected: control endpoints, or the terminal installed from identify stdin.
fn transport(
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

#[cfg(test)]
mod tests {
    use super::transport;
    use crate::client::test_support::identified_descriptors;
    use crate::client::{Client, ClientIdentify, ClientView};
    use crate::command::test_support::IoFixture;
    use crate::command::test_support::root::clients as test_support;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::geometry::Size;
    use crate::runtime::witness::Descriptor;
    use crate::tmux_transport::test_support::received_message;
    use soma_tmux_ipc::{FrameHeader, MessageType, WIRE_HEADER_LEN};
    use std::io::Read;
    use std::os::unix::net::UnixStream;

    /// A malformed flags frame is rejected before any client state changes.
    #[test]
    fn invalid_flags_are_rejected_without_changing_the_client() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::command::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = crate::command::test_support::root::connect_client(&core, &mut driver, socket.into());
        let client = ClientView::new(core.client_borrow(), key);
        client.update(|client| client.apply_flags(ClientFlags::empty(), ClientFlags::FOCUSED));
        let peer_id = client
            .read(Client::peer_id)
            .unwrap();
        let mut invalid = received_message(
            FrameHeader {
                message_type: u32::from(MessageType::MSG_IDENTIFY_FLAGS),
                encoded_len: (WIRE_HEADER_LEN + 1) as u32,
                peer_id: 0,
                process_id: 0,
            },
            &[0xff],
            None,
        );

        let (mut io, peers) = driver
            .server_io()
            .io_context_and_peers();
        crate::connection::dispatch(core.command_borrow(), key, Some(&mut invalid), peers, io.process_io());

        let peers = driver
            .server_io()
            .io_context_and_peers()
            .1;
        assert!(
            peers
                .peer(peer_id)
                .unwrap()
                .is_bad()
        );
        assert_eq!(client.read(Client::flags), ClientFlags::empty());
    }

    /// Successful init leaves geometry, TERMINAL and stdout for the consuming server handoff.
    #[test]
    fn identified_terminal_defers_flags_and_stdout() {
        identify_terminal(true);
    }

    /// Failed init closes the descriptor and identify stdout inside the client and returns no handoff.
    #[test]
    fn failed_terminal_init_closes_descriptor_and_stdout() {
        identify_terminal(false);
    }

    /// Identifies a registered client the way a client process with a terminal does: `MSG_IDENTIFY_STDIN` carrying
    /// `stdin`, then `MSG_IDENTIFY_DONE`, each through the connection frame entry.
    fn send_identify_terminal(
        core: &crate::command::test_support::CommandFixture,
        driver: &mut IoFixture,
        key: crate::kernel::model_key::ClientKey,
        stdin: std::os::fd::OwnedFd,
    ) {
        for (message_type, descriptor) in [
            (MessageType::MSG_IDENTIFY_STDIN, Some(Descriptor::owned(stdin))),
            (MessageType::MSG_IDENTIFY_DONE, None),
        ] {
            let mut message = received_message(
                FrameHeader {
                    message_type: u32::from(message_type),
                    encoded_len: WIRE_HEADER_LEN as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                &[],
                descriptor,
            );
            let (mut io, peers) = driver
                .server_io()
                .io_context_and_peers();
            crate::connection::dispatch(core.command_borrow(), key, Some(&mut message), peers, io.process_io());
        }
    }

    /// Each case needs its own process: a role driver constructs the per-process signal receiver.
    fn identify_terminal(terminal: bool) {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::command::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        let key = test_support::register_test_client(&core, b"terminal-handoff");
        let client = ClientView::new(core.client_borrow(), key);
        let (_master, slave) = crate::platform::pty::open_pty(None, None)
            .unwrap()
            .into_parts();
        let (input, _input_peer) = UnixStream::pair().unwrap();
        let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
        stdout_peer
            .set_nonblocking(true)
            .unwrap();
        let stdin = if terminal { slave } else { input.into() };
        client.update(|client| {
            identified_descriptors::replace_stdin(client.identified(), Some(Descriptor::owned(stdin)));
            identified_descriptors::replace_stdout(client.identified(), Some(Descriptor::owned(stdout.into())));
            client
                .tty_mut()
                .set_size(
                    Size {
                        width: 37,
                        height: 11,
                    },
                    Size::default(),
                );
        });
        let identified = ClientIdentify::new(core.client_borrow(), key).finish();
        let installed = transport(
            core.server_borrow(),
            key,
            &client,
            identified,
            driver
                .io_context()
                .io(),
        )
        .unwrap();
        assert_eq!(installed.is_some(), terminal);
        assert_eq!(
            client.read(|client| client
                .tty()
                .size()),
            Size {
                width: 37,
                height: 11
            }
        );
        assert!(
            !client
                .read(Client::flags)
                .contains(ClientFlags::TERMINAL)
        );
        assert_eq!(client.update(|client| identified_descriptors::has_stdout(client.identified())), terminal);
        assert_eq!(
            client.read(|client| client
                .fd()
                .is_some()),
            terminal
        );
        if let Some(installed) = installed {
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
            installed.finish(&client);
            assert!(
                client
                    .read(Client::flags)
                    .contains(ClientFlags::TERMINAL)
            );
            assert!(!client.update(|client| { identified_descriptors::has_stdout(client.identified()) }));
        }
        assert_eq!(
            stdout_peer
                .read(&mut [0])
                .unwrap(),
            0
        );
    }

    /// Given the same `EXIT` client and pty slave, identifying it through the STDIN and DONE frames of the connection
    /// and through the server fixture's `identify_terminal` steps leaves the same client flags, terminal size and
    /// descriptor, and fires client-created the same number of times.
    #[test]
    fn server_fixture_identify_terminal_matches_the_connection_frames() {
        use crate::server::ServerBorrow;
        use crate::server::test_support::{ServerFixture, ServerIoFixture, probe};
        use std::cell::Cell;
        use std::rc::Rc;

        /// Counts client-created notifications on `server`'s event route.
        fn count_created(server: ServerBorrow<'_>) -> Rc<Cell<usize>> {
            let count = Rc::new(Cell::new(0));
            let observed = Rc::clone(&count);
            crate::events::Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(b"client-created", probe::sink(move |_| observed.set(observed.get() + 1)));
            count
        }

        /// The identified client's flags, terminal size and whether it holds its terminal descriptor.
        fn facts(
            server: ServerBorrow<'_>,
            key: crate::kernel::model_key::ClientKey,
        ) -> (ClientFlags, Size, bool) {
            ClientView::new(server.clients(), key).read(|client| {
                (
                    client.flags(),
                    client
                        .tty()
                        .size(),
                    client
                        .fd()
                        .is_some(),
                )
            })
        }

        // Given
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::command::test_support::test_core();
        let core = owner.shared_state();
        crate::command::test_support::initialize_options(core.mux_borrow());
        let root_key =
            test_support::register_test_client_with_flags(&core, b"identify-compare", ClientFlags::EXIT);
        let root_created = count_created(core.server_borrow());
        let mut driver = IoFixture::start(owner).unwrap();
        let fixture = ServerFixture::new();
        crate::command::test_support::lower_contexts::install_non_command_defaults(
            fixture
                .borrow()
                .mux()
                .globals(),
        );
        let fixture_key = crate::command::test_support::lower_contexts::register_client(
            fixture
                .ui()
                .borrow(),
            b"identify-compare",
            ClientFlags::EXIT,
            None,
        );
        let fixture_created = count_created(fixture.borrow());
        let mut io = ServerIoFixture::new();
        let [(_root_master, root_slave), (_fixture_master, fixture_slave)] = [(); 2].map(|()| {
            crate::platform::pty::open_pty(None, None)
                .unwrap()
                .into_parts()
        });

        // When
        send_identify_terminal(&core, &mut driver, root_key, root_slave);
        io.identify_terminal(&fixture, fixture_key, fixture_slave);

        // Then
        assert_eq!(facts(fixture.borrow(), fixture_key), facts(core.server_borrow(), root_key));
        assert!(
            facts(core.server_borrow(), root_key)
                .0
                .contains(ClientFlags::TERMINAL),
            "the frames identified no terminal"
        );
        assert_eq!(fixture_created.get(), root_created.get());
        assert_eq!(root_created.get(), 1);
    }

    /// Control startup keeps stdout as its output owner.
    #[test]
    fn control_identify_keeps_its_existing_stdout_ownership() {
        identify_control(false);
    }

    /// -CC closes stdout before sharing stdin.
    #[test]
    fn control_control_identify_closes_stdout() {
        identify_control(true);
    }

    /// Each case needs its own process: a role driver constructs the per-process signal receiver.
    fn identify_control(control_control: bool) {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::command::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        let flags = if control_control {
            ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL
        } else {
            ClientFlags::CONTROL
        };
        let key = test_support::register_test_client_with_flags(&core, b"control-handoff", flags);
        let client = ClientView::new(core.client_borrow(), key);
        let (stdout, mut peer) = UnixStream::pair().unwrap();
        peer.set_nonblocking(true)
            .unwrap();
        client.update(|client| {
            identified_descriptors::replace_stdout(client.identified(), Some(Descriptor::owned(stdout.into())))
        });
        let identified = ClientIdentify::new(core.client_borrow(), key).finish();
        let installed = transport(
            core.server_borrow(),
            key,
            &client,
            identified,
            driver
                .io_context()
                .io(),
        )
        .unwrap();
        assert!(installed.is_none());
        assert!(
            !client
                .read(Client::flags)
                .contains(ClientFlags::TERMINAL)
        );
        assert!(!client.update(|client| { identified_descriptors::has_stdout(client.identified()) }));
        if control_control {
            assert_eq!(
                peer.read(&mut [0])
                    .unwrap(),
                0
            );
        } else {
            assert_eq!(
                peer.read(&mut [0])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }

    // Moved from `command::session::new`: its Given identifies the client through the connection's frames.
    mod terminal_capture {
        use super::send_identify_terminal;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::lower_contexts::{Sessions, cmdq_get_command};
        use crate::command::test_support::{finish_loading, test_core};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::error::Message;
        use std::os::fd::AsRawFd;

        /// Given a live PTY on a nonterminal client, when creating a session, then termios is read before open fails.
        #[test]
        fn a_live_pty_reaches_the_terminal_open_error_without_creating_a_session() {
            crate::command::test_support::run_role(|| async {
                // Given
                let core = test_core();
                let root = core.shared_state();
                crate::command::test_support::initialize_options(root.mux_borrow());
                let client = crate::command::test_support::root::control::queued_client(&root);
                let (_master, slave) = crate::platform::pty::open_pty(None, None)
                    .unwrap()
                    .into_parts();
                let fd = slave.as_raw_fd();
                let mut driver = crate::command::test_support::IoFixture::start(core).unwrap();
                finish_loading(root.command_borrow(), &mut driver.io_context());
                send_identify_terminal(&root, &mut driver, client, slave);
                let clients = root.client_borrow();
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    assert_eq!(client.fd(), Some(fd), "identify did not register the PTY");
                    assert!(
                        client
                            .tty()
                            .native()
                            .resource()
                            .is_some(),
                        "identify left no TTY resource"
                    );
                    client.apply_flags(ClientFlags::empty(), ClientFlags::TERMINAL);
                });
                let commands = crate::command::test_support::parser::parse(
                    root.command_borrow(),
                    b"new-session -s termios-capture -X",
                    None,
                )
                .unwrap_or_else(|error| panic!("new-session fixture: {:?}", error.message()));
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(commands, None));
                // When
                let completed = cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());
                // Then
                assert_eq!(completed, 1, "new-session did not finish its open failure");
                assert_eq!(Sessions::new(root.mux_borrow()).find(b"termios-capture"), None);
                clients.with_clients(|clients| {
                    assert!(
                        matches!(
                            clients
                                .client(client)
                                .unwrap()
                                .exit_reply(),
                            crate::client::ExitReply::Exit {
                                status: 1,
                                ..
                            }
                        ),
                        "open failure did not set exit status"
                    );
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
