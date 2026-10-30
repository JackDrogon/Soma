use crate::client::{ClientView, redraw_resized_client, resume_client};
use crate::control::ControlClients;
use crate::events::{Notification, NotificationData};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::ClientKey;
use crate::mux::session::Sessions;
use crate::runtime::IoResources;
use crate::server::ServerBorrow;
use crate::server::client_terminal;
use crate::server::window_resizes::WindowResizes;
use crate::server::{set_client_session, update_latest_client};

/// Captures the client target before reading public notification fields, without retaining client borrows.
pub fn client_notification(server: ServerBorrow<'_>, key: ClientKey) -> Box<NotificationData> {
    let target = ClientView::new(server.clients(), key).notification_target();
    NotificationData::for_client(
        server
            .control()
            .events(),
        key,
        target,
    )
}

/// Samples old geometry before latest-client effects, TTY resize, recalculation and synchronous notice.
/// The connection dispatch has validated an empty payload; control clients intentionally do nothing.
pub fn resized(server: ServerBorrow<'_>, key: ClientKey, resources: &IoResources) {
    let client = ClientView::new(server.clients(), key);
    let (flags, old_width, old_height) = client.read(|client| {
        let size = client
            .tty()
            .size();
        (client.flags(), size.width, size.height)
    });
    if flags.contains(ClientFlags::CONTROL) {
        return;
    }
    update_latest_client(server, key);
    client_terminal::resize(server, key, resources);
    client_terminal::repeat_requests(server, key, false);
    WindowResizes::new(server).recalculate_all(false);
    if redraw_resized_client(&client) {
        fire_resized(server, key, old_width, old_height);
    }
}

/// Publishes old and new terminal sizes after releasing the client borrow.
/// Port of `server_client_fire_resized()`; the target is resolved before the new size is read.
fn fire_resized(server: ServerBorrow<'_>, key: ClientKey, old_width: u32, old_height: u32) {
    let client = ClientView::new(server.clients(), key);
    let mut event = client_notification(server, key);
    let size = client.read(|client| {
        client
            .tty()
            .size()
    });
    event.set_uint(b"width", size.width);
    event.set_uint(b"height", size.height);
    event.set_uint(b"old_width", old_width);
    event.set_uint(b"old_height", old_height);
    crate::server::event_dispatch::fire(server, Notification::ClientResized(event));
}

/// Detaches and recalculates before closing the TTY or acknowledging a non-TTY client.
/// Returns true when the caller must acknowledge the non-TTY client immediately.
pub fn exiting(server: ServerBorrow<'_>, key: ClientKey) -> bool {
    let client = ClientView::new(server.clients(), key);
    set_client_session(server, key, None);
    WindowResizes::new(server).recalculate_all(false);
    let terminal = client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::TERMINAL)
    });
    if terminal {
        client_terminal::close(server, key);
    }
    !terminal
}

/// Commits wakeup state before size recalculation and session activity propagation.
pub fn resumed(server: ServerBorrow<'_>, key: ClientKey) {
    let client = ClientView::new(server.clients(), key);
    let Some((session, now)) = resume_client(&client) else {
        return;
    };
    WindowResizes::new(server).recalculate_all(false);
    Sessions::new(server.mux()).update_activity(session, Some(now));
}

/// Port of `server_client_command_done()`: requests exit for an unattached
/// command client; otherwise enables control reads and sends terminal requests.
/// Runs after the command batch with its client still retained by the queue.
pub fn server_client_command_done(server: ServerBorrow<'_>, client_key: ClientKey) {
    // Step 1: finish the command client's attachment and exit decision.
    let flags = ClientView::new(server.clients(), client_key).update(|client| {
        if !client
            .flags()
            .contains(ClientFlags::ATTACHED)
        {
            client.apply_flags(ClientFlags::EXIT, ClientFlags::empty());
        }
        client.flags()
    });
    // Step 2: enable control reads before sending terminal requests for surviving clients.
    if !flags.contains(ClientFlags::EXIT) {
        if flags.contains(ClientFlags::CONTROL) {
            ControlClients::new(server.control())
                .context(client_key)
                .ready();
        }
        client_terminal::send_requests(server, client_key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Events;
    use crate::kernel::geometry::Size;
    use crate::server::test_support::ServerFixture;
    use crate::server::test_support::probe;

    /// Given a registered client, when a resize is published, then old and new sizes are retained
    /// and the subscriber can re-enter the registry without a live sender borrow.
    #[test]
    fn resize_payload_keeps_sizes_and_allows_subscriber_reentry() {
        use std::cell::RefCell;
        use std::collections::BTreeMap;
        use std::rc::Rc;

        // Given
        let fixture = ServerFixture::new();
        let server = fixture.borrow();
        let key = fixture
            .ui()
            .client(b"resized");
        let client = server
            .clients()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                let tty = client.tty_mut();
                tty.set_size(
                    Size {
                        width: 100,
                        height: 30,
                    },
                    tty.cell_pixels(),
                );
                key
            });
        let values = Rc::new(RefCell::new(BTreeMap::new()));
        let received = Rc::clone(&values);
        let sink = Events::new(
            server
                .events()
                .dispatch(),
        )
        .add_sink(
            b"client-resized",
            probe::sink(move |context| {
                let server = context.server();
                let clients = server.clients();
                assert_eq!(
                    context
                        .data()
                        .client_key(b"client"),
                    Some(client)
                );
                for field in context
                    .data()
                    .public_fields()
                {
                    received
                        .borrow_mut()
                        .insert(
                            field
                                .name()
                                .to_vec(),
                            field
                                .render(
                                    server
                                        .control()
                                        .events(),
                                )
                                .into_owned(),
                        );
                }
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .set_focused(true);
                });
            }),
        );

        // When
        fire_resized(server, client, 80, 24);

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
        Events::new(
            server
                .events()
                .dispatch(),
        )
        .remove_sink(sink);
        let client = server
            .clients()
            .with_clients_mut(|clients| {
                assert_eq!(clients.client_pins(client), Some(1), "payload retained a client pin");
                assert!(
                    clients
                        .client(client)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::FOCUSED)
                );
                assert!(clients.detach_client(client));
                assert_eq!(crate::client::test_support::client_registry::unpin_client(clients, client), Ok(0));
                clients
                    .remove_client(client)
                    .unwrap()
            });
        drop(client);
    }
}
