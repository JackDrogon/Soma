use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::mux::model::ClientKey;
#[cfg(soma_internal_resource_probe)]
use crate::runtime::census::{OwnerFamily, ResourceCensus};

use super::ControlCtx;

/// Control-specific operations over registered clients, including retained closing clients.
#[derive(Clone, Copy)]
pub(crate) struct ControlClients<'a> {
    core: &'a CoreState,
}

impl<'a> ControlClients<'a> {
    /// Borrows the control-client domain without owning or pinning clients.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Borrows protocol operations for one client identity.
    pub(crate) fn context(&self, client: ClientKey) -> ControlCtx<'a> {
        ControlCtx::new(self.core, client)
    }

    /// Appends control notification sinks before schema hook sinks at server startup.
    pub(crate) fn build_events(&self) {
        let events = crate::events::Events::new(self.core);
        for name in [
            b"pane-mode-changed".as_slice(),
            b"window-layout-changed",
            b"window-pane-changed",
            b"window-unlinked",
            b"window-linked",
            b"window-renamed",
            b"client-session-changed",
            b"client-detached",
            b"session-renamed",
            b"session-created",
            b"session-closed",
            b"session-window-changed",
            b"paste-buffer-changed",
            b"paste-buffer-deleted",
        ] {
            events.add_sink(name, super::notify::control_notification);
        }
    }

    /// Snapshots active client identities in their notification fan-out order.
    pub(super) fn active_keys(&self) -> Vec<ClientKey> {
        self.core
            .with_registry(|registry| registry.client_keys())
    }

    /// Reports whether an active client can receive control notifications.
    pub(super) fn should_notify(&self, client: ClientKey) -> bool {
        self.core
            .with_registry(|registry| {
                registry
                    .active_client(client)
                    .is_some_and(|client| {
                        client
                            .flags
                            .contains(ClientFlags::CONTROL)
                            && !client
                                .flags
                                .contains(ClientFlags::EXIT)
                            && client
                                .control_state()
                                .is_some()
                    })
            })
    }

    /// Counts reply and deferred-notification payload not yet handed to endpoints.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn census(&self, census: &mut ResourceCensus) {
        self.core
            .with_registry(|registry| {
                // The owner walk includes detached clients retained by their endpoint close barrier.
                for client in registry.retained_clients() {
                    let Some(state) = client.control_state() else { continue };
                    let (bytes, storage) = state.owned_payload();
                    census.add_payload(bytes, storage);
                }
            });
        census.cover(OwnerFamily::Control);
    }
}
