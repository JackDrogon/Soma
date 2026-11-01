use std::cell::{Cell, RefCell};

use soma_kernel::client_flags::ClientFlags;

use crate::acl::server_acl_map::ServerAclMap;

/// Mutable state owned by one server role root.
/// Collects upstream `server.c` globals: shutdown and listener requests,
/// and ACL storage. Marked targets belong to mux; the message log to ui; the turn clock to runtime.
pub struct ServerState {
    client_flags: Cell<ClientFlags>,
    exit_requested: Cell<bool>,
    listener_rebuild_requested: Cell<bool>,
    acl_entries: RefCell<ServerAclMap>,
    socket_attached: Cell<Option<bool>>,
}

impl ServerState {
    /// Creates an idle server state with no sampled attachment state.
    /// Listener creation, ACL initialization and the first turn's wall-clock sample happen later.
    pub fn new() -> Self {
        Self {
            client_flags: Cell::new(ClientFlags::empty()),
            exit_requested: Cell::new(false),
            listener_rebuild_requested: Cell::new(false),
            acl_entries: RefCell::new(ServerAclMap::default()),
            socket_attached: Cell::new(None),
        }
    }

    /// Server's inherited flags for newly accepted clients; the cell lives with this role root.
    pub fn client_flags(&self) -> &Cell<ClientFlags> {
        &self.client_flags
    }

    /// Shutdown request observed by the server turn, not confirmation that cleanup has completed.
    pub fn exit_requested(&self) -> &Cell<bool> {
        &self.exit_requested
    }

    /// Deferred listener-rebuild request consumed by the owning server turn.
    pub fn listener_rebuild_requested(&self) -> &Cell<bool> {
        &self.listener_rebuild_requested
    }

    /// Runs a synchronous ACL mutation while exclusively borrowing this server's entries.
    /// The callback must not re-enter ACL access before this borrow ends.
    pub(crate) fn with_acl_entries<R>(&self, use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
        use_entries(
            &mut self
                .acl_entries
                .borrow_mut(),
        )
    }

    /// Commits attachment state before filesystem access, retaining tmux's change-only update rule.
    pub(crate) fn socket_attachment_changed(&self, attached: bool) -> bool {
        self.socket_attached
            .replace(Some(attached))
            != Some(attached)
    }
}

impl Default for ServerState {
    fn default() -> Self {
        Self::new()
    }
}
