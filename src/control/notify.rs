use bstr::BString;

use crate::mux::{PaneId, SessionId, WindowId};

use crate::app::core::CoreState;
use crate::control::notification::ControlNotification;
use crate::events::EventContext;
use crate::events::payload::{Notification, NotificationData};

// The payload pins its objects, so the registry still holds them while an event is routed.
fn pane_id(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<PaneId> {
    let key = data.pane_key(name)?;
    core.with_registry(|registry| {
        registry
            .pane(key)
            .map(|pane| pane.id())
    })
}

fn window_id(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<WindowId> {
    let key = data.window_key(name)?;
    core.with_registry(|registry| {
        registry
            .window(key)
            .map(|window| window.id())
    })
}

fn session_id(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<SessionId> {
    let key = data.session_key(name)?;
    core.with_registry(|registry| {
        registry
            .session(key)
            .map(|session| session.id())
    })
}

fn client_name(core: &CoreState, data: &NotificationData, name: &[u8]) -> Option<BString> {
    let key = data.client_key(name)?;
    core.with_registry(|registry| {
        registry
            .client(key)
            .map(|client| BString::from(client.name()))
    })
}

/// Routes pinned event values to the control-client fan-out operations.
pub(super) fn control_notification(context: &EventContext<'_>) {
    let core = context.core();
    let clients = core.control_clients();
    match &**context {
        Notification::PaneModeChanged(data) => {
            if let Some(pane) = pane_id(core, data, b"pane") {
                clients.notify_all(ControlNotification::PaneModeChanged(pane));
            }
        }
        Notification::WindowLayoutChanged(data) => {
            if let Some(window) = window_id(core, data, b"window") {
                clients.window_layout_changed(window);
            }
        }
        Notification::WindowPaneChanged(data) => {
            let Some(window) = window_id(core, data, b"window") else {
                return;
            };
            let Some(pane) = pane_id(core, data, b"pane") else {
                return;
            };
            clients.notify_all(ControlNotification::WindowPaneChanged {
                window,
                pane,
            });
        }
        Notification::WindowUnlinked(data) => {
            if let Some(window) = window_id(core, data, b"window") {
                clients.window_unlinked(window);
            }
        }
        Notification::WindowLinked(data) => {
            if let Some(window) = window_id(core, data, b"window") {
                clients.window_linked(window);
            }
        }
        Notification::WindowRenamed(data) => {
            let Some(window) = window_id(core, data, b"window") else {
                return;
            };
            let Some(name) = data.get(b"new_name") else { return };
            clients.window_renamed(window, name);
        }
        Notification::ClientSessionChanged(data) => {
            let Some(changed) = data.client_key(b"client") else {
                return;
            };
            let Some(name) = client_name(core, data, b"client") else {
                return;
            };
            clients.client_session_changed(changed, &name);
        }
        Notification::ClientDetached(data) => {
            if let Some(name) = client_name(core, data, b"client") {
                clients.notify_all(ControlNotification::ClientDetached(&name));
            }
        }
        Notification::SessionRenamed(data) => {
            let Some(session) = session_id(core, data, b"session") else {
                return;
            };
            let Some(name) = data.get(b"new_name") else { return };
            clients.notify_all(ControlNotification::SessionRenamed {
                session,
                name,
            });
        }
        Notification::SessionCreated(_) | Notification::SessionClosed(_) => {
            clients.notify_all(ControlNotification::SessionsChanged);
        }
        Notification::SessionWindowChanged(data) => {
            let Some(session) = session_id(core, data, b"session") else {
                return;
            };
            let Some(window) = window_id(core, data, b"window") else {
                return;
            };
            clients.notify_all(ControlNotification::SessionWindowChanged {
                session,
                window,
            });
        }
        Notification::PasteBufferChanged(data) => {
            if let Some(name) = data.get(b"paste_buffer") {
                clients.notify_all(ControlNotification::PasteBufferChanged(name));
            }
        }
        Notification::PasteBufferDeleted(data) => {
            if let Some(name) = data.get(b"paste_buffer") {
                clients.notify_all(ControlNotification::PasteBufferDeleted(name));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::server_client::ClientFlags;
    use crate::app::server_client::test_support::register_test_client_with_flags_and_session;
    use crate::control::ControlGuard;
    use crate::control::state::{ControlBlockKind, ControlState};
    use crate::control::test_support::replies;
    use crate::format::{FormatFlags, FormatTag, FormatTree};
    use crate::geometry::Size;
    use crate::mux::model::{ClientKey, PaneKey, SessionKey, WindowKey};
    use crate::mux::session::fixtures::register_session;

    /// A client whose notifications stay observable in its ordinary reply queue.
    fn client(core: &CoreState, flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        let key = register_test_client_with_flags_and_session(core, b"client-\xff", flags, session);
        let mut state = ControlState::new();
        state.append_block(ControlBlockKind::Output {
            remaining: 1,
        });
        core.with_registry_mut(|registry| {
            registry
                .client_mut(key)
                .unwrap()
                .install_control_state(state)
        });
        key
    }

    /// A linked one-pane window built with production registry membership operations.
    fn linked_pane(core: &CoreState, session: SessionKey) -> (WindowKey, PaneKey) {
        crate::command::test_support::initialize_options(core);
        let pane = crate::mux::window::test_support::pane(
            core,
            Size {
                width: 10,
                height: 5,
            },
        );
        let window = core.with_registry_mut(|registry| {
            let window = registry
                .pane(pane)
                .unwrap()
                .window_key()
                .unwrap();
            let link = crate::mux::window::WinLinksMut::new(registry)
                .add_winlink(session, 0)
                .unwrap();
            registry
                .winlink_mut(link)
                .unwrap()
                .link_window(window);
            registry
                .window_mut(window)
                .unwrap()
                .add_winlink_key(link);
            registry
                .retain_window_link(window)
                .unwrap();
            registry
                .session_mut(session)
                .unwrap()
                .set_current_key(Some(link));
            window
        });
        (window, pane)
    }

    mod fan_out {
        use super::*;

        /// Given eligible, exiting, ordinary and detached clients, when events arrive, then only eligible sinks receive raw bytes in order.
        #[test]
        fn only_active_control_clients_receive_notifications_in_order() {
            // Given
            let core = test_core();
            core.control_clients()
                .build_events();
            let eligible = client(&core, ClientFlags::CONTROL, None);
            let ordinary = client(&core, ClientFlags::empty(), None);
            let exiting = client(&core, ClientFlags::CONTROL | ClientFlags::EXIT, None);
            let detached = client(&core, ClientFlags::CONTROL, None);
            core.with_registry_mut(|registry| assert!(registry.detach_client(detached)));

            // When
            let mut changed = NotificationData::new();
            changed.set(b"paste_buffer", b"buffer-\xff");
            core.events()
                .fire(Notification::PasteBufferChanged(changed));
            let mut deleted = NotificationData::new();
            deleted.set(b"paste_buffer", b"buffer-\xfe");
            core.events()
                .fire(Notification::PasteBufferDeleted(deleted));
            core.events()
                .fire(Notification::SessionCreated(NotificationData::new()));
            core.events()
                .fire(Notification::SessionClosed(NotificationData::new()));

            // Then
            assert_eq!(
                replies(&core, eligible),
                [
                    b"%paste-buffer-changed buffer-\xff".to_vec(),
                    b"%paste-buffer-deleted buffer-\xfe".to_vec(),
                    b"%sessions-changed".to_vec(),
                    b"%sessions-changed".to_vec(),
                ]
            );
            for key in [ordinary, exiting, detached] {
                assert!(replies(&core, key).is_empty(), "ineligible client {key:?} received a notification");
            }
        }

        /// Given a command guard, when routed notifications arrive, then the end precedes their original event order.
        #[test]
        fn routed_notifications_wait_for_the_guard_to_close() {
            // Given
            let core = test_core();
            core.control_clients()
                .build_events();
            let key = client(&core, ClientFlags::CONTROL, None);
            let control = core
                .control_clients()
                .context(key);
            control.write_guard(ControlGuard::Begin, 10, 2, true);

            // When
            core.events()
                .fire(Notification::SessionCreated(NotificationData::new()));
            let mut data = NotificationData::new();
            data.set(b"paste_buffer", b"raw-\xff");
            core.events()
                .fire(Notification::PasteBufferDeleted(data));
            control.write_guard(ControlGuard::End, 10, 2, true);

            // Then
            assert_eq!(
                replies(&core, key),
                [
                    b"%begin 10 2 1".to_vec(),
                    b"%end 10 2 1".to_vec(),
                    b"%sessions-changed".to_vec(),
                    b"%paste-buffer-deleted raw-\xff".to_vec(),
                ]
            );
        }

        /// Given incomplete payloads, when every routed event is published, then no partial notification is emitted.
        #[test]
        fn incomplete_payloads_emit_nothing() {
            // Given
            let core = test_core();
            core.control_clients()
                .build_events();
            let key = client(&core, ClientFlags::CONTROL, None);

            // When
            for event in [
                Notification::PaneModeChanged(NotificationData::new()),
                Notification::WindowLayoutChanged(NotificationData::new()),
                Notification::WindowPaneChanged(NotificationData::new()),
                Notification::WindowLinked(NotificationData::new()),
                Notification::WindowUnlinked(NotificationData::new()),
                Notification::WindowRenamed(NotificationData::new()),
                Notification::ClientSessionChanged(NotificationData::new()),
                Notification::ClientDetached(NotificationData::new()),
                Notification::SessionRenamed(NotificationData::new()),
                Notification::SessionWindowChanged(NotificationData::new()),
                Notification::PasteBufferChanged(NotificationData::new()),
                Notification::PasteBufferDeleted(NotificationData::new()),
                Notification::custom(b"not-a-control-event", NotificationData::new()),
            ] {
                core.events()
                    .fire(event);
            }

            // Then
            assert!(replies(&core, key).is_empty());
        }
    }

    mod object_notifications {
        use super::*;

        /// Given a ready linked layout, when its event arrives, then only clients linked to that window receive its expanded bytes.
        #[test]
        fn layout_expansion_is_sent_only_to_linked_clients() {
            // Given
            let core = test_core();
            let session = register_session(&core, 43, b"session", 3);
            let other = register_session(&core, 44, b"other", 3);
            let (window, pane) = linked_pane(&core, session);
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window)
                    .unwrap();
                let root = window
                    .layout_mut()
                    .create(None);
                window
                    .layout_mut()
                    .set_size(root, 10, 5, 0, 0);
                window
                    .layout_mut()
                    .make_leaf(root, pane);
                window.set_layout_root(Some(root));
            });
            core.control_clients()
                .build_events();
            let linked = client(&core, ClientFlags::CONTROL, Some(session));
            let unlinked = client(&core, ClientFlags::CONTROL, Some(other));
            let unattached = client(&core, ClientFlags::CONTROL, None);
            let winlink = core.with_registry(|registry| {
                registry
                    .session(session)
                    .unwrap()
                    .current_key()
            });
            let mut tree =
                FormatTree::new_no_jobs(&core, Some(linked), None, FormatTag::None, FormatFlags::empty());
            tree.defaults_by_key(Some(linked), Some(session), winlink, None);
            let expected = tree.expand(
                b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
            );

            // When
            let mut data = NotificationData::new();
            data.set_window_key(&core, b"window", window);
            core.events()
                .fire(Notification::WindowLayoutChanged(data));

            // Then
            assert_eq!(replies(&core, linked), [expected.to_vec()]);
            assert!(replies(&core, unlinked).is_empty());
            assert!(replies(&core, unattached).is_empty());
        }

        /// Given linked, unlinked and unattached clients, when window events arrive, then each sees its own scope and IDs.
        #[test]
        fn window_scope_is_selected_per_attached_client() {
            // Given
            let core = test_core();
            let session = register_session(&core, 43, b"session-\xff", 3);
            let other = register_session(&core, 44, b"other", 3);
            let (window, pane) = linked_pane(&core, session);
            core.control_clients()
                .build_events();
            let linked = client(&core, ClientFlags::CONTROL, Some(session));
            let unlinked = client(&core, ClientFlags::CONTROL, Some(other));
            let unattached = client(&core, ClientFlags::CONTROL, None);

            // When
            let mut data = NotificationData::new();
            data.set_pane_key(&core, b"pane", pane);
            core.events()
                .fire(Notification::PaneModeChanged(data));
            let mut data = NotificationData::new();
            data.set_pane_key(&core, b"pane", pane);
            data.set_window_key(&core, b"window", window);
            core.events()
                .fire(Notification::WindowPaneChanged(data));
            for event in [Notification::WindowLinked, Notification::WindowUnlinked, Notification::WindowRenamed]
            {
                let mut data = NotificationData::new();
                data.set_window_key(&core, b"window", window);
                data.set(b"new_name", b"window-\xfe");
                core.events()
                    .fire(event(data));
            }
            let mut data = NotificationData::new();
            data.set_session_key(&core, b"session", session);
            data.set_window_key(&core, b"window", window);
            core.events()
                .fire(Notification::SessionWindowChanged(data));

            // Then
            let common = [b"%pane-mode-changed %0".to_vec(), b"%window-pane-changed @0 %0".to_vec()];
            assert_eq!(
                replies(&core, linked),
                [
                    common[0].clone(),
                    common[1].clone(),
                    b"%window-add @0".to_vec(),
                    b"%window-close @0".to_vec(),
                    b"%window-renamed @0 window-\xfe".to_vec(),
                    b"%session-window-changed $43 @0".to_vec()
                ]
            );
            assert_eq!(
                replies(&core, unlinked),
                [
                    common[0].clone(),
                    common[1].clone(),
                    b"%unlinked-window-add @0".to_vec(),
                    b"%unlinked-window-close @0".to_vec(),
                    b"%unlinked-window-renamed @0 window-\xfe".to_vec(),
                    b"%session-window-changed $43 @0".to_vec()
                ]
            );
            assert_eq!(
                replies(&core, unattached),
                [common[0].clone(), common[1].clone(), b"%session-window-changed $43 @0".to_vec()]
            );
        }

        /// Given the changed client and an attached observer, when session events arrive, then their distinct names and IDs stay byte-exact.
        #[test]
        fn session_changes_distinguish_the_changed_client_from_observers() {
            // Given
            let core = test_core();
            let session = register_session(&core, 43, b"session-\xff", 3);
            core.control_clients()
                .build_events();
            let changed = client(&core, ClientFlags::CONTROL, Some(session));
            let observer = client(&core, ClientFlags::CONTROL, Some(session));
            let unattached = client(&core, ClientFlags::CONTROL, None);

            // When
            let mut data = NotificationData::new();
            data.set_client_key(&core, b"client", changed);
            core.events()
                .fire(Notification::ClientSessionChanged(data));
            let mut data = NotificationData::new();
            data.set_session_key(&core, b"session", session);
            data.set(b"new_name", b"new-\xfe");
            core.events()
                .fire(Notification::SessionRenamed(data));
            let mut data = NotificationData::new();
            data.set_client_key(&core, b"client", changed);
            core.events()
                .fire(Notification::ClientDetached(data));

            // Then
            let tail = [b"%session-renamed $43 new-\xfe".to_vec(), b"%client-detached client-\xff".to_vec()];
            assert_eq!(
                replies(&core, changed),
                [b"%session-changed $43 session-\xff".to_vec(), tail[0].clone(), tail[1].clone()]
            );
            assert_eq!(
                replies(&core, observer),
                [
                    b"%client-session-changed client-\xff $43 session-\xff".to_vec(),
                    tail[0].clone(),
                    tail[1].clone()
                ]
            );
            assert_eq!(replies(&core, unattached), tail);
        }

        /// Given a linked window without a layout root, when its layout event arrives, then it remains silent.
        #[test]
        fn layout_notifications_require_a_layout_root() {
            // Given
            let core = test_core();
            let session = register_session(&core, 43, b"session", 3);
            let (window, _) = linked_pane(&core, session);
            core.control_clients()
                .build_events();
            let key = client(&core, ClientFlags::CONTROL, Some(session));

            // When
            let mut data = NotificationData::new();
            data.set_window_key(&core, b"window", window);
            core.events()
                .fire(Notification::WindowLayoutChanged(data));

            // Then
            assert!(replies(&core, key).is_empty());
        }
    }
}
