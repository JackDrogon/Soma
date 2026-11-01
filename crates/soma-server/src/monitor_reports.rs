use soma_control::control_subscriptions;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_events::hooks::hook_monitor_state::hooks_monitor_notification;
use soma_events::monitor::monitor_ref::MonitorRef;
use soma_events::monitor::monitor_set::MonitorRecipient;

use super::server_borrow::ServerBorrow;
use crate::event_dispatch;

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
                control_subscriptions::control_sub_change(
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
                    event_dispatch::fire(server, notification);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod control_subscriptions {
        use std::time::Duration;

        use bstr::BString;
        use soma_control::control_clients::ControlClients;
        use soma_control::control_guard::ControlGuard;
        use soma_events::monitor::subscription::{MonitorSubscription, MonitorTargetKind};
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::model_key::{ClientKey, SessionKey};
        use tokio::time::Instant;

        use crate::server_borrow::ServerBorrow;
        use crate::{monitor_reports, test_fixtures as S};

        fn subscribing_client(fixture: &S::ServerFixture) -> ClientKey {
            fixture.control_client(b"control-subs", ClientFlags::CONTROL, None)
        }

        fn subscription_session(server: ServerBorrow<'_>, client: ClientKey) -> SessionKey {
            S::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let session = S::session(server, b"subscription-session");
            server
                .clients()
                .with_registry_and_clients_mut(|models, clients| {
                    let record = clients
                        .client_mut(client)
                        .unwrap();
                    record.set_session(models.session(session));
                });
            session
        }

        fn scan_subscriptions(server: ServerBorrow<'_>) {
            let deadlines = server
                .mux()
                .deadlines();
            let cutoff = deadlines
                .records()
                .borrow()
                .revision_cutoff();
            let due = deadlines
                .records()
                .borrow_mut()
                .pop_due(Instant::now() + Duration::from_secs(2), cutoff)
                .expect("subscription deadline");
            monitor_reports::handle_deadline(server, due);
        }

        /// Real monitor reports preserve raw bytes and unknown targets outside either command closing guard.
        #[test]
        fn monitor_changes_wait_for_the_guard_and_preserve_raw_unknown_fields() {
            use soma_runtime::runtime_startup;
            for closing in [ControlGuard::End, ControlGuard::Error] {
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = S::ServerFixture::new();
                let client = subscribing_client(&fixture);
                subscription_session(fixture.borrow(), client);
                let control = ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .context(client);
                for (name, value) in [(b"a\xff", b"first\xfe".as_slice()), (b"z\xff", b"last\x80".as_slice())] {
                    control.subscribe(MonitorSubscription {
                        name: BString::from(name.as_slice()),
                        format: BString::from(value),
                        r#type: MonitorTargetKind::MONITOR_SESSION,
                        id: -1,
                    });
                }

                control.write_guard(ControlGuard::Begin, 10, 2, true);
                scan_subscriptions(fixture.borrow());
                assert_eq!(fixture.control_replies(client), [b"%begin 10 2 1".to_vec()]);
                control.write_guard(closing, 10, 2, true);
                let end = match closing {
                    ControlGuard::End => b"%end 10 2 1".as_slice(),
                    ControlGuard::Error => b"%error 10 2 1".as_slice(),
                    ControlGuard::Begin => unreachable!(),
                };
                assert_eq!(
                    fixture.control_replies(client),
                    [
                        b"%begin 10 2 1".to_vec(),
                        end.to_vec(),
                        b"%subscription-changed a\xff $0 - - - : first\xfe".to_vec(),
                        b"%subscription-changed z\xff $0 - - - : last\x80".to_vec(),
                    ]
                );
                control.stop();
            }
        }
    }
}
