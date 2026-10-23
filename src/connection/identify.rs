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
    use crate::app::driver::RoleDriver;
    use crate::client::test_support;
    use crate::client::{Client, ClientIdentify, ClientView};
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
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = crate::app::test_support::connect_client(&core, &mut driver, socket.into());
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

        let (mut io, peers) = driver.io_context_and_peers();
        crate::connection::dispatch(core.command_borrow(), key, Some(&mut invalid), peers, io.process_io());

        let peers = driver.peers_mut();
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

    /// Each case needs its own process: a role driver constructs the per-process signal receiver.
    fn identify_terminal(terminal: bool) {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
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
            client
                .identified()
                .replace_stdin(Some(Descriptor::owned(stdin)));
            client
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())));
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
        assert_eq!(
            client.update(|client| client
                .identified()
                .has_stdout()),
            terminal
        );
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
            assert!(!client.update(|client| {
                client
                    .identified()
                    .has_stdout()
            }));
        }
        assert_eq!(
            stdout_peer
                .read(&mut [0])
                .unwrap(),
            0
        );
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
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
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
            client
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())))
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
        assert!(!client.update(|client| {
            client
                .identified()
                .has_stdout()
        }));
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
}
