//! Synchronous execution of event recipients in their registration order (tmux `events.c`).

use super::ServerBorrow;
use crate::events::{Notification, SinkKind};
use crate::platform::log::{LogBytes, log_get_level};

/// Publishes one notification at its origin; each sink finishes before the next is selected.
pub fn fire(server: ServerBorrow<'_>, mut notification: Notification) {
    // Step 1: prepare and log the payload before sampling the dispatch generation.
    notification.prepare();
    let name = notification.name();
    if log_get_level() != 0 {
        let values = notification
            .data()
            .log_bytes(
                server
                    .control()
                    .events(),
            );
        crate::log_debug!(
            "events_fire: {}: {}",
            LogBytes::new(name),
            LogBytes::new(crate::platform::bytes::c_string_bytes(&values)),
        );
    }

    // Step 2: execute one owned recipient at a time, never holding the registry borrow.
    let events = crate::events::Events::new(
        server
            .ui()
            .events()
            .dispatch(),
    );
    let mut dispatch = events.begin();
    while let Some(kind) = events.next(&mut dispatch, name) {
        match kind {
            SinkKind::Control => crate::control::control_notification(server.control(), &notification),
            SinkKind::HookEvent => {
                if let Some(invocation) = crate::events::hooks::hooks_event(
                    server
                        .control()
                        .events(),
                    &notification,
                ) {
                    super::hook_invocations::execute(server, invocation);
                }
            }
            SinkKind::HookMonitor(key) => {
                if let Some(invocation) = crate::events::hooks::hooks_monitor_hook(
                    server
                        .control()
                        .events(),
                    &notification,
                    key,
                ) {
                    super::hook_invocations::execute(server, invocation);
                }
            }
            SinkKind::WaitFor(item) => super::wait_events::handle(server, &notification, item),
            SinkKind::Probe(probe) => crate::events::probe::run(server, &notification, probe),
        }
    }

    // Step 3: release outermost deferred sinks before the notification leaves this call.
    events.finish();
}
