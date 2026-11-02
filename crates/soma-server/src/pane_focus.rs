//! Focus use cases from tmux's `window.c`, with reports and notices preceding the flag commit.

use soma_client::client_flags::ClientFlags;
use soma_client::client_registry::ClientRegistry;
use soma_events::payload::window_notifications::prepare_pane_focus;
use soma_id::model_key::{PaneKey, WindowKey};
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::pane::PaneClientFacts;
use soma_mux::window::panes::Panes;

use super::server_borrow::ServerBorrow;
use crate::event_dispatch;

/// Port of `window_update_focus()`: updates only the active pane after releasing the window lookup.
/// An absent window or active pane is a no-op.
pub(crate) fn update_window_focus(server: ServerBorrow<'_>, window: Option<WindowKey>) {
    // Step 1: sample only the active pane while the window is borrowed.
    let active = server
        .mux()
        .with_registry(|registry| {
            let window = registry.window_storage(window?)?;
            soma_log::log_debug!(
                "window_update_focus: @{}",
                window
                    .id()
                    .get()
            );
            window.active_key()
        });
    // Step 2: report and notify after releasing the window lookup.
    update_pane_focus(server, active);
}

/// Port of `window_pane_update_focus()`: reports focus before notifying, then commits FOCUSED.
/// Absent, missing or exited panes and unchanged focus have no effects. Hooks observe the old flag.
pub(crate) fn update_pane_focus(server: ServerBorrow<'_>, pane: Option<PaneKey>) {
    let mux = server.mux();
    let panes = Panes::new(mux);
    // Step 1: reject absent/exited panes before reading presentation and client facts.
    let Some(pane) = pane else { return };
    let Some(window) = panes.focus_window(pane) else {
        return;
    };
    let has_menu = server
        .ui()
        .with_window_ui(window, |ui| {
            ui.menu()
                .is_some()
        })
        .unwrap_or(false);
    let change = server
        .clients()
        .with_registry_and_clients(|models, clients| {
            let pane = models.pane(pane)?;
            let focused = pane.should_focus(models, has_menu, || pane_client_facts(clients));
            if pane
                .flags()
                .contains(PaneFlags::FOCUSED)
                == focused
            {
                soma_log::log_debug!(
                    "window_pane_update_focus: %{} focus unchanged",
                    pane.id()
                        .get()
                );
                return None;
            }
            soma_log::log_debug!(
                "window_pane_update_focus: %{} focus {}",
                pane.id()
                    .get(),
                if focused { "in" } else { "out" }
            );
            Some((
                focused,
                pane.window_key()
                    .expect("focus pane has a window"),
            ))
        });
    let Some((focused, window)) = change else { return };

    // Step 2: queue requested reports before reentrant notice delivery.
    panes.queue_focus_report(pane, focused);
    event_dispatch::fire(server, prepare_pane_focus(mux, pane, window, focused));

    // Step 3: hooks must see the old flag; commit only if the pane still exists.
    panes.commit_focus(pane, focused);
}

/// Lazily projects focus-rule inputs in accept order, inside the caller's joint model/client borrow.
fn pane_client_facts(clients: &ClientRegistry) -> impl Iterator<Item = PaneClientFacts> + '_ {
    clients
        .client_keys()
        .into_iter()
        .map(|key| {
            let client = clients
                .client(key)
                .expect("active client disappeared");
            PaneClientFacts {
                session: client.session_key(),
                focused: client
                    .flags()
                    .contains(ClientFlags::FOCUSED),
            }
        })
}

#[cfg(test)]
pub(super) mod tests {
    use soma_client::client_flags::ClientFlags;
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_id::model_key::{ClientKey, PaneKey, WindowKey};
    use soma_mux::window::flags::PaneFlags;

    use super::{update_pane_focus, update_window_focus};
    use crate::event_dispatch::SinkExecutor;
    use crate::server_borrow::ServerBorrow;
    use crate::{event_dispatch, layout_fix, pane_create, session_links, test_fixtures as S, window_lifecycle};

    fn observe_focus_report(server: ServerBorrow<'_>, notification: &Notification) {
        let old_flag = notification.name() == b"pane-focus-out";
        let pane = notification
            .data()
            .pane_key(b"pane")
            .unwrap();
        server
            .mux()
            .with_registry_and_pane_process(|registry, processes| {
                let focused = registry
                    .pane(pane)
                    .unwrap()
                    .flags()
                    .contains(PaneFlags::FOCUSED);
                let queued = processes
                    .streams()
                    .get(pane)
                    .unwrap()
                    .endpoint()
                    .unwrap()
                    .pending_write_bytes();
                assert_eq!(queued, if old_flag { 6 } else { 3 });
                assert_eq!(focused, old_flag);
            });
        S::record_tag(server, if old_flag { b"true" } else { b"false" });
    }

    mod focus {
        mod notifications {
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_mux::window::flags::PaneFlags;

            use crate::event_dispatch::SinkExecutor;
            use crate::server_borrow::ServerBorrow;
            use crate::{event_dispatch, test_fixtures as S};

            fn observe_old_focus(server: ServerBorrow<'_>, notification: &Notification) {
                let pane = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                let focused = server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .pane(pane)
                            .unwrap()
                            .flags()
                            .contains(PaneFlags::FOCUSED)
                    });
                S::record_tag(server, if focused { b"true" } else { b"false" });
            }

            /// Given a focused pane without a client, when focus changes, then sinks see the old flag before commit.
            #[test]
            fn sinks_see_the_old_flag_and_can_reenter_the_registry() {
                use crate::pane_focus;
                // Given
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    observe_old_focus,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                let fixture = S::ServerFixture::with_sinks(&SINKS);
                let server = fixture.borrow();
                let (_, pane) = S::window_with_pane(server);
                server
                    .mux()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(pane)
                            .unwrap()
                            .insert_flags(PaneFlags::FOCUSED);
                    });
                let sink = Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .add_sink(b"pane-focus-out", SinkKind::HookEvent);

                // When
                pane_focus::update_pane_focus(server, Some(pane));

                // Then
                assert_eq!(
                    S::tags(server),
                    [b"true".to_vec()],
                    "the sink must observe the pre-notification focus flag"
                );
                server
                    .mux()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert!(
                            !pane
                                .flags()
                                .contains(PaneFlags::FOCUSED)
                        );
                    });
                Events::new(
                    server
                        .events()
                        .dispatch(),
                )
                .remove_sink(sink);
            }

            /// Given an absent or exited pane, when focus is updated, then no notification or flag change occurs.
            #[test]
            fn absent_and_exited_panes_leave_focus_unchanged() {
                use crate::pane_focus;
                // Given
                let fixture = S::ServerFixture::new();
                let server = fixture.borrow();
                let (_, pane) = S::window_with_pane(server);
                server
                    .mux()
                    .with_registry_mut(|registry| {
                        registry
                            .pane_mut(pane)
                            .unwrap()
                            .insert_flags(PaneFlags::EXITED | PaneFlags::FOCUSED)
                    });

                // When
                pane_focus::update_window_focus(server, None);
                pane_focus::update_pane_focus(server, None);
                pane_focus::update_pane_focus(server, Some(pane));

                // Then
                server
                    .mux()
                    .with_registry(|registry| {
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::FOCUSED)
                        );
                    });
            }
        }
    }

    /// The focused, attached client setup used by the active-pane ordering witness.
    pub(crate) fn focused_client(fixture: &S::ServerFixture) -> (WindowKey, PaneKey, ClientKey) {
        let server = fixture.borrow();
        S::install_non_command_defaults(
            server
                .mux()
                .globals(),
        );
        let window = window_lifecycle::create_window(server, 81, 24, 0, 0);
        let pane = pane_create::add_pane(server, window, None, 0, Default::default());
        layout_fix::init(server, window, pane);
        let session = S::session(server, b"focus-witness");
        let link = session_links::attach(server, session, window, 0).unwrap();
        let client = fixture
            .ui()
            .client_with(b"focused", ClientFlags::FOCUSED, Some(session));
        server
            .mux()
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session.set_current_key(Some(link));
                session.note_attached_client();
                registry
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane));
            });
        (window, pane, client)
    }

    /// Focus reports precede notices; both notices see the old FOCUSED flag.
    #[test]
    fn focus_reports_are_queued_before_notices_and_flags_commit_afterwards() {
        use std::future::poll_fn;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::sync::Arc;
        use std::time::Duration;

        use soma_emulator::screen::screen::ScreenMode;
        use soma_runtime::io_resources::io_resources::IoResources;
        use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
        use soma_runtime::runtime_startup;
        use tokio::time;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_focus_report,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let (_, pane, client) = focused_client(&fixture);
        let server = fixture.borrow();
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mux = server.mux();
        mux.with_pane_process_mut(pane, |record| {
            record
                .io_mut()
                .install_endpoint(NativeEndpoint::create(stream.into(), false, true));
        })
        .unwrap();
        mux.screens()
            .with_pane_mut(pane, |screens| {
                screens
                    .base_mut()
                    .insert_mode(ScreenMode::FOCUS_EVENTS);
            })
            .unwrap();
        for event in [b"pane-focus-in".as_slice(), b"pane-focus-out"] {
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(event, SinkKind::HookEvent);
        }
        update_pane_focus(server, Some(pane));
        assert!(mux.with_registry(|registry| {
            registry
                .pane(pane)
                .unwrap()
                .flags()
                .contains(PaneFlags::FOCUSED)
        }));
        server
            .clients()
            .with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .apply_flags(ClientFlags::empty(), ClientFlags::FOCUSED)
            });
        update_pane_focus(server, Some(pane));
        assert!(!mux.with_registry(|registry| {
            registry
                .pane(pane)
                .unwrap()
                .flags()
                .contains(PaneFlags::FOCUSED)
        }));
        assert_eq!(S::tags(server), [b"false".to_vec(), b"true".to_vec()]);

        let streams = mux
            .streams()
            .streams();
        let mut io = streams
            .borrow_mut()
            .take(pane)
            .unwrap();
        let endpoint = io
            .endpoint_mut()
            .unwrap();
        runtime.block_on(async {
            let mut resources = IoResources::default();
            let ready = Arc::new(EndpointReadyQueue::default());
            endpoint.open(&mut resources, &ready);
            time::timeout(Duration::from_secs(1), async {
                while endpoint.pending_write_bytes() != 0 {
                    poll_fn(|context| ready.poll_ready(context)).await;
                    while let Some(source) = ready.pop() {
                        assert!(endpoint.is_source(source));
                        let _ = endpoint.service();
                    }
                }
            })
            .await
            .unwrap();
            NativeEndpoint::begin_close_set(&mut resources, &mut [endpoint]).unwrap();
        });
        let mut received = Vec::new();
        peer.read_to_end(&mut received)
            .unwrap();
        assert_eq!(received, b"\x1b[I\x1b[O");
    }

    #[test]
    fn absent_exited_and_unchanged_focus_do_nothing() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            S::record_notification,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let (window, pane, _) = focused_client(&fixture);
        let server = fixture.borrow();
        let mux = server.mux();
        update_pane_focus(server, Some(pane));
        for event in [b"pane-focus-in".as_slice(), b"pane-focus-out"] {
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(event, SinkKind::HookEvent);
        }
        update_window_focus(server, None);
        update_pane_focus(server, None);
        update_window_focus(server, Some(window));
        mux.with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .unwrap()
                .insert_flags(PaneFlags::EXITED);
            registry
                .window_mut(window)
                .unwrap()
                .set_active(None);
        });
        update_pane_focus(server, Some(pane));
        assert!(S::observations(server).is_empty());
        mux.with_registry(|registry| {
            assert!(
                registry
                    .pane(pane)
                    .unwrap()
                    .flags()
                    .contains(PaneFlags::FOCUSED)
            )
        });
    }
}
