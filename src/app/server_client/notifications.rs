use super::*;

pub(super) fn client_notification(core: &CoreState, client: ClientKey) -> Box<NotificationData> {
    let mut target = FindState::default();
    let mut event = NotificationData::new();
    target.fill_from_client(core, Some(client), FindFlags::empty());
    event.set_target_keys(core, &target);
    event.set_client_key(core, b"client", client);
    if let Some(session) = target.session_key() {
        event.set_session_key(core, b"session", session);
    }
    if let Some(window) = target.window_key() {
        event.set_window_key(core, b"window", window);
    }
    let index = core.with_registry(|registry| {
        let winlink = registry.winlink(target.winlink_key()?)?;
        Some(winlink.idx)
    });
    if let Some(index) = index.or((target.index != -1).then_some(target.index)) {
        event.set_int(b"window_index", index);
    }
    if let Some(pane) = target.pane_key() {
        event.set_pane_key(core, b"pane", pane);
    }
    event
}

pub(super) fn server_client_fire_session_changed(
    core: &CoreState,
    client: ClientKey,
    old_session: Option<SessionKey>,
) {
    let mut event = client_notification(core, client);
    if let Some(session) = event.session_key(b"session") {
        event.set_session_key(core, b"new_session", session);
    }
    if let Some(session) = old_session {
        event.set_session_key(core, b"old_session", session);
    }
    core.events()
        .fire(Notification::ClientSessionChanged(event));
}

pub(super) fn server_client_fire_resized(core: &CoreState, client: ClientKey, old_width: u32, old_height: u32) {
    let mut event = client_notification(core, client);
    let size = core.with_registry(|registry| {
        let client = registry
            .client(client)
            .expect("resized client disappeared");
        crate::geometry::Size {
            width: client
                .tty
                .width,
            height: client
                .tty
                .height,
        }
    });
    event.set_uint(b"width", size.width);
    event.set_uint(b"height", size.height);
    event.set_uint(b"old_width", old_width);
    event.set_uint(b"old_height", old_height);
    core.events()
        .fire(Notification::ClientResized(event));
}

#[cfg(test)]
mod tests {
    use super::*;

    mod resize {
        use super::*;
        use std::cell::RefCell;
        use std::collections::BTreeMap;
        use std::rc::Rc;

        /// Given a registered client, when a resize is published, then old and new sizes are retained
        /// and the subscriber can re-enter the registry without a live sender borrow.
        #[test]
        fn resize_payload_keeps_sizes_and_allows_subscriber_reentry() {
            // Given
            let core = crate::app::core::test_core();
            let client = core.with_registry_mut(|registry| {
                let key = registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("client fixture"));
                let client = registry
                    .client_mut(key)
                    .unwrap();
                client.set_registry_identity(core.handle(), key);
                client
                    .tty
                    .width = 100;
                client
                    .tty
                    .height = 30;
                key
            });
            let values = Rc::new(RefCell::new(BTreeMap::new()));
            let received = Rc::clone(&values);
            let sink = core
                .events()
                .add_sink(b"client-resized", move |context| {
                    assert_eq!(
                        context
                            .data()
                            .client_key(b"client"),
                        Some(client)
                    );
                    context
                        .data()
                        .visit_public(context.core(), |name, value| {
                            received
                                .borrow_mut()
                                .insert(name.to_vec(), value.to_vec());
                        });
                    context
                        .core()
                        .with_registry_mut(|registry| {
                            registry
                                .client_mut(client)
                                .unwrap()
                                .flags
                                .insert(ClientFlags::FOCUSED);
                        });
                });

            // When
            server_client_fire_resized(&core, client, 80, 24);

            // Then
            let values = values.borrow();
            for (name, expected) in [
                (b"width".as_slice(), b"100".as_slice()),
                (b"height", b"30"),
                (b"old_width", b"80"),
                (b"old_height", b"24"),
            ] {
                assert_eq!(
                    values
                        .get(name)
                        .map(Vec::as_slice),
                    Some(expected),
                    "resize field {name:?}"
                );
            }
            core.events()
                .remove_sink(sink);
            let client = core.with_registry_mut(|registry| {
                assert_eq!(registry.client_pins(client), Some(1), "payload retained a client pin");
                assert!(
                    registry
                        .client(client)
                        .unwrap()
                        .flags
                        .contains(ClientFlags::FOCUSED)
                );
                assert!(registry.detach_client(client));
                assert_eq!(registry.unpin_client(client), Ok(0));
                registry
                    .remove_client(client)
                    .unwrap()
            });
            drop(client);
        }
    }
}
