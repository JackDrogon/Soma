use crate::client::{Client, ClientView};
use crate::config::options::OptionOwner;
use crate::events::{Notification, NotificationData};
use crate::kernel::model_key::{ClientKey, SessionKey, WindowKey};
use crate::kernel::option_choices::WindowSizePolicy;
use crate::mux::session::Sessions;
use crate::mux::window::Windows;
use crate::server::ServerBorrow;
use crate::server::terminal_viewport;
use crate::server::window_resizes::WindowResizes;
use crate::server::{ServerActions, ServerSocket};
use crate::ui::status::view::StatusView;

/// Commits attachment, then refreshes focus, sizing, alerts and notifications in tmux order.
/// Ports `server_client_set_session()`: the client and new session/current winlink must be registered.
/// Detachment clears history without destroying shared windows; unattached/socket checks run last.
pub fn set_client_session(server: ServerBorrow<'_>, key: ClientKey, session: Option<SessionKey>) {
    change_session(server, key, session, |_| {});
}

/// The attachment sequence; `record` names each completed step (production ignores it, tests keep the order).
fn change_session(
    server: ServerBorrow<'_>,
    key: ClientKey,
    session: Option<SessionKey>,
    mut record: impl FnMut(&'static str),
) {
    let mux = server.mux();
    let clients = server.clients();
    macro_rules! step {
        ($name:literal $(, $effect:expr)?) => {{
            $($effect;)?
            record($name);
        }};
    }
    let (previous, previous_window) = commit_attachment(server, key, session);
    step!("attachment");
    if previous_window.is_some() {
        step!("old-focus", crate::server::pane_focus::update_window_focus(server, previous_window));
    }
    if let Some(session) = session {
        let window = mark_latest_client(server, key, session);
        step!("latest");
        step!("resize", WindowResizes::new(server).recalculate_all(false));
        step!("focus", crate::server::pane_focus::update_window_focus(server, Some(window)));
        step!("activity", Sessions::new(mux).update_activity(session, None));
        step!("theme", Sessions::new(mux).theme_changed(session));
        mux.with_registry_mut(|registry| {
            let attached = registry
                .session_mut(session)
                .expect("attached session disappeared");
            step!("attached-time", attached.set_attached_time());
            let link = attached
                .current_key()
                .expect("attached session has no current window");
            step!(
                "clear-alerts",
                registry
                    .winlink_mut(link)
                    .expect("current link disappeared")
                    .clear_alerts()
            );
        });
        step!("alerts-check", crate::server::alerts::check_session(server, session));
        step!("viewport", terminal_viewport::update_client(server, key));
        step!("status-timer", StatusView::new(server.ui()).start_timer(key));
        step!("session-changed", server_client_fire_session_changed(server, key, previous));
        // Notification subscribers may replace the scene; do not sample it before firing.
        let client = ClientView::new(clients, key);
        let same_window = server
            .ui()
            .with_client_view(key, |view| {
                view.redraw_scene()
                    .is_some_and(|scene| scene.has_window(window))
            })
            .expect("attached client view is registered");
        step!("redraw-scene");
        if previous != Some(session) || !same_window {
            step!("redraw", client.update(Client::request_redraw));
        }
    }
    step!("unattached", ServerActions::new(server).check_unattached());
    step!("socket", ServerSocket::new(server.state(), mux.mux(), server.socket_path()).update());
}

/// Publishes the client's committed session transition at the attachment use case's original point.
/// The client and any supplied old session remain registered while payload pins are acquired.
fn server_client_fire_session_changed(
    server: ServerBorrow<'_>,
    client: ClientKey,
    old_session: Option<SessionKey>,
) {
    let mux = server.mux();
    let target = ClientView::new(server.clients(), client).notification_target();
    let mut event = NotificationData::for_client(
        server
            .control()
            .events(),
        client,
        target,
    );
    if let Some(session) = event.session_key(b"session") {
        event.set_session_key(mux, b"new_session", session);
    }
    if let Some(session) = old_session {
        event.set_session_key(mux, b"old_session", session);
    }
    crate::server::event_dispatch::fire(server, Notification::ClientSessionChanged(event));
}

/// Captures the old focus target while committing client-owned attachment fields under the same borrow.
fn commit_attachment(
    server: ServerBorrow<'_>,
    key: ClientKey,
    session: Option<SessionKey>,
) -> (Option<SessionKey>, Option<WindowKey>) {
    server
        .clients()
        .with_registry_and_clients_mut(|models, clients| {
            let previous = clients
                .client_session(models, key)
                .and_then(|session| session.key());
            let previous_window = previous
                .and_then(|session| {
                    models
                        .session(session)?
                        .current_key()
                })
                .and_then(|link| {
                    models
                        .winlink(link)?
                        .window_key()
                });
            clients
                .client_mut(key)
                .expect("attached client disappeared")
                .commit_attachment(previous, session);
            (previous, previous_window)
        })
}

/// Selects the new focus target and publishes its latest client before any resize effects.
fn mark_latest_client(server: ServerBorrow<'_>, key: ClientKey, session: SessionKey) -> WindowKey {
    server
        .mux()
        .with_registry_mut(|registry| {
            let attached = registry
                .session(session)
                .expect("attached session disappeared");
            let link = attached
                .current_key()
                .expect("attached session has no current window");
            let current = registry
                .winlink(link)
                .expect("current link disappeared");
            let window = current
                .window_key()
                .expect("current link has no window");
            registry
                .window_mut(window)
                .expect("attached window disappeared")
                .set_latest_client(Some(key));
            window
        })
}

/// Port of `server_client_update_latest()`: commits a new latest client for
/// its current window, recalculates Latest-policy size, then publishes
/// ClientActive. Missing/currently latest clients are unchanged; callbacks
/// run only after the ownership commit leaves the registry borrow.
///
/// # Panics
/// Panics on conflicting registry borrows or a current window missing its registered key/owner.
pub fn update_latest_client(server: ServerBorrow<'_>, key: ClientKey) {
    let clients = server.clients();
    // Step 1: commit the new latest client, unless it is missing or already latest.
    let window = clients.with_registry_and_clients_mut(|models, clients| {
        let window = clients
            .client_current_window(models, key)?
            .key()
            .expect("current window key");
        let owner = models
            .window_mut(window)
            .expect("current window is live");
        if owner.latest_client() == Some(key) {
            return None;
        }
        owner.set_latest_client(Some(key));
        Some(window)
    });
    let Some(window) = window else { return };
    // Step 2: a latest-policy window follows its new latest client before observers run.
    let policy = WindowSizePolicy::from(
        server
            .formats()
            .options(OptionOwner::Window(window))
            .number(b"window-size"),
    );
    if policy == WindowSizePolicy::Latest {
        WindowResizes::new(server).recalculate(window, false);
    }
    // Step 3: observers see the committed latest client and its requested size.
    let target = ClientView::new(clients, key).notification_target();
    crate::server::event_dispatch::fire(
        server,
        Notification::ClientActive(NotificationData::for_client(
            server
                .control()
                .events(),
            key,
            target,
        )),
    );
}

/// Port of `server_client_attached_lost()`: replaces lost latest-client
/// selections with the most recently active remaining client viewing each
/// affected window. Latest-policy resizing/events run after candidate lookup;
/// windows without a replacement keep their existing selection here.
///
/// # Panics
/// Panics on conflicting registry borrows or if an enumerated active client is not registered.
pub(crate) fn replace_lost_latest_client(server: ServerBorrow<'_>, lost: ClientKey) {
    let clients = server.clients();
    crate::log_debug!("lost attached client {:?}", lost);
    for window_key in Windows::new(server.mux()).keys() {
        let newest = clients.with_registry_and_clients(|models, clients| {
            let window = models.window(window_key)?;
            if window.latest_client() != Some(lost) {
                return None;
            }
            let mut newest = None;
            for key in clients.client_keys() {
                if key == lost {
                    continue;
                }
                let Some(current) = clients.client_current_window(models, key) else {
                    continue;
                };
                if current.key() != Some(window_key) {
                    continue;
                }
                let candidate = clients
                    .client(key)
                    .expect("active candidate");
                let activity = candidate.activity_time();
                if newest.is_none_or(|(_, time)| activity > time) {
                    newest = Some((key, activity));
                }
            }
            newest.map(|(key, _)| key)
        });
        if let Some(key) = newest {
            update_latest_client(server, key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Events;
    use crate::kernel::client_flags::ClientFlags;
    use crate::server::test_support::{self as S, probe};
    use crate::ui::redraw::ScreenRedraw;

    fn populated_session(server: ServerBorrow<'_>, name: &[u8]) -> (SessionKey, WindowKey) {
        let session = S::session(server, name);
        let (window, _, _) = S::split_window(server, 80, 24);
        server
            .ui()
            .windows()
            .register(window);
        let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
        server
            .mux()
            .with_registry_mut(|models| {
                models
                    .session_mut(session)
                    .unwrap()
                    .set_current_key(Some(link))
            });
        (session, window)
    }

    /// Attachment effects follow the fixed server-client sequence; detachment skips the attach tail.
    #[test]
    fn attachment_and_detachment_keep_effect_order() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let server = fixture.borrow();
        crate::config::test_support::install_non_command_defaults(
            server
                .mux()
                .globals(),
        );
        let (old, _) = populated_session(server, b"old");
        let (new, window) = populated_session(server, b"new");
        let key = fixture
            .ui()
            .client_with(b"attachment", ClientFlags::empty(), Some(old));
        let view = ClientView::new(server.clients(), key);
        let mut steps = Vec::new();

        change_session(server, key, Some(new), |step| steps.push(step));
        view.read(|client| {
            assert_eq!(client.session_key(), Some(new));
            assert_eq!(client.last_session_key(), Some(old));
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::FOCUSED)
            );
        });
        assert_eq!(
            server
                .mux()
                .with_registry(|models| models
                    .window(window)
                    .unwrap()
                    .latest_client()),
            Some(key)
        );

        assert_eq!(
            steps,
            [
                "attachment",
                "old-focus",
                "latest",
                "resize",
                "focus",
                "activity",
                "theme",
                "attached-time",
                "clear-alerts",
                "alerts-check",
                "viewport",
                "status-timer",
                "session-changed",
                "redraw-scene",
                "redraw",
                "unattached",
                "socket"
            ]
        );
        steps.clear();
        change_session(server, key, None, |step| steps.push(step));
        assert_eq!(steps, ["attachment", "old-focus", "unattached", "socket"]);
        assert_eq!(view.read(Client::session_key), None);
        assert_eq!(view.read(Client::last_session_key), None);
    }

    /// C server-client.c:356–365 reads the redraw scene after the session-change notification.
    #[test]
    fn same_session_redraw_reads_the_scene_after_notification() {
        use crate::server::test_support::PaneFixture;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = PaneFixture::new(1);
        let server = fixture
            .fixture()
            .borrow();
        let key = server
            .clients()
            .with_clients(|clients| clients.client_keys()[0]);
        let view = ClientView::new(server.clients(), key);
        let session = view
            .read(Client::session_key)
            .unwrap();
        let window = server
            .mux()
            .with_registry(|models| {
                let pane = models
                    .pane(fixture.pane())
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
        view.update(Client::request_redraw);
        ScreenRedraw::new(server.ui()).screen(key);
        assert!(
            server
                .ui()
                .with_client_view(key, |client| {
                    client
                        .redraw_scene()
                        .is_some_and(|scene| scene.has_window(window))
                })
                .unwrap()
        );
        view.update(|client| client.apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW));
        let mut steps = Vec::new();
        change_session(server, key, Some(session), |step| steps.push(step));
        assert!(!steps.contains(&"redraw"));
        assert!(
            !view
                .read(Client::flags)
                .contains(ClientFlags::REDRAW_WINDOW)
        );

        let sink = Events::new(
            server
                .events()
                .dispatch(),
        )
        .add_sink(
            b"client-session-changed",
            probe::sink(move |context| {
                let server = context.server();
                let view = ClientView::new(server.clients(), key);
                assert_eq!(view.read(Client::session_key), Some(session));
                drop(
                    server
                        .ui()
                        .with_client_view_mut(key, |view| view.take_redraw_scene()),
                );
                view.update(|client| {
                    client.apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                });
            }),
        );
        steps.clear();
        change_session(server, key, Some(session), |step| steps.push(step));
        assert_eq!(
            &steps[steps.len() - 5..],
            ["session-changed", "redraw-scene", "redraw", "unattached", "socket"]
        );
        assert!(
            view.read(Client::flags)
                .contains(ClientFlags::REDRAW_WINDOW)
        );
        Events::new(
            server
                .events()
                .dispatch(),
        )
        .remove_sink(sink);
    }

    mod latest {
        use super::*;
        use crate::kernel::geometry::Size;
        use jiff::Timestamp;
        use std::cell::RefCell;
        use std::rc::Rc;

        fn sized_client(fixture: &S::ServerFixture, name: &[u8], session: SessionKey, width: u32) -> ClientKey {
            let key = fixture
                .ui()
                .client_with(name, ClientFlags::empty(), Some(session));
            ClientView::new(
                fixture
                    .borrow()
                    .clients(),
                key,
            )
            .update(|client| {
                client
                    .tty_mut()
                    .set_size(
                        Size {
                            width,
                            height: 30,
                        },
                        Size::default(),
                    )
            });
            key
        }

        fn set_latest(server: ServerBorrow<'_>, window: WindowKey, client: ClientKey) {
            server
                .mux()
                .with_registry_mut(|models| {
                    models
                        .window_mut(window)
                        .unwrap()
                        .set_latest_client(Some(client))
                });
        }

        fn latest(server: ServerBorrow<'_>, window: WindowKey) -> Option<ClientKey> {
            server
                .mux()
                .with_registry(|models| {
                    models
                        .window(window)
                        .unwrap()
                        .latest_client()
                })
        }

        fn touch(server: ServerBorrow<'_>, client: ClientKey, second: i64) {
            let time = Timestamp::from_second(second).unwrap();
            ClientView::new(server.clients(), client)
                .update(|client| crate::client::test_support::client::touch_activity(client, time));
        }

        /// C server-client.c:1263-1279 resizes a latest-policy window before client-active fires once.
        #[test]
        fn latest_resizes_before_client_active_and_skips_the_current_latest() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let (session, window) = populated_session(server, b"latest");
            server
                .mux()
                .with_registry_mut(|models| {
                    models
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_number(b"window-size", WindowSizePolicy::Latest as i64);
                });
            let previous = sized_client(&fixture, b"previous", session, 100);
            let next = sized_client(&fixture, b"next", session, 120);
            set_latest(server, window, previous);
            let observed = Rc::new(RefCell::new(Vec::new()));
            let recorded = Rc::clone(&observed);
            let sink = Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"client-active",
                probe::sink(move |context| {
                    let mux = context
                        .server()
                        .mux();
                    let pending = mux.with_registry(|models| {
                        models
                            .window(window)
                            .unwrap()
                            .pending_resize()
                    });
                    let client = context
                        .data()
                        .client_key(b"client");
                    recorded
                        .borrow_mut()
                        .push((client, pending.map(|(size, _)| size.width)));
                }),
            );

            update_latest_client(server, next);
            update_latest_client(server, next);

            assert_eq!(latest(server, window), Some(next));
            assert_eq!(*observed.borrow(), [(Some(next), Some(120))]);
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .remove_sink(sink);
        }

        /// C server-client.c:245-274 replaces only the lost latest client, by most recent activity.
        #[test]
        fn lost_latest_is_replaced_by_the_most_recent_viewer_only() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let (shared, shared_window) = populated_session(server, b"shared");
            let (_, abandoned_window) = populated_session(server, b"abandoned");
            let (other, other_window) = populated_session(server, b"other");
            let lost = sized_client(&fixture, b"lost", shared, 80);
            let older = sized_client(&fixture, b"older", shared, 80);
            let newer = sized_client(&fixture, b"newer", shared, 80);
            let bystander = sized_client(&fixture, b"bystander", other, 80);
            for (client, second) in [(older, 10), (newer, 20), (lost, 30), (bystander, 40)] {
                touch(server, client, second);
            }
            set_latest(server, shared_window, lost);
            set_latest(server, abandoned_window, lost);
            set_latest(server, other_window, bystander);

            replace_lost_latest_client(server, lost);

            assert_eq!(latest(server, shared_window), Some(newer));
            assert_eq!(latest(server, abandoned_window), Some(lost));
            assert_eq!(latest(server, other_window), Some(bystander));
        }
    }
}
