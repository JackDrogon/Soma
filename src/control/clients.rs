use crate::app::core::CoreState;
use crate::app::server_client::ClientFlags;
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree};
use crate::mux::WindowId;
use crate::mux::model::ClientKey;
#[cfg(soma_internal_resource_probe)]
use crate::runtime::census::{OwnerFamily, ResourceCensus};
use bstr::BString;

use super::ControlCtx;
use super::notification::{ControlNotification, WindowScope};
use super::transport::ControlTransport;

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
                            .flags()
                            .contains(ClientFlags::CONTROL)
                            && !client
                                .flags()
                                .contains(ClientFlags::EXIT)
                            && client
                                .control_state()
                                .is_some()
                    })
            })
    }

    /// Advances deferred control output and EOF work for active clients in registry order.
    pub(crate) fn dispatch(&self) {
        for client in self.active_keys() {
            ControlTransport::new(self.core, client).dispatch();
        }
    }

    /// Fans out one notification to the active control sinks in registry order.
    pub(super) fn notify_all(&self, notification: ControlNotification<'_>) {
        for client in self.active_keys() {
            if self.should_notify(client) {
                self.context(client)
                    .notify(notification);
            }
        }
    }

    /// Expands a ready layout separately for each client linked to its window.
    pub(super) fn window_layout_changed(&self, window: WindowId) {
        let ready = self
            .core
            .with_registry(|registry| {
                let Some(window) = registry
                    .window_key_by_id(window)
                    .and_then(|key| registry.window(key))
                else {
                    return false;
                };
                !window
                    .winlinks()
                    .is_empty()
                    && window
                        .layout_root()
                        .is_some()
            });
        if !ready {
            return;
        }
        for client in self.active_keys() {
            if !self.should_notify(client) {
                continue;
            }
            let Some(expanded) = expand_layout_change(self.core, client, window) else {
                continue;
            };
            self.context(client)
                .notify(ControlNotification::LayoutChanged(&expanded));
        }
    }

    /// Reports a removed link using each recipient's remaining window membership.
    pub(super) fn window_unlinked(&self, window: WindowId) {
        self.notify_window(window, |scope| ControlNotification::WindowClosed {
            scope,
            window,
        });
    }

    /// Reports a new link using each recipient's own window membership.
    pub(super) fn window_linked(&self, window: WindowId) {
        self.notify_window(window, |scope| ControlNotification::WindowAdded {
            scope,
            window,
        });
    }

    /// Reports the captured window name without consulting a later rename.
    pub(super) fn window_renamed(&self, window: WindowId, name: &[u8]) {
        self.notify_window(window, |scope| ControlNotification::WindowRenamed {
            scope,
            window,
            name,
        });
    }

    fn notify_window<'n>(&self, window: WindowId, build: impl Fn(WindowScope) -> ControlNotification<'n>) {
        for client in self.active_keys() {
            if !self.should_notify(client) {
                continue;
            }
            let Some(scope) = window_scope(self.core, client, window) else {
                continue;
            };
            self.context(client)
                .notify(build(scope));
        }
    }

    /// Distinguishes the changed client from attached observers of its current session.
    pub(super) fn client_session_changed(&self, changed: ClientKey, changed_name: &[u8]) {
        let Some((session, session_name)) = self
            .core
            .with_registry(|registry| {
                let session = registry.client_session(changed)?;
                Some((session.id(), BString::from(session.name())))
            })
        else {
            return;
        };
        for client in self.active_keys() {
            if !self.should_notify(client)
                || self
                    .core
                    .with_registry(|registry| {
                        registry
                            .client_session(client)
                            .is_none()
                    })
            {
                continue;
            }
            let notification = if client == changed {
                ControlNotification::SessionChanged {
                    session,
                    name: &session_name,
                }
            } else {
                ControlNotification::ClientSessionChanged {
                    client_name: changed_name,
                    session,
                    session_name: &session_name,
                }
            };
            self.context(client)
                .notify(notification);
        }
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

fn window_scope(core: &CoreState, client: ClientKey, window: WindowId) -> Option<WindowScope> {
    core.with_registry(|registry| {
        let session = registry.client_session(client)?;
        let window = registry.window_key_by_id(window)?;
        let linked = session
            .windows()
            .values()
            .any(|winlink| {
                registry
                    .winlink(*winlink)
                    .is_some_and(|winlink| winlink.window_key() == Some(window))
            });
        Some(if linked {
            WindowScope::Linked
        } else {
            WindowScope::Unlinked
        })
    })
}

// Format expansion can re-enter the registry, so only keys leave the membership lookup.
fn expand_layout_change(core: &CoreState, client: ClientKey, window: WindowId) -> Option<BString> {
    let (session, winlink) = core.with_registry(|registry| {
        let client = registry.active_client(client)?;
        let session = registry.client_session(client.key()?)?;
        let window = registry.window_key_by_id(window)?;
        let winlink = session
            .windows()
            .values()
            .find_map(|key| {
                let winlink = registry.winlink(*key)?;
                (winlink.window_key() == Some(window)).then_some(winlink)
            })?;
        Some((session.key(), winlink.key()))
    })?;
    let mut tree = FormatTree::new_for_keys(
        core,
        FormatContext::Jobs,
        Some(client),
        None,
        FormatTag::None,
        FormatFlags::empty(),
    );
    tree.defaults_by_key(Some(client), session, winlink, None);
    Some(
        tree.expand(
            b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::server_client::test_support::register_test_client_with_flags;
    use crate::control::ControlState;

    mod notification_eligibility {
        use super::*;

        /// Given control clients with missing state, exit requests or detachment, when selected, then only a live sink qualifies.
        #[test]
        fn notifications_require_active_control_state_without_exit() {
            // Given
            let core = test_core();
            let clients = ControlClients::new(&core);
            for flags in [ClientFlags::empty(), ClientFlags::CONTROL, ClientFlags::CONTROL | ClientFlags::EXIT] {
                let key = register_test_client_with_flags(&core, b"notify-\xff", flags);
                assert!(!clients.should_notify(key), "client without state: {flags:?}");
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(key)
                        .unwrap()
                        .install_control_state(ControlState::new());
                });

                // When / Then
                assert_eq!(clients.should_notify(key), flags == ClientFlags::CONTROL, "flags {flags:?}");
                core.with_registry_mut(|registry| assert!(registry.detach_client(key)));
                assert!(!clients.should_notify(key), "detached client qualified: {flags:?}");
            }
        }
    }
}
