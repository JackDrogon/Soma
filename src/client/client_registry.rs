//! Role-owned client storage, pins and active accept-order traversal.

use crate::client::Client;
use crate::kernel::model_key::{ClientKey, ClientPin, PaneKey};
use crate::kernel::owners::{PinError, PinnedOwners};
use crate::kernel::pane_id::PaneId;
use crate::mux::ModelRegistry;
use crate::mux::session::Session;
use crate::mux::window::Window;
use crate::tmux_transport::PeerId;

/// Owns retained clients and their active accept-order membership for one role.
#[derive(Default)]
pub struct ClientRegistry {
    clients: PinnedOwners<ClientKey, Client>,
    client_order: Vec<ClientKey>,
}

impl ClientRegistry {
    /// Owns a client with one initial pin and appends it to active accept-order traversal.
    /// Binding identity and initializing endpoint state remain the caller's responsibility.
    pub(crate) fn insert_client(&mut self, value: Client) -> ClientKey {
        let key = self
            .clients
            .insert(value);
        self.client_order
            .push(key);
        key
    }

    /// Borrows client storage including detached owners; stale or removed keys yield `None`.
    pub fn client(&self, key: ClientKey) -> Option<&Client> {
        self.clients
            .get(key)
    }

    /// Resolves a stored client's session for this registry borrow.
    /// Returns `None` for stale client/session keys or no attachment; public index
    /// membership is not checked, so retained detached owners remain addressable.
    pub fn client_session<'m>(&self, models: &'m ModelRegistry, key: ClientKey) -> Option<&'m Session> {
        let session = self
            .client(key)?
            .session_key()?;
        models.session(session)
    }

    /// Resolves the attached session's current semantically live window without retaining it.
    /// Missing attachment, current link, stale relationships, or destroyed windows yield `None`.
    pub fn client_current_window<'m>(&self, models: &'m ModelRegistry, key: ClientKey) -> Option<&'m Window> {
        let session = self.client_session(models, key)?;
        let winlink = models.winlink(session.current_key()?)?;
        models.window(winlink.window_key()?)
    }

    /// Resolves a public pane id only when its window is linked to the client's session.
    /// Missing client/session/pane/window relationships or unmatched session links
    /// yield `None`; the returned key carries no keep-alive pin.
    pub fn client_pane_key(&self, models: &ModelRegistry, client: ClientKey, pane: PaneId) -> Option<PaneKey> {
        let session = self.client_session(models, client)?;
        let pane = models.pane_key_by_id(pane)?;
        let window = models
            .pane(pane)?
            .window_key()?;
        for winlink in session
            .windows()
            .values()
        {
            let Some(winlink) = models.winlink(*winlink) else {
                continue;
            };
            if winlink.window_key() == Some(window) {
                return Some(pane);
            }
        }
        None
    }

    /// Exclusively borrows retained client storage; stale or removed keys yield `None`.
    pub fn client_mut(&mut self, key: ClientKey) -> Option<&mut Client> {
        self.clients
            .get_mut(key)
    }

    /// Includes detached clients retained until their deferred cleanup completes.
    pub fn clients(&self) -> impl Iterator<Item = &Client> {
        self.clients
            .values()
    }

    /// Includes detached clients still retained by an endpoint or payload pin.
    #[cfg(soma_internal_resource_probe)]
    pub fn retained_clients(&self) -> impl Iterator<Item = &Client> {
        self.clients
            .values()
    }

    /// Snapshots active clients in accept order, excluding detached retained storage.
    /// Callers must recheck membership after callbacks; the vector does not pin clients.
    pub fn client_keys(&self) -> Vec<ClientKey> {
        self.client_order
            .clone()
    }

    /// Borrows active client identities in accept order until the registry borrow ends.
    pub fn active_client_keys(&self) -> &[ClientKey] {
        &self.client_order
    }

    /// Includes detached clients retained by their endpoint close barrier.
    pub fn client_storage_keys(&self) -> impl Iterator<Item = ClientKey> + '_ {
        self.clients
            .keys()
    }

    /// The stored client keeping `peer`'s sender: the peer's frames go to it. Loss drops a client's sender, so a
    /// lost client's former peer has no holder.
    pub fn client_with_peer(&self, peer: PeerId) -> Option<ClientKey> {
        // The driver asks this for every live peer on every turn; one pass over the stored clients avoids
        // looking each key up again.
        self.clients
            .iter()
            .find_map(|(key, client)| (client.peer_id() == Some(peer)).then_some(key))
    }

    /// Borrows only clients still in active accept-order traversal.
    /// Detached, stale, or removed keys yield `None`, even if detached storage is retained.
    pub fn active_client(&self, key: ClientKey) -> Option<&Client> {
        if !self
            .client_order
            .contains(&key)
        {
            return None;
        }
        self.client(key)
    }

    /// Borrows the first active client in accept order, or `None` when none remains.
    pub fn first_client(&self) -> Option<&Client> {
        let key = self
            .client_order
            .first()?;
        self.client(*key)
    }

    /// Tests active accept-order membership without counting detached retained owners.
    pub fn has_active_clients(&self) -> bool {
        !self
            .client_order
            .is_empty()
    }

    /// Removes active traversal membership without closing endpoints or releasing pins.
    /// Returns false when already absent; true preserves relative accept order of other clients.
    pub fn detach_client(&mut self, key: ClientKey) -> bool {
        let Some(index) = self
            .client_order
            .iter()
            .position(|candidate| *candidate == key)
        else {
            return false;
        };
        self.client_order
            .remove(index);
        true
    }

    /// Acquires a client keep-alive pin; missing storage or pin overflow returns an error.
    pub(crate) fn pin_client(&mut self, key: ClientKey) -> std::result::Result<usize, PinError> {
        self.clients
            .pin(key)
    }

    /// Issues explicit ownership of one pin; missing storage or pin overflow returns an error.
    pub fn retain(&mut self, key: ClientKey) -> std::result::Result<ClientPin, PinError> {
        self.pin_client(key)?;
        Ok(ClientPin::new(key))
    }

    /// Releases a client pin without reclaiming; missing keys or no matching pin are errors.
    pub(crate) fn unpin_client(&mut self, key: ClientKey) -> std::result::Result<usize, PinError> {
        self.clients
            .unpin(key)
    }

    /// Observes retained client pins, or `None` for a stale/removed owner.
    pub fn client_pins(&self, key: ClientKey) -> Option<usize> {
        self.clients
            .pins(key)
    }

    /// Takes detached, unpinned client storage; active, pinned, or missing keys yield `None`.
    /// Endpoint teardown must already be complete, and owner destruction must occur outside the borrow.
    pub fn remove_client(&mut self, key: ClientKey) -> Option<Client> {
        if self
            .client_order
            .contains(&key)
        {
            return None;
        }
        self.clients
            .remove_unpinned(key)
    }
}

/// Test hooks other contexts' tests use; the registry's storage steps are not widened for them.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    use super::ClientRegistry;
    use crate::client::Client;
    use crate::kernel::model_key::ClientKey;
    use crate::kernel::owners::PinError;

    /// `ClientRegistry::insert_client`: stores the owner with its initial pin and accept order.
    pub fn insert_client(registry: &mut ClientRegistry, value: Client) -> ClientKey {
        registry.insert_client(value)
    }

    /// `ClientRegistry::pin_client`.
    pub fn pin_client(registry: &mut ClientRegistry, key: ClientKey) -> std::result::Result<usize, PinError> {
        registry.pin_client(key)
    }

    /// `ClientRegistry::unpin_client`.
    pub fn unpin_client(registry: &mut ClientRegistry, key: ClientKey) -> std::result::Result<usize, PinError> {
        registry.unpin_client(key)
    }
}

#[cfg(test)]
mod tests {
    use super::ClientRegistry;
    use crate::client::Client;

    /// Given accepted clients, when a snapshot member detaches during traversal, then accept order remains.
    #[test]
    fn client_snapshot_keeps_accept_order_and_rechecks_membership() {
        // Given
        let mut registry = ClientRegistry::default();
        let first = registry.insert_client(Client::empty());
        let removed = registry.insert_client(Client::empty());
        let third = registry.insert_client(Client::empty());
        let snapshot = registry.client_keys();
        let mut visited = Vec::new();

        // When
        for key in snapshot {
            if key == first {
                assert!(registry.detach_client(removed));
            }
            if registry
                .active_client(key)
                .is_some()
            {
                visited.push(key);
            }
        }

        // Then
        assert_eq!(visited, vec![first, third], "snapshot order skips detached clients");
        assert_eq!(registry.client_pins(removed), Some(1), "detachment preserves the storage pin");
    }
}
