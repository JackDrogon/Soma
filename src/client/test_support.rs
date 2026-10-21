use super::Client;
use crate::app::core::CoreState;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, SessionKey};
use crate::tmux_transport::PeerMessage;
use bstr::BString;
use soma_tmux_ipc::{FrameHeader, MessageType, WIRE_HEADER_LEN};

/// Lends fixture appearance state without exposing the client aggregate's private component.
pub(crate) fn with_appearance<R>(
    core: &CoreState,
    key: ClientKey,
    update: impl FnOnce(&mut crate::ui::client_view::ClientViewState) -> R,
) -> R {
    core.ui_borrow()
        .with_client_view_mut(key, update)
        .expect("fixture client view is registered")
}

/// Delivers a NUL-terminated environment entry the way an identifying client sends it.
pub(crate) fn identify_environment(
    core: &CoreState,
    driver: &mut crate::app::driver::RoleDriver,
    key: ClientKey,
    entry: &[u8],
) {
    let mut message = PeerMessage::from_parts(
        FrameHeader {
            message_type: u32::from(MessageType::MSG_IDENTIFY_ENVIRON),
            encoded_len: (WIRE_HEADER_LEN + entry.len()) as u32,
            peer_id: 0,
            process_id: 0,
        },
        entry.to_vec(),
        None,
    );
    let (mut io, peers) = driver.io_context_and_peers();
    crate::connection::dispatch(core.command_borrow(), key, Some(&mut message), peers, io.process_io());
}

/// Identifies a registered client the way a client process with a terminal does: `MSG_IDENTIFY_STDIN` carrying
/// `stdin`, then `MSG_IDENTIFY_DONE`, each through the connection frame entry.
pub(crate) fn identify_terminal(
    core: &CoreState,
    driver: &mut crate::app::driver::RoleDriver,
    key: ClientKey,
    stdin: std::os::fd::OwnedFd,
) {
    use crate::runtime::witness::Descriptor;

    for (message_type, descriptor) in [
        (MessageType::MSG_IDENTIFY_STDIN, Some(Descriptor::owned(stdin))),
        (MessageType::MSG_IDENTIFY_DONE, None),
    ] {
        let mut message = PeerMessage::from_parts(
            FrameHeader {
                message_type: u32::from(message_type),
                encoded_len: WIRE_HEADER_LEN as u32,
                peer_id: 0,
                process_id: 0,
            },
            Vec::new(),
            descriptor,
        );
        let (mut io, peers) = driver.io_context_and_peers();
        crate::connection::dispatch(core.command_borrow(), key, Some(&mut message), peers, io.process_io());
    }
}

/// Delivers `MSG_IDENTIFY_CWD` for `path` the way an identifying client sends it, through the connection entry.
pub(crate) fn identify_cwd(
    core: &CoreState,
    driver: &mut crate::app::driver::RoleDriver,
    key: ClientKey,
    path: &[u8],
) {
    let mut payload = path.to_vec();
    payload.push(0);
    let mut message = PeerMessage::from_parts(
        FrameHeader {
            message_type: u32::from(MessageType::MSG_IDENTIFY_CWD),
            encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
            peer_id: 0,
            process_id: 0,
        },
        payload,
        None,
    );
    let (mut io, peers) = driver.io_context_and_peers();
    crate::connection::dispatch(core.command_borrow(), key, Some(&mut message), peers, io.process_io());
}

/// Registers a named client whose terminal and owner share the same stable identity.
pub(crate) fn register_test_client(core: &CoreState, name: &[u8]) -> ClientKey {
    register_test_client_with_flags(core, name, ClientFlags::empty())
}

/// Registers a named client with caller-selected initial flags and no session.
pub(crate) fn register_test_client_with_flags(core: &CoreState, name: &[u8], flags: ClientFlags) -> ClientKey {
    register_test_client_with_flags_and_session(core, name, flags, None)
}

/// Registers a named client attached to an existing session without attachment side effects.
pub(crate) fn register_test_client_with_session(
    core: &CoreState,
    name: &[u8],
    session: SessionKey,
) -> ClientKey {
    register_test_client_with_flags_and_session(core, name, ClientFlags::empty(), Some(session))
}

/// Registers a client with explicit flags and attachment, preserving byte names and TTY identity.
pub(crate) fn register_test_client_with_flags_and_session(
    core: &CoreState,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
    register_client(core.ui_borrow(), name, flags, session)
}

/// Registers fixture storage and its view using only the live presentation inputs.
pub(crate) fn register_client(
    ui: crate::ui::UiBorrow<'_>,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
    let clients = ui.clients();
    let mut owner = Box::new(Client::empty());
    owner.identify_name(Some(BString::from(name)));
    owner.apply_flags(flags, ClientFlags::empty());
    let key = clients.with_registry_and_clients_mut(|models, clients| {
        owner.set_session(session.map(|key| {
            models
                .session(key)
                .expect("fixture session is registered")
        }));
        clients.insert_client(owner)
    });
    clients.with_clients_mut(|registry| {
        registry
            .client_mut(key)
            .unwrap()
            .set_registry_identity(clients.root(), key);
    });
    ui.views()
        .register(key);
    key
}

/// Gives a fixture client the status and message deadline orders that `server_client_create` allocates,
/// so command errors queued for it can be shown on its status line.
pub(crate) fn install_status_deadline_orders(core: &CoreState, key: ClientKey) {
    let [status_order, message_order] = [(); 2].map(|()| {
        core.mux_borrow()
            .deadlines()
            .new_deadline_order()
    });
    core.ui_borrow()
        .with_client_view_mut(key, |view| {
            view.set_status_deadline_order(status_order);
            view.set_message_deadline_order(message_order);
        })
        .unwrap();
}

/// A named registered session with status and locking disabled, created through the safe domain API.
pub(crate) fn session(core: &CoreState, name: &[u8]) -> SessionKey {
    let mut options =
        Box::new(crate::config::options::OptionStore::new(Some(crate::config::options::OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    let key = crate::server::session_lifecycle::create_session(
        core.server_borrow(),
        crate::mux::session::SessionInit {
            prefix: None,
            name: Some(name),
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        },
    );
    core.mux_borrow()
        .with_registry_mut(|registry| registry.unpin_session(key))
        .unwrap();
    key
}
