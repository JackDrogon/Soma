use super::*;

pub(super) fn server_client_fire_session_changed(
    core: &CoreState,
    client: ClientKey,
    old_session: Option<SessionKey>,
) {
    let mut event = ClientView::new(core, client).notification();
    if let Some(session) = event.session_key(b"session") {
        event.set_session_key(core, b"new_session", session);
    }
    if let Some(session) = old_session {
        event.set_session_key(core, b"old_session", session);
    }
    core.events()
        .fire(Notification::ClientSessionChanged(event));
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
            let core = crate::app::core::test_support::test_core();
            let key = test_support::register_test_client(&core, b"resized");
            let client = core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                tty.set_size(
                    crate::geometry::Size {
                        width: 100,
                        height: 30,
                    },
                    tty.cell_pixels(),
                );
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
                                .set_focused(true);
                        });
                });

            // When
            ClientView::new(&core, client).fire_resized(80, 24);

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
                        .flags()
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
