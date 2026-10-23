use super::ServerBorrow;
use crate::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::events::hooks::hooks_monitor_notification;
use crate::events::monitor::{MonitorRecipient, MonitorRef};

/// Ports `monitor_timer()`'s delivery: process each change before resuming its scan.
/// Other owners/kinds are ignored; a removed monitor is inert and a live one rearms first.
pub fn handle_deadline(server: ServerBorrow<'_>, due: DueDeadline) {
    let clients = server.clients();
    // Step 1: admit the monitor deadline and sample one server-turn timestamp for this scan.
    let DeadlineOwner::Monitor(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::MonitorSubscriptions {
        return;
    }
    let now = clients
        .clock()
        .now();

    // Step 2: deliver at the report point, before later subscriptions or targets are rechecked.
    for change in MonitorRef::new(
        server
            .control()
            .monitors(),
        key,
    )
    .reports(now)
    {
        match change.recipient() {
            MonitorRecipient::Control => {
                crate::control::control_sub_change(
                    server
                        .mux()
                        .mux(),
                    clients.clients(),
                    server
                        .control()
                        .store(),
                    &change,
                );
            }
            MonitorRecipient::HookMonitor(key) => {
                if let Some(notification) = hooks_monitor_notification(
                    server
                        .control()
                        .events(),
                    &change,
                    key,
                ) {
                    crate::server::event_dispatch::fire(server, notification);
                }
            }
        }
    }
}
