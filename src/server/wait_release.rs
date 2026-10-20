use super::ServerBorrow;
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;
use crate::platform::log::LogBytes;
use crate::queue::WaitEventItem;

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
    crate::events::Events::new(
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
        crate::log_debug!("remove wait channel {}", LogBytes::new(&name));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::test_support::register_test_client;
    use crate::command::queue::cmdq_next;
    use crate::events::{Events, probe};
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn client_loss_resumes_its_waits_and_releases_only_its_event_sink() {
        crate::app::driver::run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let lost = register_test_client(core, b"lost");
            let live = register_test_client(core, b"live");
            let clients = core.client_borrow();
            let lost_item = clients
                .admission()
                .append(Some(lost), crate::command::test_support::waiting_command(core));
            let live_item = clients
                .admission()
                .append(Some(live), crate::command::test_support::waiting_command(core));
            let command = core.command_borrow();
            for client in [lost, live] {
                assert_eq!(cmdq_next(command, Some(client), &mut driver.io_context()), 0);
            }
            let calls = Rc::new(Cell::new(0));
            let server = core.server_borrow();
            for item in [lost_item, live_item] {
                let calls = Rc::clone(&calls);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"client-closed",
                    probe::sink(move |_| {
                        calls.set(calls.get() + 1);
                    }),
                );
                server
                    .wait()
                    .with_records_mut(|state| {
                        state.push_event_waiter(
                            item,
                            sink,
                            b"client-closed"
                                .as_slice()
                                .into(),
                            None,
                            false,
                        );
                        state.wait(b"channel", item);
                    });
            }

            client_lost(server, lost);
            client_lost(server, lost);

            assert_eq!(
                clients
                    .queue()
                    .running(crate::queue::QueueOwner::Client(lost)),
                Some(lost_item)
            );
            assert_eq!(
                clients
                    .queue()
                    .running(crate::queue::QueueOwner::Client(live)),
                None
            );
            server
                .wait()
                .with_records_mut(|state| {
                    assert_eq!(
                        state
                            .event_waiters(b"client-closed")
                            .as_slice(),
                        [live_item]
                    );
                    assert_eq!(
                        state
                            .waiting_items(b"channel")
                            .as_slice(),
                        [live_item]
                    );
                });
            let target = crate::client::ClientView::new(clients, lost).notification_target();
            crate::server::event_dispatch::fire(
                server,
                crate::events::Notification::ClientClosed(crate::events::NotificationData::for_client(
                    core.events_borrow(),
                    lost,
                    target,
                )),
            );
            assert_eq!(calls.get(), 1, "lost event sink remained registered");
            assert_eq!(cmdq_next(command, Some(lost), &mut driver.io_context()), 0);
            flush(server);
            assert_eq!(cmdq_next(command, Some(live), &mut driver.io_context()), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
