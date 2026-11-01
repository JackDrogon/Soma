//! Synchronous execution of event recipients in their registration order (tmux `events.c`).

use soma_control::control_clients;
use soma_events::event_registry::SinkKind;
use soma_events::hooks;
use soma_events::payload::notification::Notification;
use soma_kernel::model_key::HookMonitorKey;
use soma_kernel::queue_item::QueueItemId;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::log_get_level;
use soma_text::c_string;

use super::server_borrow::ServerBorrow;

/// What each kind of event recipient does when a notification reaches it. Events stores only the closed
/// recipient kind; the layer that can execute recipients supplies these bindings once, through `ServerBorrow`
/// (tmux's per-sink callback pointers in `events.c`). Tests inject their own table at the same point.
pub struct SinkExecutor {
    control: fn(ServerBorrow<'_>, &Notification),
    hook_event: fn(ServerBorrow<'_>, &Notification),
    hook_monitor: fn(ServerBorrow<'_>, &Notification, HookMonitorKey),
    wait_for: fn(ServerBorrow<'_>, &Notification, QueueItemId),
}

impl SinkExecutor {
    /// Binds the execution of each recipient kind.
    pub const fn new(
        control: fn(ServerBorrow<'_>, &Notification),
        hook_event: fn(ServerBorrow<'_>, &Notification),
        hook_monitor: fn(ServerBorrow<'_>, &Notification, HookMonitorKey),
        wait_for: fn(ServerBorrow<'_>, &Notification, QueueItemId),
    ) -> Self {
        Self {
            control,
            hook_event,
            hook_monitor,
            wait_for,
        }
    }

    fn run(&self, server: ServerBorrow<'_>, kind: SinkKind, notification: &Notification) {
        match kind {
            SinkKind::Control => (self.control)(server, notification),
            SinkKind::HookEvent => (self.hook_event)(server, notification),
            SinkKind::HookMonitor(key) => (self.hook_monitor)(server, notification, key),
            SinkKind::WaitFor(item) => (self.wait_for)(server, notification, item),
        }
    }
}

/// The server's recipients: control-mode output, hook insertion, hook monitors and wait-for waiters.
pub static SINKS: SinkExecutor = SinkExecutor::new(control, hook_event, hook_monitor, wait_for);

/// Forwards a notification to subscribed control-mode clients.
pub fn control(server: ServerBorrow<'_>, notification: &Notification) {
    control_clients::control_notification(server.control(), notification);
}

/// Inserts the hook commands the notification's hook event selects.
pub fn hook_event(server: ServerBorrow<'_>, notification: &Notification) {
    let events = server
        .control()
        .events();
    if let Some(invocation) = hooks::hooks::hooks_event(events, notification) {
        super::hook_invocations::execute(server, invocation);
    }
}

/// Inserts the commands of the hook monitor the notification belongs to.
pub fn hook_monitor(server: ServerBorrow<'_>, notification: &Notification, key: HookMonitorKey) {
    let events = server
        .control()
        .events();
    if let Some(invocation) = hooks::hook_monitor_state::hooks_monitor_hook(events, notification, key) {
        super::hook_invocations::execute(server, invocation);
    }
}

/// Runs one event waiter at its dispatch point.
pub fn wait_for(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
    super::wait_events::handle(server, notification, item);
}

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
        soma_platform::log_debug!(
            "events_fire: {}: {}",
            LogBytes::new(name),
            LogBytes::new(c_string::c_string_bytes(&values)),
        );
    }

    // Step 2: execute one owned recipient at a time, never holding the registry borrow.
    let events = soma_events::events::Events::new(
        server
            .ui()
            .events()
            .dispatch(),
    );
    let mut dispatch = events.begin();
    while let Some(kind) = events.next(&mut dispatch, name) {
        server
            .sinks()
            .run(server, kind, &notification);
    }

    // Step 3: release outermost deferred sinks before the notification leaves this call.
    events.finish();
}

#[cfg(test)]
pub(crate) mod tests {
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_events::payload::notification::Notification;
    use soma_events::payload::notification_data::NotificationData;
    use soma_kernel::queue_item::QueueItemId;

    use crate::event_dispatch::SinkExecutor;
    use crate::server_borrow::ServerBorrow;
    use crate::{event_dispatch, test_fixtures as S};

    fn record_recipient(server: ServerBorrow<'_>, _: &Notification, item: QueueItemId) {
        S::record_tag(server, &S::sink_tag(server, item));
    }

    /// Given a sink that removes itself and appends another, when two fires run,
    /// then dispatch keeps registration order and calls the late sink only on the second fire.
    #[test]
    fn self_removal_and_late_registration_keep_dispatch_order() {
        fn observe(server: ServerBorrow<'_>, notification: &Notification, item: QueueItemId) {
            let tag = S::sink_tag(server, item);
            S::record_tag(server, &tag);
            if tag != b"driver" {
                return;
            }
            let own = server
                .wait()
                .with_records_mut(|wait| {
                    wait.take_event_waiter(item)
                        .unwrap()
                        .into_release()
                        .1
                });
            Events::new(
                server
                    .events()
                    .dispatch(),
            )
            .remove_sink(own);
            S::add_tagged_sink(server, notification.name(), b"late");
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            observe,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let server = fixture.borrow();
        let events = Events::new(
            server
                .events()
                .dispatch(),
        );
        let (_, driver) = S::add_tagged_sink(server, b"keyed-event\0ignored", b"driver");
        let (_, last) = S::add_tagged_sink(server, b"keyed-event", b"last");

        fire(server, b"keyed-event");
        assert_eq!(S::tags(server), [b"driver".to_vec(), b"last".to_vec()]);
        fire(server, b"keyed-event");
        assert_eq!(S::tags(server), [b"driver".to_vec(), b"last".to_vec(), b"last".to_vec(), b"late".to_vec()]);
        events.remove_sink(driver);
        events.remove_sink(last);
        let late = server
            .wait()
            .with_records_mut(|wait| {
                let ids = wait.event_waiters(b"keyed-event");
                wait.take_event_waiter(ids[1])
                    .unwrap()
                    .into_release()
                    .1
            });
        events.remove_sink(late);
        let mut dispatch = events.begin();
        assert!(
            events
                .next(&mut dispatch, b"keyed-event")
                .is_none()
        );
        events.finish();
    }

    fn fire(server: ServerBorrow<'_>, name: &[u8]) {
        event_dispatch::fire(server, Notification::custom(name, NotificationData::new()));
    }

    mod registry_growth {
        /// Given many sinks, when storage grows and an old key is removed, then remaining callbacks stay ordered.
        #[test]
        fn sink_keys_survive_growth_and_removal() {
            use soma_events::events::Events;

            use super::{fire, record_recipient};
            use crate::event_dispatch::SinkExecutor;
            use crate::{event_dispatch, test_fixtures as S};

            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                event_dispatch::hook_event,
                event_dispatch::hook_monitor,
                record_recipient,
            );
            // Given
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let server = fixture.borrow();
            let events = Events::new(
                server
                    .events()
                    .dispatch(),
            );
            let (_, first) = S::add_tagged_sink(server, b"growth-\xff\0ignored", b"removed");
            for index in 0..128 {
                S::add_tagged_sink(
                    server,
                    b"growth-\xff",
                    index
                        .to_string()
                        .as_bytes(),
                );
            }

            // When
            events.remove_sink(first);
            fire(server, b"growth-\xff");

            // Then
            let expected: Vec<_> = (0..128)
                .map(|index| {
                    index
                        .to_string()
                        .into_bytes()
                })
                .collect();
            assert_eq!(S::tags(server), expected, "growth lost or reordered a registered callback");
        }
    }

    #[test]
    fn a_fire_calls_the_sinks_of_its_own_name_in_registration_order() {
        const OTHER: &str = "events-order-test-other";
        let event: &str = "events-order-test";

        fn check_root(server: ServerBorrow<'_>, _: &Notification) {
            assert_eq!(
                format!(
                    "{:?}",
                    server
                        .clients()
                        .root()
                )
                .as_bytes(),
                S::observer_value(server, b"@expected-root")
            );
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            check_root,
            event_dispatch::hook_monitor,
            record_recipient,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let server = fixture.borrow();
        S::set_observer_value(
            server,
            b"@expected-root",
            format!(
                "{:?}",
                server
                    .clients()
                    .root()
            )
            .as_bytes(),
        );
        let events = Events::new(
            server
                .events()
                .dispatch(),
        );

        // Registered out of alphabetical order so the result cannot be
        // read as a sorted one.
        let (_, second_sink) = S::add_tagged_sink(server, event.as_bytes(), b"second");
        let (_, first_sink) = S::add_tagged_sink(server, event.as_bytes(), b"first");
        let (_, other_sink) = S::add_tagged_sink(server, OTHER.as_bytes(), b"elsewhere");
        let root_sink = events.add_sink(event.as_bytes(), SinkKind::HookEvent);

        fire(server, event.as_bytes());
        let expected = [b"second".to_vec(), b"first".to_vec()];
        assert_eq!(S::tags(server), expected);

        // An event nobody registered for reaches nobody, and neither does
        // one whose name only shares a prefix.
        fire(server, b"events-order-test-unregistered");
        fire(server, b"events-order-tes");
        assert_eq!(S::tags(server), expected);

        events.remove_sink(second_sink);
        events.remove_sink(first_sink);
        events.remove_sink(other_sink);
        events.remove_sink(root_sink);
    }

    /// A sink name is bytes up to its first NUL, not text, so it keeps whatever
    /// the caller registered: no name, or one that is not UTF-8.
    #[test]
    fn a_sink_is_matched_by_the_exact_bytes_of_its_name() {
        const EMPTY: &str = "";
        const HIGH_BYTE: &[u8] = b"events-name-test-\xff";
        const OTHER_BYTE: &[u8] = b"events-name-test-\xfe";

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            event_dispatch::hook_event,
            event_dispatch::hook_monitor,
            record_recipient,
        );
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let server = fixture.borrow();
        let events = Events::new(
            server
                .events()
                .dispatch(),
        );
        let (_, high_sink) = S::add_tagged_sink(server, HIGH_BYTE, b"high");
        let (_, empty_sink) = S::add_tagged_sink(server, EMPTY.as_bytes(), b"empty");

        fire(server, HIGH_BYTE);
        fire(server, EMPTY.as_bytes());
        let expected = [b"high".to_vec(), b"empty".to_vec()];
        assert_eq!(S::tags(server), expected);

        // The same name with a different final byte is a different event.
        fire(server, OTHER_BYTE);
        assert_eq!(S::tags(server), expected);

        events.remove_sink(high_sink);
        events.remove_sink(empty_sink);
    }

    /// An event fired from inside a sink is a fire of its own: it takes its own
    /// snapshot, so it does call the sinks registered since the outer fire
    /// started.
    #[test]
    fn a_nested_fire_calls_the_sinks_registered_since_the_outer_one_started() {
        const OUTER: &str = "events-nested-test-outer";
        const INNER: &str = "events-nested-test-inner";

        fn nested(server: ServerBorrow<'_>, _: &Notification) {
            S::record_tag(server, b"outer");
            S::add_tagged_sink(server, INNER.as_bytes(), b"late");
            fire(server, INNER.as_bytes());
        }
        static SINKS: SinkExecutor =
            SinkExecutor::new(event_dispatch::control, nested, event_dispatch::hook_monitor, record_recipient);
        let fixture = S::ServerFixture::with_sinks(&SINKS);
        let server = fixture.borrow();
        let events = Events::new(
            server
                .events()
                .dispatch(),
        );
        let (_, early_sink) = S::add_tagged_sink(server, INNER.as_bytes(), b"early");
        let outer_sink = events.add_sink(OUTER.as_bytes(), SinkKind::HookEvent);

        fire(server, OUTER.as_bytes());
        assert_eq!(S::tags(server), [b"outer".to_vec(), b"early".to_vec(), b"late".to_vec()]);

        let late = server
            .wait()
            .with_records_mut(|wait| {
                let ids = wait.event_waiters(INNER.as_bytes());
                wait.take_event_waiter(ids[1])
                    .unwrap()
                    .into_release()
                    .1
            });
        events.remove_sink(late);
        events.remove_sink(early_sink);
        events.remove_sink(outer_sink);
    }

    mod hooks_event {
        //! What it means for a name to be a hook event, now that the registry is the
        //! only place that knows.
        //!
        //! tmux answered `hooks_is_event` from a list of its own and registered a sink
        //! beside it. There is one record now, so these check that the answers did not
        //! change: registering the same hook again is a no-op down to the allocation,
        //! an ordinary subscriber to the same name is not an answer about the name, and
        //! a hook registered while its own event is firing waits for the next fire the
        //! way any other late sink does.

        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;

        use crate::test_fixtures::ServerFixture;

        /// Somebody subscribing to a name says nothing about the name. The subscriber
        /// must not make it a hook event, must not stop it becoming one, and must keep
        /// the data it lent the registry when it goes away.
        #[test]
        fn an_ordinary_sink_neither_makes_nor_blocks_a_hook_event() {
            const NAME: &str = "hooks-event-test-ordinary";

            let fixture = ServerFixture::new();
            let events = Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            );
            let ordinary = events.add_sink(NAME.as_bytes(), SinkKind::Control);
            assert!(
                !events.is_hook_event(NAME.as_bytes()),
                "a subscriber to a name was read as the name being a hook",
            );

            events.add_hook(NAME.as_bytes());
            assert!(events.is_hook_event(NAME.as_bytes()));
            let mut dispatch = events.begin();
            assert!(matches!(events.next(&mut dispatch, NAME.as_bytes()), Some(SinkKind::Control)));
            assert!(matches!(events.next(&mut dispatch, NAME.as_bytes()), Some(SinkKind::HookEvent)));
            assert!(
                events
                    .next(&mut dispatch, NAME.as_bytes())
                    .is_none()
            );
            events.finish();

            events.remove_sink(ordinary);
            assert!(events.is_hook_event(NAME.as_bytes()), "removing a subscriber unmade the hook event");
        }
    }

    mod reentrancy {
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;

        use crate::event_dispatch::SinkExecutor;
        use crate::server_borrow::ServerBorrow;
        use crate::{event_dispatch, test_fixtures as S};

        /// Given two roots, when a byte-named event fires recursively, then only its owning sinks run.
        #[test]
        fn nested_byte_events_keep_their_explicit_root() {
            fn recurse(server: ServerBorrow<'_>, _: &Notification) {
                let nested = !S::tags(server).is_empty();
                S::record_tag(server, b"called");
                if !nested {
                    event_dispatch::fire(server, Notification::custom(b"root-\xff", NotificationData::new()));
                }
            }
            fn wrong_root(_: ServerBorrow<'_>, _: &Notification) {
                panic!("event crossed role roots");
            }
            static FIRST: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                recurse,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            static SECOND: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                wrong_root,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let first = S::ServerFixture::with_sinks(&FIRST);
            let second = S::ServerFixture::with_sinks(&SECOND);
            Events::new(
                first
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"root-\xff", SinkKind::HookEvent);
            Events::new(
                second
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"root-\xff", SinkKind::HookEvent);

            // When
            event_dispatch::fire(first.borrow(), Notification::custom(b"root-\xff", NotificationData::new()));

            // Then
            assert_eq!(S::tags(first.borrow()).len(), 2, "nested dispatch must use the same root");
            assert!(S::tags(second.borrow()).is_empty());
        }
    }

    /// Production payloads are built and fired at once, and `fire` drops them before returning.
    /// These pin what that gives every reader: the named objects outlive dispatch on their own,
    /// and dispatch leaves no reference count different from before.
    mod dispatch_witnesses {
        /// A fired payload is never the last owner: every count returns to its pre-fire value.
        #[test]
        fn fire_returns_every_reference_count_to_its_pre_fire_value() {
            use soma_client::client_view::ClientView;
            use soma_events::payload::notification::Notification;
            use soma_events::payload::notification_data::NotificationData;
            use soma_kernel::client_flags::ClientFlags;
            use soma_runtime::runtime_startup;

            use crate::{event_dispatch, pane_create, session_links, test_fixtures as S};

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let server = fixture.borrow();
            S::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let session = S::session(server, b"witness");
            let scenes = [S::window_with_pane(server), S::window_with_pane(server)];
            let links = scenes.map(|(window, _)| session_links::attach(server, session, window, -1).unwrap());
            // An attached session always has a current window; the client's notification target reads it.
            server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(links[0]));
                });
            let mut panes = Vec::new();
            for (window, first) in scenes {
                panes.push(first);
                for _ in 0..2 {
                    panes.push(pane_create::add_pane(server, window, Some(first), 0, Default::default()));
                }
            }
            let client = fixture
                .ui()
                .client_with(b"client", ClientFlags::empty(), Some(session));
            let counts = || {
                server
                    .mux()
                    .with_registry(|registry| {
                        let windows = scenes.map(|(window, _)| {
                            let usage = registry
                                .window_usage(window)
                                .unwrap();
                            (usage.links, usage.pins)
                        });
                        let client = server
                            .clients()
                            .with_clients(|clients| clients.client_pins(client))
                            .unwrap();
                        (windows, client)
                    })
            };
            let before = counts();

            for shape in 0..5 {
                let payload = match shape {
                    0 => NotificationData::for_client(
                        server.events(),
                        client,
                        ClientView::new(server.clients(), client).notification_target(),
                    ),
                    1 => NotificationData::for_session(server.mux(), session),
                    2 => NotificationData::for_window(server.mux(), scenes[1].0),
                    3 => NotificationData::for_pane_key(server.mux(), panes[4]),
                    _ => NotificationData::for_winlink_key(server.mux(), links[0]),
                };
                event_dispatch::fire(server, Notification::custom(b"witness", payload));
                assert_eq!(counts(), before);
            }
        }
    }

    mod cleanup {
        use soma_config::option_monitor::OptionMonitor;
        use soma_config::options::schema::OptionScope;
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::events_borrow;
        use soma_events::hooks::hook_monitor::HookMonitor;
        use soma_events::hooks::hook_monitor_state::release_hook_monitor;
        use soma_events::hooks::hooks::{HookMonitorSpec, Hooks};
        use soma_events::monitor::monitor_ref::MonitorRef;
        use soma_events::monitor::subscription::{MonitorNotifyFlags, MonitorTargetKind};
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;
        use soma_kernel::model_key::{HookMonitorKey, MonitorKey};
        use soma_kernel::target::ResolvedTarget;
        use soma_runtime::runtime_startup::build_current_thread;

        use crate::event_dispatch::SinkExecutor;
        use crate::server_borrow::ServerBorrow;
        use crate::{event_dispatch, test_fixtures as S};

        /// A global hook monitor with a live subscription and event sink.
        fn add_monitor(events: events_borrow::EventsBorrow<'_>) -> HookMonitorKey {
            Hooks::new(events).add_monitor(
                HookMonitorSpec {
                    name: b"@cleanup",
                    kind: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                    format: b"value",
                    flags: MonitorNotifyFlags::empty(),
                },
                ResolvedTarget::ZEROED,
                None,
                OptionScope::SESSION,
                true,
            );
            let globals = events
                .mux()
                .globals();
            let options = globals
                .global_session_options()
                .borrow();
            let entry = options
                .get_only(b"@cleanup")
                .unwrap();
            entry
                .monitor()
                .unwrap()
                .key()
        }

        fn set_key(events: events_borrow::EventsBorrow<'_>, registration: HookMonitorKey) -> MonitorKey {
            HookMonitor::new(events.hook_monitors(), &OptionMonitor::new(registration))
                .unwrap()
                .key()
                .unwrap()
        }

        fn assert_released(
            events: events_borrow::EventsBorrow<'_>,
            registration: HookMonitorKey,
            key: MonitorKey,
        ) {
            assert!(HookMonitor::new(events.hook_monitors(), &OptionMonitor::new(registration)).is_none());
            // A removed set cannot accept a new subscription or arm its deadline.
            MonitorRef::new(events.monitors(), key).subscribe(
                b"released",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                MonitorNotifyFlags::empty(),
            );
            let deadlines = events
                .mux()
                .deadlines()
                .records();
            assert!(
                !deadlines
                    .borrow()
                    .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            );
        }

        #[test]
        fn dispatch_can_reentrantly_replace_and_remove_its_monitor() {
            fn replace_monitor(server: ServerBorrow<'_>, _: &Notification) {
                let events = server.events();
                let replacement = add_monitor(events);
                let key = set_key(events, replacement);
                let monitor = events
                    .mux()
                    .globals()
                    .global_session_options()
                    .borrow_mut()
                    .get_only_mut(b"@cleanup")
                    .unwrap()
                    .take_monitor()
                    .unwrap();
                release_hook_monitor(events, monitor);
                assert_released(events, replacement, key);
                S::record_tag(server, b"replaced");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                replace_monitor,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::with_sinks(&SINKS);
            let events = fixture
                .borrow()
                .events();
            let first = add_monitor(events);
            let first_key = set_key(events, first);
            let observer = Events::new(events.dispatch()).add_sink(b"@reenter", SinkKind::HookEvent);

            event_dispatch::fire(fixture.borrow(), Notification::custom(b"@reenter", NotificationData::new()));

            assert_released(events, first, first_key);
            assert_eq!(S::tags(fixture.borrow()), [b"replaced".to_vec()]);
            assert!({
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let options = globals
                    .global_session_options()
                    .borrow();
                let entry = options
                    .get_only(b"@cleanup")
                    .unwrap();
                entry
                    .monitor()
                    .is_none()
            });
            Events::new(events.dispatch()).remove_sink(observer);
        }
    }

    mod notifications {
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_control::control_clients::ControlClients;
        use soma_control::control_guard::ControlGuard;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_events::payload::notification_data::NotificationData;
        use soma_format::format_tree::{FormatFlags, FormatTree};
        use soma_format::jobs::cache_identity::FormatTag;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::geometry::Size;
        use soma_kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
        use soma_mux::layout::layout_tree;
        use soma_mux::mux_borrow::MuxBorrow;
        use soma_mux::session::sessions::{SessionInit, Sessions};

        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures::{self as S};

        /// A client whose notifications stay observable in its ordinary reply queue.
        fn client(fixture: &S::ServerFixture, flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
            fixture.control_client(b"client-\xff", flags, session)
        }

        /// Allocates the named session through the real data steps; public IDs follow allocation order.
        fn register_session(mux: MuxBorrow<'_>, name: &[u8], attached: u32) -> SessionKey {
            S::install_non_command_defaults(mux.globals());
            let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
            options.set_number(b"status", 0);
            options.set_number(b"lock-after-time", 0);
            let sessions = Sessions::new(mux);
            let key = sessions.register_session(SessionInit {
                prefix: None,
                name: Some(name),
                cwd: None,
                environment: Box::default(),
                options,
                termios: None,
            });
            sessions.finish_session_creation(key);
            mux.with_registry_mut(|registry| {
                for _ in 0..attached {
                    registry
                        .session_mut(key)
                        .unwrap()
                        .note_attached_client();
                }
            });
            key
        }

        /// A linked one-pane window built with production registry membership operations.
        fn linked_pane(server: ServerBorrow<'_>, session: SessionKey) -> (WindowKey, PaneKey) {
            use crate::{pane_create, session_links};
            S::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let window = S::window(
                server,
                Size {
                    width: 10,
                    height: 5,
                },
            );
            let pane = pane_create::add_pane(server, window, None, 0, Default::default());
            let link = session_links::attach(server, session, window, 0).unwrap();
            server
                .mux()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            (window, pane)
        }

        mod fan_out {
            use super::{ClientFlags, ControlClients, ControlGuard, Notification, NotificationData, S, client};

            /// Given eligible, exiting, ordinary and detached clients, when events arrive, then only eligible sinks receive raw bytes in order.
            #[test]
            fn only_active_control_clients_receive_notifications_in_order() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let eligible = client(&fixture, ClientFlags::CONTROL, None);
                let ordinary = client(&fixture, ClientFlags::empty(), None);
                let exiting = client(&fixture, ClientFlags::CONTROL | ClientFlags::EXIT, None);
                let detached = client(&fixture, ClientFlags::CONTROL, None);
                fixture
                    .borrow()
                    .clients()
                    .with_clients_mut(|clients| assert!(clients.detach_client(detached)));

                // When
                let mut changed = NotificationData::new();
                changed.set(b"paste_buffer", b"buffer-\xff");
                event_dispatch::fire(fixture.borrow(), Notification::PasteBufferChanged(changed));
                let mut deleted = NotificationData::new();
                deleted.set(b"paste_buffer", b"buffer-\xfe");
                event_dispatch::fire(fixture.borrow(), Notification::PasteBufferDeleted(deleted));
                event_dispatch::fire(fixture.borrow(), Notification::SessionCreated(NotificationData::new()));
                event_dispatch::fire(fixture.borrow(), Notification::SessionClosed(NotificationData::new()));

                // Then
                assert_eq!(
                    fixture.control_replies(eligible),
                    [
                        b"%paste-buffer-changed buffer-\xff".to_vec(),
                        b"%paste-buffer-deleted buffer-\xfe".to_vec(),
                        b"%sessions-changed".to_vec(),
                        b"%sessions-changed".to_vec(),
                    ]
                );
                for key in [ordinary, exiting, detached] {
                    assert!(
                        fixture
                            .control_replies(key)
                            .is_empty(),
                        "ineligible client {key:?} received a notification"
                    );
                }
            }

            /// Given a command guard, when routed notifications arrive, then the end precedes their original event order.
            #[test]
            fn routed_notifications_wait_for_the_guard_to_close() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let key = client(&fixture, ClientFlags::CONTROL, None);
                let control = ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .context(key);
                control.write_guard(ControlGuard::Begin, 10, 2, true);

                // When
                event_dispatch::fire(fixture.borrow(), Notification::SessionCreated(NotificationData::new()));
                let mut data = NotificationData::new();
                data.set(b"paste_buffer", b"raw-\xff");
                event_dispatch::fire(fixture.borrow(), Notification::PasteBufferDeleted(data));
                control.write_guard(ControlGuard::End, 10, 2, true);

                // Then
                assert_eq!(
                    fixture.control_replies(key),
                    [
                        b"%begin 10 2 1".to_vec(),
                        b"%end 10 2 1".to_vec(),
                        b"%sessions-changed".to_vec(),
                        b"%paste-buffer-deleted raw-\xff".to_vec(),
                    ]
                );
            }

            /// Given incomplete payloads, when every routed event is published, then no partial notification is emitted.
            #[test]
            fn incomplete_payloads_emit_nothing() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let key = client(&fixture, ClientFlags::CONTROL, None);

                // When
                for event in [
                    Notification::PaneModeChanged(NotificationData::new()),
                    Notification::WindowLayoutChanged(NotificationData::new()),
                    Notification::WindowPaneChanged(NotificationData::new()),
                    Notification::WindowLinked(NotificationData::new()),
                    Notification::WindowUnlinked(NotificationData::new()),
                    Notification::WindowRenamed(NotificationData::new()),
                    Notification::ClientSessionChanged(NotificationData::new()),
                    Notification::ClientDetached(NotificationData::new()),
                    Notification::SessionRenamed(NotificationData::new()),
                    Notification::SessionWindowChanged(NotificationData::new()),
                    Notification::PasteBufferChanged(NotificationData::new()),
                    Notification::PasteBufferDeleted(NotificationData::new()),
                    Notification::custom(b"not-a-control-event", NotificationData::new()),
                ] {
                    event_dispatch::fire(fixture.borrow(), event);
                }

                // Then
                assert!(
                    fixture
                        .control_replies(key)
                        .is_empty()
                );
            }
        }

        mod object_notifications {
            use soma_events::event_registry::SinkKind;

            use super::{
                ClientFlags, ControlClients, Events, FormatFlags, FormatTag, FormatTree, Notification,
                NotificationData, S, client, layout_tree, linked_pane, register_session,
            };
            use crate::event_dispatch::SinkExecutor;
            use crate::server_borrow::ServerBorrow;

            /// C control-notify.c:130 selects live recipients and session membership at the control sink.
            #[test]
            fn preceding_sink_changes_recipient_eligibility_and_window_scope() {
                use crate::event_dispatch;
                fn change_recipients(server: ServerBorrow<'_>, _: &Notification) {
                    server
                        .clients()
                        .with_registry_and_clients_mut(|models, clients| {
                            let keys = clients.client_keys();
                            let other = models
                                .session_key_by_name(b"other")
                                .unwrap();
                            clients
                                .client_mut(keys[0])
                                .unwrap()
                                .set_session(models.session(other));
                            clients
                                .client_mut(keys[1])
                                .unwrap()
                                .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                            clients
                                .client_mut(keys[2])
                                .unwrap()
                                .apply_flags(ClientFlags::EXIT, ClientFlags::empty());
                            assert!(clients.detach_client(keys[3]));
                        });
                }
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    change_recipients,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                let fixture = S::ServerFixture::with_sinks(&SINKS);
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    3,
                );
                let _other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"other",
                    3,
                );
                let (window, _) = linked_pane(fixture.borrow(), session);
                let moved = client(&fixture, ClientFlags::CONTROL, Some(session));
                let enabled = client(&fixture, ClientFlags::empty(), Some(session));
                let exiting = client(&fixture, ClientFlags::CONTROL, Some(session));
                let detached = client(&fixture, ClientFlags::CONTROL, Some(session));
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(b"window-unlinked", SinkKind::HookEvent);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let mut data = NotificationData::new();
                data.set_window_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"window",
                    window,
                );

                event_dispatch::fire(fixture.borrow(), Notification::WindowUnlinked(data));

                assert_eq!(fixture.control_replies(moved), [b"%unlinked-window-close @0".to_vec()]);
                assert_eq!(fixture.control_replies(enabled), [b"%window-close @0".to_vec()]);
                assert!(
                    fixture
                        .control_replies(exiting)
                        .is_empty()
                );
                assert!(
                    fixture
                        .control_replies(detached)
                        .is_empty()
                );
            }

            /// C control-notify.c:206 reads the changed client's live session and each observer's attachment.
            #[test]
            fn preceding_sink_changes_the_session_and_attached_observers() {
                use crate::event_dispatch;
                fn change_sessions(server: ServerBorrow<'_>, _: &Notification) {
                    server
                        .clients()
                        .with_registry_and_clients_mut(|models, clients| {
                            let keys = clients.client_keys();
                            let session = models
                                .session_key_by_name(b"session")
                                .unwrap();
                            let other = models
                                .session_key_by_name(b"other")
                                .unwrap();
                            clients
                                .client_mut(keys[0])
                                .unwrap()
                                .set_session(models.session(other));
                            clients
                                .client_mut(keys[1])
                                .unwrap()
                                .set_session(None);
                            clients
                                .client_mut(keys[2])
                                .unwrap()
                                .set_session(models.session(session));
                        });
                }
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    change_sessions,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                let fixture = S::ServerFixture::with_sinks(&SINKS);
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    3,
                );
                let _other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"other",
                    3,
                );
                let changed = client(&fixture, ClientFlags::CONTROL, Some(session));
                let leaving = client(&fixture, ClientFlags::CONTROL, Some(session));
                let joining = client(&fixture, ClientFlags::CONTROL, None);
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(b"client-session-changed", SinkKind::HookEvent);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let mut data = NotificationData::new();
                data.set_client_key(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    b"client",
                    changed,
                );

                event_dispatch::fire(fixture.borrow(), Notification::ClientSessionChanged(data));

                assert_eq!(fixture.control_replies(changed), [b"%session-changed $1 other".to_vec()]);
                assert_eq!(
                    fixture.control_replies(joining),
                    [b"%client-session-changed client-\xff $1 other".to_vec()]
                );
                assert!(
                    fixture
                        .control_replies(leaving)
                        .is_empty()
                );
            }

            /// C control-notify.c:66 expands the live layout after earlier sinks, not the payload's old geometry.
            #[test]
            fn preceding_sink_layout_change_is_visible_to_control_expansion() {
                use crate::{event_dispatch, layout_fix};
                fn change_layout(server: ServerBorrow<'_>, notification: &Notification) {
                    let window = notification
                        .data()
                        .window_key(b"window")
                        .unwrap();
                    server
                        .mux()
                        .with_registry_mut(|registry| {
                            let window = registry
                                .window_mut(window)
                                .unwrap();
                            let root = window
                                .layout_root()
                                .unwrap();
                            window
                                .layout_mut()
                                .set_size(root, 20, 7, 0, 0);
                        });
                }
                static SINKS: SinkExecutor = SinkExecutor::new(
                    event_dispatch::control,
                    change_layout,
                    event_dispatch::hook_monitor,
                    event_dispatch::wait_for,
                );
                let fixture = S::ServerFixture::with_sinks(&SINKS);
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    3,
                );
                let (window, pane) = linked_pane(fixture.borrow(), session);
                layout_fix::init(fixture.borrow(), window, pane);
                let observer = client(&fixture, ClientFlags::CONTROL, Some(session));
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(b"window-layout-changed", SinkKind::HookEvent);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let mut data = NotificationData::new();
                data.set_window_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"window",
                    window,
                );

                event_dispatch::fire(fixture.borrow(), Notification::WindowLayoutChanged(data));

                let lines = fixture.control_replies(observer);
                assert_eq!(lines.len(), 1);
                let fields: Vec<_> = lines[0]
                    .split(|byte| *byte == b' ')
                    .collect();
                assert_eq!(fields.len(), 5);
                assert_eq!(fields[0], b"%layout-change");
                assert_eq!(fields[1], b"@0");
                for layout in &fields[2..4] {
                    assert!(layout.ends_with(b",20x7,0,0,0"), "stale layout: {layout:?}");
                }
            }

            /// Given a ready linked layout, when its event arrives, then only clients linked to that window receive its expanded bytes.
            #[test]
            fn layout_expansion_is_sent_only_to_linked_clients() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"other",
                    3,
                );
                let (window, pane) = linked_pane(fixture.borrow(), session);
                let mux = fixture
                    .borrow()
                    .mux();
                layout_tree::step_layout_init(mux, window, pane);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let linked = client(&fixture, ClientFlags::CONTROL, Some(session));
                let unlinked = client(&fixture, ClientFlags::CONTROL, Some(other));
                let unattached = client(&fixture, ClientFlags::CONTROL, None);
                let winlink = mux.with_registry(|registry| {
                    registry
                        .session(session)
                        .unwrap()
                        .current_key()
                });
                let mut tree = FormatTree::new_no_jobs(
                    fixture
                        .borrow()
                        .formats(),
                    Some(linked),
                    None,
                    FormatTag::None,
                    FormatFlags::empty(),
                );
                tree.defaults_by_key(Some(linked), Some(session), winlink, None);
                let expected = tree.expand(
                    b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
                );

                // When
                let mut data = NotificationData::new();
                data.set_window_key(mux, b"window", window);
                event_dispatch::fire(fixture.borrow(), Notification::WindowLayoutChanged(data));

                // Then
                assert_eq!(fixture.control_replies(linked), [expected.to_vec()]);
                assert!(
                    fixture
                        .control_replies(unlinked)
                        .is_empty()
                );
                assert!(
                    fixture
                        .control_replies(unattached)
                        .is_empty()
                );
            }

            /// Given linked, unlinked and unattached clients, when window events arrive, then each sees its own scope and IDs.
            #[test]
            fn window_scope_is_selected_per_attached_client() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session-\xff",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"other",
                    3,
                );
                let (window, pane) = linked_pane(fixture.borrow(), session);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let linked = client(&fixture, ClientFlags::CONTROL, Some(session));
                let unlinked = client(&fixture, ClientFlags::CONTROL, Some(other));
                let unattached = client(&fixture, ClientFlags::CONTROL, None);

                // When
                let mux = fixture
                    .borrow()
                    .mux();
                let mut data = NotificationData::new();
                data.set_pane_key(mux, b"pane", pane);
                event_dispatch::fire(fixture.borrow(), Notification::PaneModeChanged(data));
                let mut data = NotificationData::new();
                data.set_pane_key(mux, b"pane", pane);
                data.set_window_key(mux, b"window", window);
                event_dispatch::fire(fixture.borrow(), Notification::WindowPaneChanged(data));
                for event in
                    [Notification::WindowLinked, Notification::WindowUnlinked, Notification::WindowRenamed]
                {
                    let mut data = NotificationData::new();
                    data.set_window_key(mux, b"window", window);
                    data.set(b"new_name", b"window-\xfe");
                    event_dispatch::fire(fixture.borrow(), event(data));
                }
                let mut data = NotificationData::new();
                data.set_session_key(mux, b"session", session);
                data.set_window_key(mux, b"window", window);
                event_dispatch::fire(fixture.borrow(), Notification::SessionWindowChanged(data));

                // Then
                let common = [b"%pane-mode-changed %0".to_vec(), b"%window-pane-changed @0 %0".to_vec()];
                assert_eq!(
                    fixture.control_replies(linked),
                    [
                        common[0].clone(),
                        common[1].clone(),
                        b"%window-add @0".to_vec(),
                        b"%window-close @0".to_vec(),
                        b"%window-renamed @0 window-\xfe".to_vec(),
                        b"%session-window-changed $0 @0".to_vec()
                    ]
                );
                assert_eq!(
                    fixture.control_replies(unlinked),
                    [
                        common[0].clone(),
                        common[1].clone(),
                        b"%unlinked-window-add @0".to_vec(),
                        b"%unlinked-window-close @0".to_vec(),
                        b"%unlinked-window-renamed @0 window-\xfe".to_vec(),
                        b"%session-window-changed $0 @0".to_vec()
                    ]
                );
                assert_eq!(
                    fixture.control_replies(unattached),
                    [common[0].clone(), common[1].clone(), b"%session-window-changed $0 @0".to_vec()]
                );
            }

            /// Given the changed client and an attached observer, when session events arrive, then their distinct names and IDs stay byte-exact.
            #[test]
            fn session_changes_distinguish_the_changed_client_from_observers() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session-\xff",
                    3,
                );
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let changed = client(&fixture, ClientFlags::CONTROL, Some(session));
                let observer = client(&fixture, ClientFlags::CONTROL, Some(session));
                let unattached = client(&fixture, ClientFlags::CONTROL, None);

                // When
                let mut data = NotificationData::new();
                data.set_client_key(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    b"client",
                    changed,
                );
                event_dispatch::fire(fixture.borrow(), Notification::ClientSessionChanged(data));
                let mut data = NotificationData::new();
                data.set_session_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    session,
                );
                data.set(b"new_name", b"new-\xfe");
                event_dispatch::fire(fixture.borrow(), Notification::SessionRenamed(data));
                let mut data = NotificationData::new();
                data.set_client_key(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    b"client",
                    changed,
                );
                event_dispatch::fire(fixture.borrow(), Notification::ClientDetached(data));

                // Then
                let tail = [b"%session-renamed $0 new-\xfe".to_vec(), b"%client-detached client-\xff".to_vec()];
                assert_eq!(
                    fixture.control_replies(changed),
                    [b"%session-changed $0 session-\xff".to_vec(), tail[0].clone(), tail[1].clone()]
                );
                assert_eq!(
                    fixture.control_replies(observer),
                    [
                        b"%client-session-changed client-\xff $0 session-\xff".to_vec(),
                        tail[0].clone(),
                        tail[1].clone()
                    ]
                );
                assert_eq!(fixture.control_replies(unattached), tail);
            }

            /// Given a linked window without a layout root, when its layout event arrives, then it remains silent.
            #[test]
            fn layout_notifications_require_a_layout_root() {
                use crate::event_dispatch;
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    3,
                );
                let (window, _) = linked_pane(fixture.borrow(), session);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let key = client(&fixture, ClientFlags::CONTROL, Some(session));

                // When
                let mut data = NotificationData::new();
                data.set_window_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"window",
                    window,
                );
                event_dispatch::fire(fixture.borrow(), Notification::WindowLayoutChanged(data));

                // Then
                assert!(
                    fixture
                        .control_replies(key)
                        .is_empty()
                );
            }
        }
    }
}
