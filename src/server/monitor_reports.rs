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

#[cfg(test)]
mod tests {
    mod control_subscriptions {
        use crate::control::test_support as C;
        use crate::control::{ControlClients, ControlGuard, ControlState};
        use crate::events::monitor::{MonitorSubscription, MonitorTargetKind, monitor_create_client};
        use crate::kernel::model_key::{ClientKey, SessionKey};
        use crate::mux::test_support::register_session;
        use crate::server::ServerBorrow;
        use crate::server::test_support as S;
        use crate::server::test_support::control::replies;
        use bstr::BString;
        use std::time::Duration;
        use tokio::time::Instant;

        fn subscribing_client(fixture: &S::ServerFixture) -> ClientKey {
            let key = fixture
                .ui()
                .client(b"control-subs");
            let server = fixture.borrow();
            let store = server
                .control()
                .store();
            C::control_store::install(store, key, ControlState::default());
            let monitor = monitor_create_client(
                server
                    .events()
                    .monitors()
                    .monitors(),
                server
                    .mux()
                    .deadlines(),
                key,
            );
            C::control_state::install_monitor(
                &mut store
                    .state_mut(key)
                    .expect("subscription test client lost its control state"),
                monitor,
            );
            key
        }

        fn subscription_session(server: ServerBorrow<'_>, client: ClientKey) -> SessionKey {
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let session = register_session(server.mux(), 42, b"subscription-session", 0);
            server
                .clients()
                .with_registry_and_clients_mut(|models, clients| {
                    assert_eq!(models.index_session(session), None);
                    let record = clients
                        .client_mut(client)
                        .unwrap();
                    record.set_session(models.session(session));
                    let store = server
                        .control()
                        .store();
                    C::control_state::block_output(
                        &mut store
                            .state_mut(client)
                            .unwrap(),
                    );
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
            crate::server::monitor_reports::handle_deadline(server, due);
        }

        /// Real monitor reports preserve raw bytes and unknown targets outside either command closing guard.
        #[test]
        fn monitor_changes_wait_for_the_guard_and_preserve_raw_unknown_fields() {
            for closing in [ControlGuard::End, ControlGuard::Error] {
                let runtime = crate::runtime::build_current_thread().unwrap();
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
                assert_eq!(replies(fixture.borrow(), client), [b"%begin 10 2 1".to_vec()]);
                control.write_guard(closing, 10, 2, true);
                let end = match closing {
                    ControlGuard::End => b"%end 10 2 1".as_slice(),
                    ControlGuard::Error => b"%error 10 2 1".as_slice(),
                    ControlGuard::Begin => unreachable!(),
                };
                assert_eq!(
                    replies(fixture.borrow(), client),
                    [
                        b"%begin 10 2 1".to_vec(),
                        end.to_vec(),
                        b"%subscription-changed a\xff $42 - - - : first\xfe".to_vec(),
                        b"%subscription-changed z\xff $42 - - - : last\x80".to_vec(),
                    ]
                );
                control.stop();
            }
        }
    }
}
