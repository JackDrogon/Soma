use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::QueueItemId;
use soma_platform::log::log_bytes::LogBytes;
use soma_queue::wait_for_state::WaitEventItem;

use super::server_borrow::ServerBorrow;

/// Removes an event waiter before resuming its queue and unregistering its sink.
pub fn wake_event_waiter(server: ServerBorrow<'_>, item: QueueItemId) {
    let wait = server.wait();
    let waiter = wait
        .records()
        .borrow_mut()
        .take_event_waiter(item);
    let Some(waiter) = waiter else {
        return;
    };
    release_event_waiter(server, waiter);
}

/// Continues a detached event wait before sink cleanup can re-enter wait state.
pub(crate) fn release_event_waiter(server: ServerBorrow<'_>, waiter: WaitEventItem) {
    let (item, sink) = waiter.into_release();
    server
        .clients()
        .queue()
        .continue_item(item);
    soma_events::events::Events::new(
        server
            .ui()
            .events()
            .dispatch(),
    )
    .remove_sink(sink);
}

/// Resumes event waiters, then channel waiters and lockers, and removes their registrations.
pub fn flush(server: ServerBorrow<'_>) {
    let wait = server.wait();
    let store = server
        .clients()
        .queue();
    let event_items = wait
        .records()
        .borrow_mut()
        .take_event_waiters();
    for waiter in event_items {
        release_event_waiter(server, waiter);
    }
    let channels = wait
        .records()
        .borrow_mut()
        .take_channels();
    for (name, channel) in channels {
        for item in channel.into_waiting_items() {
            store.continue_item(item);
        }
        soma_platform::log_debug!("remove wait channel {}", LogBytes::new(&name));
    }
}

/// Releases only this client's waits, before loss notifications can fire their event sinks.
pub(crate) fn client_lost(server: ServerBorrow<'_>, client: ClientKey) {
    let store = server
        .clients()
        .queue();
    let matches = |item| store.with_item(item, |item| item.client()) == Some(client);
    let wait = server.wait();
    // Step 1: detach event registrations before their release can re-enter wait state.
    let events = wait
        .records()
        .borrow_mut()
        .take_matching_events(matches);
    for waiter in events {
        release_event_waiter(server, waiter);
    }
    // Step 2: sample channel waits only after every event sink has been released.
    let items = wait
        .records()
        .borrow_mut()
        .take_matching_channel_items(matches);
    for item in items {
        store.continue_item(item);
    }
}
