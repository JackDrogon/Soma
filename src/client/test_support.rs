use super::Client;
use super::client_messages::ClientIdentify;
use crate::app::core::CoreState;
use crate::ipc::{PeerMessage, PeerMessageHeader};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, SessionKey};
use crate::process::MessageType;
use bstr::BString;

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
        PeerMessageHeader {
            message_type: u32::from(MessageType::MSG_IDENTIFY_ENVIRON),
            encoded_len: (crate::ipc::codec::WIRE_HEADER_LEN + entry.len()) as u32,
            peer_id: 0,
            process_id: 0,
        },
        entry.to_vec(),
        None,
    );
    let mut io = driver.io_context();
    ClientIdentify::new(core.client_borrow(), key)
        .dispatch(MessageType::MSG_IDENTIFY_ENVIRON, &mut message, io.io())
        .unwrap();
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

/// Creates an inherited peer with the server's complete presentation setup for lifecycle tests.
pub(crate) fn create_client_from_fd(
    core: &CoreState,
    fd: std::os::fd::OwnedFd,
    io: &mut crate::server::ServerIo<'_>,
) -> ClientKey {
    let key = super::create_client_from_fd(core.client_borrow(), fd, io.process_io());
    crate::server::client_lifecycle::initialize_view(core.server_borrow(), key);
    key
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
