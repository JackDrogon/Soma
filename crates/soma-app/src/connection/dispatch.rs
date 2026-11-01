//! Port of C `server_client_dispatch()`: dispatch each client frame before reading the next one.

use bstr::BString;
use soma_client::client::Client;
use soma_client::client_borrow::ClientBorrow;
use soma_client::client_view::ClientView;
use soma_client::file::client_file_registry::FileScope;
use soma_client::file::file_operations::{file_read_data, file_read_done, file_write_done, file_write_ready};
use soma_command::command_borrow::CommandBorrow;
use soma_command::pending::file_operation;
use soma_command::queue::queues::CommandQueues;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, Error, Result};
use soma_kernel::log_key::LogKey;
use soma_kernel::model_key::ClientKey;
use soma_platform::log::logger::log_argv_bytes;
use soma_process::process_io::ProcessIo;
use soma_server::{client_loss, client_requests};
use soma_tmux_ipc::message;
use soma_tmux_ipc::message_type::MessageType;
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tmux_transport::peers::Peers;

/// Dispatches one retained client's frame, completing all effects before the next frame.
/// Dead clients ignore input; loss and invalid frames keep their original teardown points.
pub(crate) fn dispatch(
    command: CommandBorrow<'_>,
    key: ClientKey,
    frame: Option<&mut PeerMessage>,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) {
    let server = command.server();
    let client = ClientView::new(command.clients(), key);
    if client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::DEAD)
    }) {
        return;
    }
    let Some(message) = frame else {
        client_loss::server_client_lost(server, key);
        return;
    };
    let header = message.header();
    let Ok(kind) = MessageType::try_from(header.message_type) else {
        return;
    };
    if dispatch_message(command, key, kind, message, peers, io).is_err() {
        reject(&client, kind, peers);
    }
}

/// Port of C's `bad:` path: log the invalid frame, then kill the peer (queued output still drains).
fn reject(client: &ClientView<'_>, kind: MessageType, peers: &mut Peers) {
    let peer_id = client.read(|client| {
        soma_platform::log_debug!(
            "client {} invalid message type {}",
            LogKey::new(client.key()),
            u32::from(kind)
        );
        client
            .peer_id()
            .expect("live client is missing its peer")
    });
    peers.kill_peer(peer_id);
}

/// The one inbound `match`: each arm decodes its payload and calls one operation; arms are grouped by call
/// (design §2) with the reply relation beside them. A decode failure is a protocol error for the caller.
fn dispatch_message(
    command: CommandBorrow<'_>,
    key: ClientKey,
    kind: MessageType,
    message: &mut PeerMessage,
    peers: &mut Peers,
    io: &mut ProcessIo<'_>,
) -> Result<()> {
    let clients = command.clients();
    let server = command.server();
    let payload = message.payload();
    let invalid = |_| Error::from(ClientError::ConnectionMessageInvalid);
    match kind {
        // Connection setup: fields commit in arrival order; identify has no reply.
        MessageType::MSG_IDENTIFY_CLIENTPID
        | MessageType::MSG_IDENTIFY_CWD
        | MessageType::MSG_IDENTIFY_ENVIRON
        | MessageType::MSG_IDENTIFY_FEATURES
        | MessageType::MSG_IDENTIFY_FLAGS
        | MessageType::MSG_IDENTIFY_LONGFLAGS
        | MessageType::MSG_IDENTIFY_STDIN
        | MessageType::MSG_IDENTIFY_STDOUT
        | MessageType::MSG_IDENTIFY_TERM
        | MessageType::MSG_IDENTIFY_TERMINFO
        | MessageType::MSG_IDENTIFY_TTYNAME
        | MessageType::MSG_IDENTIFY_DONE => {
            super::identify::message(command, key, kind, message, io)?;
        }

        // Client calls.
        MessageType::MSG_COMMAND => self::command(command, key, message)?, // Reply: later MSG_READY or MSG_EXIT.
        MessageType::MSG_SHELL => {
            // Reply: MSG_SHELL immediately, followed by peer teardown even if sending fails.
            message::command::ShellRequest::decode(payload).map_err(invalid)?;
            shell(clients, key, peers);
        }
        MessageType::MSG_EXITING => {
            // Reply: MSG_EXITED now for non-TTY clients, after terminal close otherwise.
            message::lifecycle::Exiting::decode(payload).map_err(invalid)?;
            if client_requests::exiting(server, key) {
                let _ = ClientView::new(clients, key).send(&message::lifecycle::Exited.encode());
            }
        }

        // Client notification: no reply.
        MessageType::MSG_RESIZE => {
            message::lifecycle::Resize::decode(payload).map_err(invalid)?;
            client_requests::resized(
                server,
                key,
                io.io()
                    .resources(),
            );
        }

        // Replies to server calls.
        MessageType::MSG_UNLOCK => {
            // Reply to MSG_LOCK; like C, do not require a matching in-flight call.
            message::lifecycle::Unlock::decode(payload).map_err(invalid)?;
            client_requests::resumed(server, key);
        }
        MessageType::MSG_WAKEUP => {
            // Reply to MSG_SUSPEND, also sent for unsolicited SIGCONT.
            message::lifecycle::Wakeup::decode(payload).map_err(invalid)?;
            client_requests::resumed(server, key);
        }
        MessageType::MSG_WRITE_READY
        | MessageType::MSG_WRITE_DONE
        | MessageType::MSG_READ
        | MessageType::MSG_READ_DONE => file_reply(command, key, kind, payload)?,
        _ => {}
    }
    Ok(())
}

/// Port of `server_client_dispatch_shell()`: send the default shell, then kill the peer even if the send failed.
fn shell(clients: ClientBorrow<'_>, key: ClientKey, peers: &mut Peers) {
    let shell = Client::default_shell(clients);
    let view = ClientView::new(clients, key);
    let peer_id = view
        .read(Client::peer_id)
        .expect("live client is missing its peer");
    let _ = view.send(
        &message::command::Shell {
            shell: shell.as_slice(),
        }
        .encode(),
    );
    peers.kill_peer(peer_id);
}

/// Replies to the server's file calls, correlated by stream id (design §2.6); read data is delivered to its
/// command continuation before another frame is read.
fn file_reply(command: CommandBorrow<'_>, key: ClientKey, kind: MessageType, payload: &[u8]) -> Result<()> {
    let clients = command.clients();
    let scope = FileScope::Client(key);
    let invalid = |_| Error::from(ClientError::ConnectionMessageInvalid);
    match kind {
        MessageType::MSG_WRITE_READY => {
            // Reply to MSG_WRITE_OPEN.
            let reply = message::file::WriteReady::decode(payload).map_err(invalid)?;
            file_write_ready(clients, scope, reply.stream, reply.result());
        }
        MessageType::MSG_WRITE_DONE => {
            // Reply to MSG_WRITE_CLOSE.
            let reply = message::file::WriteDone::decode(payload).map_err(invalid)?;
            file_write_done(clients, scope, reply.stream, reply.result());
        }
        MessageType::MSG_READ => {
            // Data reply to MSG_READ_OPEN.
            let read = message::file::ReadData::decode(payload).map_err(invalid)?;
            if let Some(file) = file_read_data(clients, scope, read.stream, read.data) {
                file_operation::deliver_data(command, file);
            }
        }
        MessageType::MSG_READ_DONE => {
            // Completion of MSG_READ_OPEN or MSG_READ_CANCEL.
            let reply = message::file::ReadDone::decode(payload).map_err(invalid)?;
            file_read_done(clients, scope, reply.stream, reply.result());
        }
        _ => unreachable!("only file replies reach file_reply"),
    }
    Ok(())
}

/// Port of `server_client_dispatch_command()`: an exiting client is ignored before decoding; bad argv queues
/// "command too long" and requests exit; otherwise argv and the read-only policy go to command admission.
fn command(command: CommandBorrow<'_>, key: ClientKey, message: &PeerMessage) -> Result<()> {
    let clients = command.clients();
    let flags = clients.with_clients(|clients| {
        clients
            .client(key)
            .expect("command client disappeared")
            .flags()
    });
    if flags.contains(ClientFlags::EXIT) {
        return Ok(());
    }

    let incoming = match message::command::Command::decode(message.payload()) {
        Ok(incoming) => incoming,
        Err(message::command::CommandDecodeError::Payload) => {
            return Err(ClientError::ConnectionMessageInvalid.into());
        }
        Err(message::command::CommandDecodeError::Arguments) => {
            let error = Error::from(ClientError::ConnectionCommandTooLong);
            ClientView::new(clients, key).queue_command_error(error);
            return Ok(());
        }
    };
    let arguments = incoming.arguments;
    if !arguments.is_empty() {
        log_argv_bytes(
            arguments
                .iter()
                .copied(),
            "cmd_unpack_argv",
        );
    }
    let arguments = arguments
        .into_iter()
        .map(BString::from)
        .collect();
    CommandQueues::new(command).submit_incoming(key, arguments, flags.contains(ClientFlags::READ_ONLY));
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net;

    use bstr::{BStr, BString};
    use soma_client::client::Client;
    use soma_client::client_view::ClientView;
    use soma_command::queue::queues::cmdq_next;
    use soma_config::options::option_owner::OptionOwner;
    use soma_kernel::client_flags::ClientFlags;
    use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};
    use soma_tmux_ipc::message;
    use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
    use soma_tmux_transport::peer_message::PeerMessage;

    use crate::test_fixtures::{clients as test_support, received_message};

    fn wire_message(message_type: u32, payload: &[u8]) -> PeerMessage {
        received_message(
            FrameHeader {
                message_type,
                encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
                peer_id: PROTOCOL_VERSION,
                process_id: 0,
            },
            payload,
            None,
        )
    }

    /// C checks CLIENT_EXIT before decoding even a command shorter than its argument count.
    #[test]
    fn exiting_client_ignores_a_two_byte_command_without_queueing_an_error() {
        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let key = test_support::register_test_client_with_flags(&core, b"exiting", ClientFlags::EXIT);
        let client = ClientView::new(core.client_borrow(), key);
        let mut message = wire_message(u32::from(MessageType::MSG_COMMAND), &[0xff, 0xff]);

        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(core.command_borrow(), key, Some(&mut message), peers, io.process_io());

        assert_eq!(client.read(Client::flags), ClientFlags::EXIT);
        assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 0);
    }

    /// C completes IDENTIFY_DONE without examining its payload, even when it has no final NUL.
    #[test]
    fn identify_done_with_a_three_byte_payload_completes_identification() {
        use std::os::unix::net;

        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{
            connection, driver, test_fixtures as command_test_support, test_fixtures as app_test_support,
        };
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        command_test_support::initialize_options(core.mux_borrow());
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let (socket, _peer) = net::UnixStream::pair().unwrap();
        let key = app_test_support::connect_client(&core, &mut driver, socket.into());
        let client = ClientView::new(core.client_borrow(), key);
        let peer_id = client
            .read(Client::peer_id)
            .unwrap();
        let mut message = wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), b"abc");

        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(core.command_borrow(), key, Some(&mut message), peers, io.process_io());

        assert!(
            client
                .read(Client::flags)
                .contains(ClientFlags::IDENTIFIED)
        );
        assert_eq!(
            client.read(|client| client
                .term_name()
                .map(BStr::to_owned)),
            Some(BString::from(b"unknown"))
        );
        let peers = driver
            .io_context_and_peers()
            .1;
        assert!(
            !peers
                .peer(peer_id)
                .unwrap()
                .is_bad()
        );
        // The live entry queues startup work; drain it before the queue owners are dropped.
        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context());
    }

    /// C server-client.c:2627-2643 resumes first, but only a surviving fd/session receives activity/redraw.
    #[test]
    fn wakeup_and_unlock_share_resume_gates_and_the_session_activity_sample() {
        use soma_client::client_messages::install_identified_terminal;
        use soma_platform::pty;
        use soma_runtime::runtime_startup;
        use soma_runtime::witness::descriptor::Descriptor;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let session = test_support::session(&core, b"wakeup");
        for message_type in [MessageType::MSG_WAKEUP, MessageType::MSG_UNLOCK] {
            for (suspended, has_fd, attached) in
                [(false, true, true), (true, false, true), (true, true, false), (true, true, true)]
            {
                let flags = if suspended {
                    ClientFlags::SUSPENDED
                } else {
                    ClientFlags::empty()
                };
                let key = test_support::register_test_client_with_flags_and_session(
                    &core,
                    b"wakeup",
                    flags,
                    attached.then_some(session),
                );
                let client = ClientView::new(core.client_borrow(), key);
                let (_master, slave) = pty::open_pty(None, None)
                    .unwrap()
                    .into_parts();
                if has_fd {
                    let _installed = install_identified_terminal(
                        &client,
                        Some(Descriptor::owned(slave)),
                        driver
                            .io_context()
                            .io(),
                    )
                    .unwrap()
                    .unwrap();
                } else {
                    client.update(Client::forget_fd);
                }
                let before = client.read(Client::activity_time);
                let (mut io, peers) = driver.io_context_and_peers();
                connection::dispatch::dispatch(
                    core.command_borrow(),
                    key,
                    Some(&mut wire_message(u32::from(message_type), &[])),
                    peers,
                    io.process_io(),
                );
                assert!(
                    !client
                        .read(Client::flags)
                        .contains(ClientFlags::SUSPENDED)
                );
                let resumed = suspended && has_fd && attached;
                assert_eq!(
                    client
                        .read(Client::flags)
                        .contains(ClientFlags::ALL_REDRAW),
                    resumed
                );
                let activity = client.read(Client::activity_time);
                if resumed {
                    assert_ne!(activity, before);
                    assert_eq!(
                        core.mux_borrow()
                            .with_registry(|models| models
                                .session(session)
                                .unwrap()
                                .activity_time()),
                        activity
                    );
                } else {
                    assert_eq!(activity, before);
                }
            }
        }
    }

    #[test]
    fn empty_command_reads_default_client_command_when_the_callback_runs() {
        use std::rc;

        use soma_config::options;

        use crate::core::test_support as core_test_support;
        use crate::test_fixtures::{self as config_test_support, control, parser};
        use crate::{connection, driver};
        driver::run_role(|| async {
            let owner = core_test_support::test_core();
            let core = owner.shared_state();
            config_test_support::install_non_command_defaults(
                core.mux_borrow()
                    .globals(),
            );
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .entry_or_insert(options::option_def::OptionDef::find(b"default-client-command").unwrap());
            let client = control::queued_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty())
                });
            let original =
                parser::parse(core.command_borrow(), b"set-option -sg @client-default original", None).unwrap();
            let old = rc::Rc::downgrade(&original);
            globals
                .global_options()
                .borrow_mut()
                .set_command(b"default-client-command", original);
            let mut driver = driver::RoleDriver::start(owner).unwrap();
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                client,
                Some(&mut wire_message(200, &0_i32.to_ne_bytes())),
                peers,
                io.process_io(),
            );
            assert_eq!(old.strong_count(), 1, "the callback must not snapshot the default on insertion");
            let replacement =
                parser::parse(core.command_borrow(), b"set-option -sg @client-default replacement", None)
                    .unwrap();
            globals
                .global_options()
                .borrow_mut()
                .set_command(b"default-client-command", replacement);
            assert!(
                old.upgrade()
                    .is_none(),
                "the old default must drop before callback execution"
            );
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 3);
            assert_eq!(
                core.options(OptionOwner::Global)
                    .string(b"@client-default"),
                b"replacement"
            );
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Identify startup is handled before the next command frame, but only for the first client.
    #[test]
    fn identify_startup_handoff_precedes_command_admission_on_the_same_frame_path() {
        use std::fs;
        use std::os::unix::ffi::OsStrExt;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver, test_fixtures as command_test_support};

        driver::run_role(|| async {
            let owner = core_test_support::test_core();
            command_test_support::initialize_options(owner.mux_borrow());
            let core = owner.shared_state();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            let clients = core.client_borrow();
            let directory = command_test_support::config_scratch_directory("driver-handoff");
            let path = directory.join("startup.conf");
            fs::write(&path, b"HANDOFF_START=loaded\nset-option -g @handoff-config ran\n").unwrap();
            clients
                .config()
                .replace_files(vec![BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )]);
            let first = test_support::register_test_client(&core, b"first");
            let later = test_support::register_test_client(&core, b"later");
            let mut driver = driver::RoleDriver::start(owner).unwrap();

            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                later,
                Some(&mut wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), &[])),
                peers,
                io.process_io(),
            );
            assert_eq!(globals.cfg_client(), None);
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                first,
                Some(&mut wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), &[])),
                peers,
                io.process_io(),
            );
            assert_eq!(globals.cfg_client(), Some(first));
            assert!(
                !clients
                    .config()
                    .is_finished()
            );
            let environment = globals.global_environment();
            assert!(
                environment
                    .borrow()
                    .find(b"HANDOFF_START")
                    .is_some()
            );

            let command =
                message::command::Command::encode(&[b"set-option", b"-g", b"@handoff-client", b"ran"]).unwrap();
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                first,
                Some(&mut wire_message(u32::from(MessageType::MSG_COMMAND), command.payload())),
                peers,
                io.process_io(),
            );
            assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 0);
            {
                let options = globals
                    .global_session_options()
                    .borrow();
                assert!(
                    options
                        .get_only(b"@handoff-client")
                        .is_none()
                );
            }
            assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
            assert_eq!(cmdq_next(core.command_borrow(), Some(first), &mut driver.io_context()), 2);
            for name in [b"@handoff-config".as_slice(), b"@handoff-client"] {
                assert_eq!(
                    core.options(OptionOwner::GlobalSession)
                        .string(name),
                    b"ran"
                );
            }
            fs::remove_dir_all(directory).unwrap();
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given a live client, when unknown wire types arrive, then no fields or client lifetime change.
    #[test]
    fn unknown_types_leave_the_client_registered_and_unchanged() {
        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};
        // Given
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let key = test_support::register_test_client(&core, b"wire-client");

        // When
        for wire in [0, 12, 103, 113, 199, 203, 219, 299, 309, u32::MAX] {
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                key,
                Some(&mut wire_message(wire, b"ignored-\xff")),
                peers,
                io.process_io(),
            );
        }

        // Then
        core.client_borrow()
            .with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert_eq!(client.flags(), ClientFlags::empty());
                assert_eq!(client.name(), b"wire-client");
                assert_eq!(client.term_name(), Some(BStr::new(b"unknown")));
                assert_eq!(client.session_key(), None);
            });
    }

    /// Given a live client, when identify wire number 101 arrives, then terminal bytes reach its state.
    #[test]
    fn identify_wire_type_routes_raw_terminal_bytes() {
        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};
        // Given
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let key = test_support::register_test_client(&core, b"wire-client");

        // When
        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(
            core.command_borrow(),
            key,
            Some(&mut wire_message(101, b"term-\xff\0")),
            peers,
            io.process_io(),
        );

        // Then
        core.client_borrow()
            .with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(key)
                        .unwrap()
                        .term_name(),
                    Some(BStr::new(b"term-\xff"))
                );
            });
    }

    /// Given command wire number 200 with too few arguments, when dispatched, then its error is queued.
    #[test]
    fn command_wire_type_keeps_argument_error_handling() {
        use soma_config::options;
        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};
        // Given
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
        let key = test_support::register_test_client(&core, b"wire-client");
        let mut payload = 2_i32
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(b"only-one\0");

        // When
        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(
            core.command_borrow(),
            key,
            Some(&mut wire_message(200, &payload)),
            peers,
            io.process_io(),
        );

        // Then
        assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 1);
        assert!(ClientView::new(core.client_borrow(), key).read(|client| {
            client
                .flags()
                .contains(ClientFlags::EXIT)
        }));
    }

    /// Given a session-attached client, when exiting wire number 205 arrives, then the session is released.
    #[test]
    fn exiting_wire_type_releases_the_client_session() {
        use soma_config::options;
        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};
        // Given
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let globals = core
            .mux_borrow()
            .globals();
        globals
            .global_session_options()
            .borrow_mut()
            .set_default(options::option_def::OptionDef::find(b"destroy-unattached").unwrap(), None);
        let session = test_support::session(&core, b"wire-session");
        let key = test_support::register_test_client_with_flags_and_session(
            &core,
            b"wire-client",
            ClientFlags::empty(),
            Some(session),
        );

        // When
        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(
            core.command_borrow(),
            key,
            Some(&mut wire_message(205, &[])),
            peers,
            io.process_io(),
        );

        // Then
        assert_eq!(ClientView::new(core.client_borrow(), key).read(Client::session_key), None);
    }

    /// C server-client.c:2598-2644 validates empty payloads before any resize/exit/resume effects.
    #[test]
    fn lifecycle_frames_reject_payloads_and_run_their_call_when_empty() {
        use std::os::unix::net;

        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{
            connection, driver, test_fixtures as command_test_support, test_fixtures as app_test_support,
        };
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        command_test_support::initialize_options(core.mux_borrow());
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let session = test_support::session(&core, b"lifecycle");
        for message_type in
            [MessageType::MSG_RESIZE, MessageType::MSG_EXITING, MessageType::MSG_WAKEUP, MessageType::MSG_UNLOCK]
        {
            for payload in [b"x".as_slice(), b""] {
                let (socket, _peer) = net::UnixStream::pair().unwrap();
                let key = app_test_support::connect_client(&core, &mut driver, socket.into());
                let client = ClientView::new(core.client_borrow(), key);
                let attached = (message_type == MessageType::MSG_EXITING).then_some(session);
                client.update(|client| {
                    client.commit_attachment(None, attached);
                    client.apply_flags(ClientFlags::SUSPENDED, ClientFlags::FOCUSED);
                });
                let peer_id = client
                    .read(Client::peer_id)
                    .unwrap();
                let (mut io, peers) = driver.io_context_and_peers();
                connection::dispatch::dispatch(
                    core.command_borrow(),
                    key,
                    Some(&mut wire_message(u32::from(message_type), payload)),
                    peers,
                    io.process_io(),
                );
                let rejected = !payload.is_empty();
                let peers = driver
                    .io_context_and_peers()
                    .1;
                assert_eq!(
                    peers
                        .peer(peer_id)
                        .unwrap()
                        .is_bad(),
                    rejected
                );
                if rejected {
                    assert_eq!(client.read(Client::flags), ClientFlags::SUSPENDED);
                    assert_eq!(client.read(Client::session_key), attached);
                    continue;
                }
                match message_type {
                    MessageType::MSG_RESIZE => {
                        assert!(
                            client
                                .read(Client::flags)
                                .contains(ClientFlags::ALL_REDRAW)
                        );
                    }
                    MessageType::MSG_EXITING => assert_eq!(client.read(Client::session_key), None),
                    MessageType::MSG_WAKEUP | MessageType::MSG_UNLOCK => {
                        assert!(
                            !client
                                .read(Client::flags)
                                .contains(ClientFlags::SUSPENDED)
                        );
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    /// C server-client.c:2602-2612 skips control clients and marks ordinary clients after TTY resizing.
    #[test]
    fn resize_preserves_control_geometry_and_redraws_an_ordinary_client() {
        use soma_kernel::geometry::Size;
        use soma_runtime::runtime_startup;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver};

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::test_core();
        let core = owner.shared_state();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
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
            let key = test_support::register_test_client_with_flags_and_session(&core, b"resize", flags, None);
            let client = ClientView::new(core.client_borrow(), key);
            client.update(|client| {
                client
                    .tty_mut()
                    .set_size(size, Size::default())
            });
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                key,
                Some(&mut wire_message(u32::from(MessageType::MSG_RESIZE), &[])),
                peers,
                io.process_io(),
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
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_handlers::table;
        use soma_runtime::runtime_startup;
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver, test_fixtures as command_test_support};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let key = notification
                .data()
                .client_key(b"client")
                .unwrap();
            let flags = ClientView::new(server.clients(), key).read(Client::flags);
            assert_eq!(
                (
                    flags.contains(ClientFlags::BRACKET_PASTING),
                    server
                        .mux()
                        .globals()
                        .cfg_client()
                ),
                (true, None)
            );
            let options = server
                .mux()
                .globals()
                .global_options();
            let mut options = options.borrow_mut();
            assert!(
                options
                    .get_only(b"@created")
                    .is_none()
            );
            options.set_string(b"@created", b"observed", false);
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::tables_core(&table::EXECUTOR, &SINKS);
        let core = owner.shared_state();
        command_test_support::initialize_options(core.mux_borrow());
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let pasting = ClientFlags::BRACKET_PASTING;
        let key =
            test_support::register_test_client_with_flags(&core, b"created", ClientFlags::CONTROL | pasting);
        // Paste started at server second zero, so it has expired by the identify frame.
        core.turn_clock()
            .sample(100);
        let sink = Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(b"client-created", SinkKind::HookEvent);

        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(
            core.command_borrow(),
            key,
            Some(&mut wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), &[])),
            peers,
            io.process_io(),
        );

        assert_eq!(
            core.option_views()
                .at(OptionOwner::Global)
                .string(b"@created"),
            b"observed"
        );
        assert!(
            !ClientView::new(core.client_borrow(), key)
                .read(Client::flags)
                .contains(pasting)
        );
        let clients = core.client_borrow();
        assert_eq!(
            core.mux_borrow()
                .globals()
                .cfg_client(),
            Some(key)
        );
        let wait = clients
            .config()
            .take_wait_item()
            .unwrap();
        clients
            .config()
            .set_wait_item(wait);
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .remove_sink(sink);
        // The live entry queues startup work; drain it before the queue owners are dropped.
        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context());
    }

    /// C server-client.c:2912-2924 resizes before TERMINAL, stdout close and client-created.
    #[test]
    fn identify_resizes_and_closes_stdout_before_client_created() {
        use std::os::unix::net::UnixStream;

        use rustix::termios;
        use soma_client::client_messages::ClientIdentify;
        use soma_config::options::option_owner::OptionOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_handlers::table;
        use soma_kernel::geometry::Size;
        use soma_platform::pty;
        use soma_runtime::runtime_startup;
        use soma_runtime::witness::descriptor::Descriptor;
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;

        use crate::core::test_support as core_test_support;
        use crate::{connection, driver, test_fixtures as command_test_support};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let key = notification
                .data()
                .client_key(b"client")
                .unwrap();
            let client = ClientView::new(server.clients(), key);
            let facts = client.read(|client| {
                (
                    client
                        .flags()
                        .contains(ClientFlags::TERMINAL),
                    client
                        .tty()
                        .size(),
                    client
                        .tty()
                        .cell_pixels(),
                )
            });
            assert_eq!(
                facts,
                (
                    true,
                    Size {
                        width: 132,
                        height: 43
                    },
                    Size {
                        width: 7,
                        height: 13
                    }
                )
            );
            assert!(
                client
                    .update(|client| client
                        .identified()
                        .take_stdout())
                    .is_none()
            );
            let options = server
                .mux()
                .globals()
                .global_options();
            let mut options = options.borrow_mut();
            assert!(
                options
                    .get_only(b"@created")
                    .is_none()
            );
            options.set_string(b"@created", b"observed", false);
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::tables_core(&table::EXECUTOR, &SINKS);
        let core = owner.shared_state();
        command_test_support::initialize_options(core.mux_borrow());
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let key = test_support::register_test_client(&core, b"terminal-created");
        let size = Size {
            width: 132,
            height: 43,
        };
        let pty = pty::open_pty(
            None,
            Some(termios::Winsize {
                ws_col: size.width as u16,
                ws_row: size.height as u16,
                ws_xpixel: 924,
                ws_ypixel: 559,
            }),
        )
        .unwrap();
        let (_master, slave) = pty.into_parts();
        let (stdout, _stdout_peer) = UnixStream::pair().unwrap();
        let identify = ClientIdentify::new(core.client_borrow(), key);
        identify.stdin(Some(Descriptor::owned(slave)));
        identify.stdout(Some(Descriptor::owned(stdout.into())));
        let sink = Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(b"client-created", SinkKind::HookEvent);

        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(
            core.command_borrow(),
            key,
            Some(&mut wire_message(u32::from(MessageType::MSG_IDENTIFY_DONE), &[])),
            peers,
            io.process_io(),
        );

        assert_eq!(
            core.option_views()
                .at(OptionOwner::Global)
                .string(b"@created"),
            b"observed"
        );
        let clients = core.client_borrow();
        assert_eq!(
            core.mux_borrow()
                .globals()
                .cfg_client(),
            Some(key)
        );
        let wait = clients
            .config()
            .take_wait_item()
            .unwrap();
        clients
            .config()
            .set_wait_item(wait);
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .remove_sink(sink);
        // The live entry queues startup work; drain it before the queue owners are dropped.
        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context());
    }

    /// Reads one completely flushed peer frame without depending on UTF-8 or C-string decoding.
    fn read_exit_frame(peer: &mut net::UnixStream) -> (u32, Vec<u8>) {
        use std::io::Read;

        let mut header = [0; WIRE_HEADER_LEN];
        peer.read_exact(&mut header)
            .unwrap();
        let message_type = u32::from_ne_bytes(
            header[..4]
                .try_into()
                .unwrap(),
        );
        let length = u32::from_ne_bytes(
            header[4..8]
                .try_into()
                .unwrap(),
        ) as usize;
        assert!(length >= header.len());
        let mut payload = vec![0; length - header.len()];
        peer.read_exact(&mut payload)
            .unwrap();
        (message_type, payload)
    }

    /// Given a configured default shell, when requested, then the peer receives its literal wire string.
    #[test]
    fn shell_frame_contains_the_selected_default_shell() {
        use std::io::ErrorKind;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use tokio::time;

        use crate::core::test_support as core_test_support;
        use crate::test_fixtures::connect_client;
        use crate::{connection, driver, test_fixtures as command_test_support};

        driver::run_role(|| async {
            // Given
            let root = core_test_support::test_core();
            let core = root.shared_state();
            command_test_support::initialize_options(core.mux_borrow());
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_string(b"default-shell", b"/bin/sh", false);
            let mut driver = driver::RoleDriver::start(root).unwrap();
            let (socket, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let peer_id = ClientView::new(core.client_borrow(), key)
                .read(Client::peer_id)
                .unwrap();

            // When
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                key,
                Some(&mut wire_message(u32::from(MessageType::MSG_SHELL), &[])),
                peers,
                io.process_io(),
            );
            let flushed = time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                .await
                .unwrap();

            // Then
            // Shell dispatch kills the peer after queuing its reply; flush observes that retirement.
            assert_eq!(
                flushed
                    .unwrap_err()
                    .kind(),
                ErrorKind::BrokenPipe
            );
            assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_SHELL), b"/bin/sh\0".to_vec()));
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given a non-TTY client, when it reports exiting, then the server acknowledges with an empty frame.
    #[test]
    fn nonterminal_exiting_sends_an_empty_exited_frame() {
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use tokio::time;

        use crate::core::test_support as core_test_support;
        use crate::test_fixtures::connect_client;
        use crate::{connection, driver, test_fixtures as command_test_support};

        driver::run_role(|| async {
            // Given
            let root = core_test_support::test_core();
            let core = root.shared_state();
            command_test_support::initialize_options(core.mux_borrow());
            let mut driver = driver::RoleDriver::start(root).unwrap();
            let (socket, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let peer_id = ClientView::new(core.client_borrow(), key)
                .read(Client::peer_id)
                .unwrap();
            let mut request = received_message(
                FrameHeader {
                    message_type: u32::from(MessageType::MSG_EXITING),
                    encoded_len: WIRE_HEADER_LEN as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                &[],
                None,
            );

            // When
            let (mut io, peers) = driver.io_context_and_peers();
            connection::dispatch::dispatch(
                core.command_borrow(),
                key,
                Some(&mut request),
                peers,
                io.process_io(),
            );
            time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                .await
                .unwrap()
                .unwrap();

            // Then
            assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_EXITED), Vec::new()));
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Given a dead client, when its peer ends, then dispatch does not start teardown a second time.
    #[test]
    fn dead_clients_ignore_peer_end() {
        use tokio::runtime;

        use crate::core::test_support as core_test_support;
        use crate::test_fixtures::control;
        use crate::{connection, driver};
        // Given
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _entered = runtime.enter();
        let owner = core_test_support::test_core();
        let root = owner.shared_state();
        let core = root.as_ref();
        let mut driver = driver::RoleDriver::start(owner).unwrap();
        let key = control::queued_client(core);
        let clients = core.client_borrow();
        let active_before = clients.with_clients(|clients| clients.client_keys());
        let peer_before = ClientView::new(clients, key).read(|client| client.peer_id());
        clients.with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .unwrap();
            client.apply_flags(ClientFlags::DEAD, ClientFlags::empty());
        });

        // When
        let (mut io, peers) = driver.io_context_and_peers();
        connection::dispatch::dispatch(core.command_borrow(), key, None, peers, io.process_io());

        // Then
        assert_eq!(
            clients.with_clients(|clients| clients.client_keys()),
            active_before,
            "peer end detached the already-dead client"
        );
        assert_eq!(
            ClientView::new(clients, key).read(|client| client.peer_id()),
            peer_before,
            "peer end discarded the already-dead client's peer"
        );
    }
}
