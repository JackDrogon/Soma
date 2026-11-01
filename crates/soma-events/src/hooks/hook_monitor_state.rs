//! `HookMonitorState`: events-owned registration of a monitored hook (`set-hook -B`).
//!
//! Ports the monitor path from tmux's `hooks.c`, used by `cmd-set-option.c`. Option removal in
//! `options.c` releases the event sink before the subscription set.

use std::cell::Cell as ValueCell;

use bstr::BString;
use soma_config::option_monitor::OptionMonitor;
use soma_kernel::model_key::{
    ClientKey, EventSinkKey, HookMonitorKey, MonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey,
};
use soma_kernel::target::ResolvedTarget;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::target_navigator::SessionChoice;
use soma_queue::queue_owner::QueueOwner;

use super::hook_options::HookOptionTarget;
use super::hooks::{HookInvocation, Hooks};
use crate::events::Events;
use crate::events_borrow::EventsBorrow;
use crate::monitor::monitor_ref::{MonitorChange, MonitorRef};
use crate::monitor::subscription::MonitorTargetKind;
use crate::payload::notification::Notification;
use crate::payload::notification_data::NotificationData;

/// Port of `struct hooks_monitor`: a registry owns metadata and both registrations until explicit release.
pub(crate) struct HookMonitorState {
    options: HookOptionTarget,
    monitor: ValueCell<Option<MonitorKey>>,
    sink: ValueCell<Option<EventSinkKey>>,
    target: ResolvedTarget,
    r#type: MonitorTargetKind,
    id: i32,
    format: BString,
}

impl HookMonitorState {
    /// Owns the hook metadata and its current monitor and sink registrations.
    pub(super) fn new(
        options: HookOptionTarget,
        monitor: ValueCell<Option<MonitorKey>>,
        sink: ValueCell<Option<EventSinkKey>>,
        target: ResolvedTarget,
        r#type: MonitorTargetKind,
        id: i32,
        format: BString,
    ) -> Self {
        Self {
            options,
            monitor,
            sink,
            target,
            r#type,
            id,
            format,
        }
    }

    /// Returns the currently registered monitor set.
    pub(crate) fn monitor(&self) -> Option<MonitorKey> {
        self.monitor
            .get()
    }

    /// Records the monitor set registered for this hook.
    pub(crate) fn set_monitor(&self, monitor: Option<MonitorKey>) {
        self.monitor
            .set(monitor);
    }

    /// Records the event sink registered for this hook.
    pub(crate) fn set_sink(&self, sink: Option<EventSinkKey>) {
        self.sink
            .set(sink);
    }

    /// Returns the configured monitor target kind.
    pub(crate) fn r#type(&self) -> MonitorTargetKind {
        self.r#type
    }

    /// Returns the configured target ID or its all-target sentinel.
    pub(crate) fn id(&self) -> i32 {
        self.id
    }

    /// Borrows the raw format bytes owned by this hook.
    pub(crate) fn format(&self) -> &BString {
        &self.format
    }
}

/// Port of `hooks_monitor_free()`: retire identity, remove sink, destroy set, then release metadata.
/// The caller must end option/model borrows before surrendering its once-only lease.
pub fn release_hook_monitor(core: EventsBorrow<'_>, monitor: OptionMonitor) {
    // Step 1: retire identity before callbacks or teardown can re-enter.
    let state = core
        .hook_monitors()
        .remove(monitor.key());
    // Step 2: preserve sink-before-set teardown and the set's retained-session release point.
    if let Some(sink) = state
        .sink
        .take()
    {
        Events::new(core.dispatch()).remove_sink(sink);
    }
    if let Some(key) = state
        .monitor
        .take()
    {
        MonitorRef::new(core.monitors(), key).remove();
    }
    drop(state);
}

/// Port of `hooks_monitor_hook_cb()`: queues expanded commands only for this monitor's payload marker.
/// Dispatch holds no registry borrow; insertion uses the monitor's exact option store and current queue item.
pub fn hooks_monitor_hook(
    core: EventsBorrow<'_>,
    notification: &Notification,
    key: HookMonitorKey,
) -> Option<HookInvocation> {
    let payload = notification.data();
    if payload.hook_monitor() != Some(key) {
        return None;
    }
    let options = core
        .hook_monitors()
        .get(key)?
        .options;
    let item = core
        .queue()
        .running(QueueOwner::Global);
    Hooks::new(core).insert_event(item, notification, Some(options), true)
}

/// Port of `hooks_monitor_cb()`: builds a change notification for delivery by the server.
/// Resolves live identities before constructing the payload; chooses matching link/pane, link, pane,
/// session, then the saved target. Absent values become empty items, and callbacks may re-enter dispatch.
pub fn hooks_monitor_notification(
    core: EventsBorrow<'_>,
    change: &MonitorChange,
    key: HookMonitorKey,
) -> Option<Notification> {
    let target = core
        .hook_monitors()
        .get(key)?
        .target;
    // Step 1: snapshot live identities before constructing the notification.
    let ChangeIdentities {
        client,
        session,
        winlink,
        pane,
        link_target,
        pane_window,
    } = ChangeIdentities::snapshot(core, change);
    let mut event = NotificationData::new();
    let payload = &mut *event;
    payload.reserve_items(8);
    payload.set_hook_monitor(key);
    // Step 2: derive the target before publishing value fields.
    let same_window = link_target.is_some_and(|(_, window, _)| pane_window == Some(window));
    let target = monitor_change_target(core.mux(), winlink, pane, session, same_window, target);
    payload.set_target_keys(core.mux(), target);
    // A change reports an absent value as the empty string, not as a missing item.
    payload.set(b"value", change.value());
    match change.last() {
        Some(last) => payload.set(b"last", last),
        None => payload.set(b"last", b""),
    }
    if let Some(client) = client {
        payload.set_client_key(
            core.clients()
                .clients(),
            b"client",
            client,
        );
    }
    if let Some(session) = session {
        payload.set_session_key(core.mux(), b"session", session);
    }
    // The payload names session, window and pane identities; the winlink itself is only read.
    set_monitor_link_fields(core.mux(), payload, session, link_target);
    set_monitor_pane_fields(core.mux(), payload, pane, pane_window, link_target.is_some());
    // Step 3: hand over the complete payload with no model borrow held.
    Some(Notification::custom(change.name(), event))
}

/// Identities named by one monitor change that are still live, sampled in one models+clients borrow.
struct ChangeIdentities {
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
    /// The live link's session, window and index.
    link_target: Option<(SessionKey, WindowKey, i32)>,
    pane_window: Option<WindowKey>,
}

impl ChangeIdentities {
    /// Drops every identity that no longer resolves; nothing is retained past the borrow.
    fn snapshot(core: EventsBorrow<'_>, change: &MonitorChange) -> Self {
        core.clients()
            .clients()
            .with_registry_and_clients(
                core.mux()
                    .mux(),
                |models, clients| {
                    let link_target = change
                        .winlink_key()
                        .and_then(|key| {
                            let winlink = models.winlink(key)?;
                            Some((winlink.session_key()?, winlink.window_key()?, winlink.index()))
                        });
                    let pane_window = change
                        .pane_key()
                        .and_then(|key| {
                            models
                                .pane(key)?
                                .window_key()
                        });
                    Self {
                        client: change
                            .client_key()
                            .filter(|&key| {
                                clients
                                    .client(key)
                                    .is_some()
                            }),
                        session: change
                            .session_key()
                            .filter(|&key| {
                                models
                                    .session(key)
                                    .is_some()
                            }),
                        winlink: change
                            .winlink_key()
                            .filter(|&key| {
                                models
                                    .winlink(key)
                                    .is_some()
                            }),
                        pane: change
                            .pane_key()
                            .filter(|&key| {
                                models
                                    .pane(key)
                                    .is_some()
                            }),
                        link_target,
                        pane_window,
                    }
                },
            )
    }
}

/// Publishes link metadata after the explicit session, filling the session only when it was absent.
/// The snapshot's link is read-only; its session and window are named in the payload.
fn set_monitor_link_fields(
    core: MuxBorrow<'_>,
    payload: &mut NotificationData,
    session: Option<SessionKey>,
    link: Option<(SessionKey, WindowKey, i32)>,
) {
    let Some((linked_session, window, window_index)) = link else {
        return;
    };
    if session.is_none() {
        payload.set_session_key(core, b"session", linked_session);
    }
    payload.set_window_key(core, b"window", window);
    payload.set_int(b"window_index", window_index);
}

/// Publishes pane metadata last, using its window only when no link supplied the window identity.
/// # Panics
/// A live snapshotted pane without a link must have its window identity.
fn set_monitor_pane_fields(
    core: MuxBorrow<'_>,
    payload: &mut NotificationData,
    pane: Option<PaneKey>,
    window: Option<WindowKey>,
    has_link: bool,
) {
    let Some(pane) = pane else { return };
    payload.set_pane_key(core, b"pane", pane);
    if !has_link {
        payload.set_window_key(core, b"window", window.expect("event pane has a window"));
    }
}

/// Applies `hooks_monitor_cb()`'s link/pane/session/saved-target precedence without acquiring pins.
/// `same_window` was computed from the live change snapshot; every derivation keeps its original logging point.
/// # Panics
/// Populated keys must remain live between the snapshot and this callback-free lookup.
fn monitor_change_target(
    core: MuxBorrow<'_>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
    session: Option<SessionKey>,
    same_window: bool,
    fallback: ResolvedTarget,
) -> ResolvedTarget {
    if let (Some(winlink), Some(pane)) = (winlink, pane)
        && same_window
    {
        return core.with_registry(|registry| {
            registry
                .targets()
                .winlink_pane_target(winlink, pane)
        });
    }
    if let Some(winlink) = winlink {
        return core.with_registry(|registry| {
            registry
                .targets()
                .winlink_target(winlink)
        });
    }
    if let Some(pane) = pane {
        return core
            .with_registry(|registry| {
                registry
                    .targets()
                    .pane_target(pane, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
    }
    if let Some(session) = session {
        return core.with_registry(|registry| {
            registry
                .targets()
                .session_target(session)
        });
    }
    fallback
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_config::options::option_store::OptionStore;
    use soma_config::options::schema::OptionScope;
    use soma_deadline::deadline_kind::DeadlineKind;
    use soma_deadline::deadline_owner::DeadlineOwner;

    use super::{
        BString, HookMonitorKey, HookMonitorState, HookOptionTarget, Hooks, MonitorKey, MonitorTargetKind,
        NotificationData, ResolvedTarget, ValueCell,
    };
    use crate::events_borrow::EventsBorrow;
    use crate::hooks::hook_monitor::HookMonitor;
    use crate::hooks::hooks::HookMonitorSpec;
    use crate::monitor::subscription::MonitorNotifyFlags;
    use crate::test_fixtures::EventsFixture;

    mod cleanup {
        use soma_config::option_monitor::OptionMonitor;
        use soma_config::options::option_store::OptionStore;
        use soma_runtime::runtime_startup::build_current_thread;

        use super::super::release_hook_monitor;
        use super::{
            DeadlineKind, DeadlineOwner, EventsFixture, HookMonitorKey, HookMonitorSpec, Hooks,
            MonitorNotifyFlags, MonitorTargetKind, OptionScope, Rc, ResolvedTarget,
        };
        use crate::events::Events;
        use crate::events_borrow;
        use crate::payload::notification_data::NotificationData;
        use crate::test_fixtures::command_list;

        /// Sinks a fire of `name` would call now.
        fn live_sinks(events: events_borrow::EventsBorrow<'_>, name: &[u8]) -> usize {
            let events = Events::new(events.dispatch());
            let mut dispatch = events.begin();
            let mut count = 0;
            while events
                .next(&mut dispatch, name)
                .is_some()
            {
                count += 1;
            }
            events.finish();
            count
        }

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

        fn set_key(events: events_borrow::EventsBorrow<'_>, registration: HookMonitorKey) -> super::MonitorKey {
            let monitor = events
                .hook_monitors()
                .get(registration)
                .unwrap();
            monitor
                .monitor
                .get()
                .unwrap()
        }

        fn assert_released(
            events: events_borrow::EventsBorrow<'_>,
            registration: HookMonitorKey,
            key: super::MonitorKey,
        ) {
            assert!(
                events
                    .hook_monitors()
                    .get(registration)
                    .is_none()
            );
            let records = events
                .monitors()
                .monitors()
                .registry();
            assert!({
                let mut sets = records.borrow_mut();
                sets.get_mut(key)
                    .is_none()
            });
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

        /// Sinks carry no payload, so removing one has no drop effects to order; what remains observable is that
        /// releasing the lease drops the option value and removes the sink, the monitor set and its deadline.
        #[test]
        fn releasing_the_lease_drops_the_value_and_removes_sink_and_set() {
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();
            let events = fixture.borrow();
            let registration = add_monitor(events);
            let key = set_key(events, registration);
            assert_eq!(live_sinks(events, b"@cleanup"), 1);
            let command = command_list(
                events
                    .queue()
                    .list_groups(),
                events
                    .mux()
                    .widths(),
                &[b"display-message", b"value"],
            );
            let value = Rc::downgrade(&command);
            let monitor = {
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                let entry = options
                    .get_only_mut(b"@cleanup")
                    .unwrap();
                entry
                    .take_monitor()
                    .unwrap()
            };
            let mut options = OptionStore::new(Some(OptionScope::SERVER));
            options
                .set_command(b"default-client-command", command)
                .set_monitor(monitor);

            let monitor = options
                .unset(b"default-client-command", None, None)
                .unwrap()
                .unwrap();
            release_hook_monitor(events, monitor);

            assert!(
                value
                    .upgrade()
                    .is_none(),
                "option value outlived its monitor lease"
            );
            assert_eq!(live_sinks(events, b"@cleanup"), 0, "monitor sink was not removed");
            assert_released(events, registration, key);
        }

        #[test]
        fn payload_keeps_only_a_key_after_explicit_registration_release() {
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();
            let events = fixture.borrow();
            let registration = add_monitor(events);
            let key = set_key(events, registration);
            let mut payload = NotificationData::new();
            payload.set_hook_monitor(registration);
            let monitor = {
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                let entry = options
                    .get_only_mut(b"@cleanup")
                    .unwrap();
                entry
                    .take_monitor()
                    .unwrap()
            };

            release_hook_monitor(events, monitor);
            assert_eq!(payload.hook_monitor(), Some(registration));
            assert_released(events, registration, key);
            assert_eq!(
                events
                    .dispatch()
                    .with_registry_mut(|events| events
                        .sinks()
                        .len()),
                0
            );
            drop(payload);
        }

        /// Replacing a monitor during dispatch must not let the old marker invoke its replacement.
        #[test]
        fn in_flight_old_marker_cannot_fire_the_replacement_monitor() {
            use crate::event_registry::SinkKind;
            use crate::hooks::hook_monitor_state::hooks_monitor_hook;
            use crate::payload::notification::Notification;

            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();
            let events = fixture.borrow();
            let sinks = Events::new(events.dispatch());
            let driver = sinks.add_sink(b"@cleanup", SinkKind::HookEvent);
            let first = add_monitor(events);
            let first_key = set_key(events, first);
            let mut payload = NotificationData::new();
            payload.set_hook_monitor(first);
            let notification = Notification::custom(b"@cleanup", payload);
            let mut dispatch = sinks.begin();
            assert!(matches!(sinks.next(&mut dispatch, b"@cleanup"), Some(SinkKind::HookEvent)));
            let second = add_monitor(events);
            assert!(
                sinks
                    .next(&mut dispatch, b"@cleanup")
                    .is_none()
            );
            sinks.finish();
            sinks.remove_sink(driver);
            assert_released(events, first, first_key);
            assert_ne!(first, second, "a reused slot must carry a new generation");
            let fires = || {
                let globals = events
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow()
                    .get_only(b"@cleanup")
                    .unwrap()
                    .fire_count()
            };
            assert_eq!(fires(), 0);
            assert!(hooks_monitor_hook(events, &notification, second).is_none());
            let mut stale = NotificationData::new();
            stale.set_hook_monitor(first);
            let stale = Notification::custom(b"@cleanup", stale);
            assert!(hooks_monitor_hook(events, &stale, first).is_none());
            assert!(hooks_monitor_hook(events, &stale, second).is_none());
            assert_eq!(fires(), 0, "old metadata matched a new same-name registration");

            let mut current = NotificationData::new();
            current.set_hook_monitor(second);
            let current = Notification::custom(b"@cleanup", current);
            assert!(hooks_monitor_hook(events, &current, second).is_some());
            assert_eq!(fires(), 1, "the replacement did not accept its own marker");
        }

        /// A lease has no root ownership or destructor effects, even when held beyond its repository.
        #[test]
        fn a_lease_outliving_its_repository_has_no_drop_effects() {
            use std::mem;
            // Given
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Rc::new(EventsFixture::new());
            let registration = add_monitor(fixture.borrow());
            let monitor = {
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                let entry = options
                    .get_only_mut(b"@cleanup")
                    .unwrap();
                entry
                    .take_monitor()
                    .unwrap()
            };
            let cleanup = Rc::downgrade(&fixture);
            assert_eq!(monitor.key(), registration);

            // When
            drop(fixture);

            // Then
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "monitor kept its root alive"
            );
            assert!(!mem::needs_drop::<OptionMonitor>());
            let _ = monitor;
        }
    }

    #[test]
    fn notification_carries_a_nonowning_generation_marker() {
        use soma_config::option_monitor;
        let fixture = EventsFixture::new();
        let events = fixture.borrow();
        let monitor = events
            .hook_monitors()
            .insert(HookMonitorState {
                options: HookOptionTarget::Global(OptionScope::SESSION),
                monitor: ValueCell::new(None),
                sink: ValueCell::new(None),
                target: ResolvedTarget::ZEROED,
                r#type: MonitorTargetKind::MONITOR_SESSION,
                id: -1,
                format: BString::default(),
            });
        let other = events
            .hook_monitors()
            .insert(HookMonitorState {
                options: HookOptionTarget::Global(OptionScope::SESSION),
                monitor: ValueCell::new(None),
                sink: ValueCell::new(None),
                target: ResolvedTarget::ZEROED,
                r#type: MonitorTargetKind::MONITOR_SESSION,
                id: -1,
                format: BString::default(),
            });
        let mut payload = NotificationData::new();
        payload.set_hook_monitor(monitor);
        assert_eq!(payload.hook_monitor(), Some(monitor));
        assert_eq!(payload.log_bytes(events), format!("_hooks_monitor={monitor:?}").as_bytes());
        let visible = payload
            .public_fields()
            .count();
        assert_eq!(visible, 0);
        payload.set_hook_monitor(other);
        assert_eq!(payload.hook_monitor(), Some(other));
        drop(payload);
        assert!(
            events
                .hook_monitors()
                .get(monitor)
                .is_some()
        );
        assert!(
            events
                .hook_monitors()
                .get(other)
                .is_some()
        );
        super::release_hook_monitor(events, option_monitor::OptionMonitor::new(monitor));
        super::release_hook_monitor(events, option_monitor::OptionMonitor::new(other));
    }

    mod hooks_monitor {
        //! What a hook option owns while it monitors, and hands back when it stops.
        //!
        //! A hook's monitor set is named by a key, so replacing or removing the hook
        //! has to destroy the set the old `hooks_monitor` named exactly once: the key
        //! is taken when the set goes, and a stale one would otherwise name whatever
        //! the registry hands out next.

        use soma_config::options::option_entry::OptionEntry;
        use soma_config::options::option_owner::OptionOwner;
        use soma_mux::session::sessions::Sessions;
        use tokio::runtime::Builder;

        use super::{
            BString, DeadlineKind, DeadlineOwner, EventsBorrow, EventsFixture, HookMonitor, HookMonitorSpec,
            Hooks, MonitorKey, MonitorNotifyFlags, MonitorTargetKind, OptionScope, OptionStore,
        };
        use crate::test_fixtures::register_session;

        const HOOK_NAME: &str = "@monitor-test";

        /// Reads the hook entry while the root retains its option store.
        fn with_hook_option<R>(events: EventsBorrow<'_>, read: impl FnOnce(&OptionEntry) -> R) -> R {
            events
                .formats()
                .options(OptionOwner::Global)
                .with_entry(HOOK_NAME.as_bytes(), |option| {
                    read(option.expect("the hook option was created by the monitor"))
                })
        }

        /// The set the hook option currently monitors through.
        fn hook_monitor(events: EventsBorrow<'_>) -> Option<MonitorKey> {
            with_hook_option(events, |option| HookMonitor::new(events.hook_monitors(), option.monitor()?)?.key())
        }

        fn add_hook_monitor_with_format(events: EventsBorrow<'_>, format: &str) {
            Hooks::new(events).add_monitor(
                HookMonitorSpec {
                    name: HOOK_NAME.as_bytes(),
                    kind: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                    format: format.as_bytes(),
                    flags: MonitorNotifyFlags::empty(),
                },
                super::ResolvedTarget::EMPTY,
                None,
                OptionScope::SERVER,
                true,
            );
        }

        fn add_hook_monitor(events: EventsBorrow<'_>) {
            add_hook_monitor_with_format(events, "#{session_name}");
        }

        /// C hooks.c:428,326 and monitor.c:561,574 replace/unset one sink, deadline and retained session owner.
        #[test]
        fn replacement_and_unset_balance_sink_set_deadline_and_session_ownership() {
            use soma_runtime::runtime_startup;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let session = register_session(mux, 1, b"retained", 1);
            let add = || {
                Hooks::new(fixture.borrow()).add_monitor(
                    HookMonitorSpec {
                        name: HOOK_NAME.as_bytes(),
                        kind: MonitorTargetKind::MONITOR_SESSION,
                        id: -1,
                        format: b"#{session_name}",
                        flags: MonitorNotifyFlags::empty(),
                    },
                    super::ResolvedTarget::EMPTY,
                    Some(session),
                    OptionScope::SERVER,
                    true,
                )
            };
            let sessions = Sessions::new(mux);
            let sinks = || {
                fixture
                    .borrow()
                    .dispatch()
                    .with_registry_mut(|registry| {
                        registry
                            .sinks()
                            .len()
                    })
            };
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            assert_eq!(sinks(), 0);
            add();
            let first = hook_monitor(fixture.borrow()).unwrap();
            // Drop the fixture's pin: only the installed monitor may now prevent reclamation.
            sessions.unpin(session, b"fixture");
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            assert_eq!(sinks(), 1);

            add();
            let second = hook_monitor(fixture.borrow()).unwrap();
            assert_ne!(first, second);
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_none()
            );
            assert_eq!(sinks(), 1);
            assert!(fixture.with_monitors_mut(|sets| {
                sets.get_mut(first)
                    .is_none()
            }));
            assert!(fixture.with_monitors_mut(|sets| {
                sets.get_mut(second)
                    .is_some()
            }));
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Monitor(first), DeadlineKind::MonitorSubscriptions)
            );
            assert!(
                mux.deadlines()
                    .is_armed(DeadlineOwner::Monitor(second), DeadlineKind::MonitorSubscriptions)
            );

            remove_hook_monitor(fixture.borrow());
            let globals = mux.globals();
            let removed = globals
                .global_options()
                .borrow_mut()
                .remove(HOOK_NAME.as_bytes());
            assert!(removed.is_none());

            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_some()
            );
            assert_eq!(sinks(), 0);
            assert!(fixture.with_monitors_mut(|sets| {
                sets.get_mut(second)
                    .is_none()
            }));
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Monitor(second), DeadlineKind::MonitorSubscriptions)
            );
            assert!({
                let options = globals
                    .global_options()
                    .borrow();
                options
                    .get_only(HOOK_NAME.as_bytes())
                    .is_none()
            });
        }

        /// Given a global hook request, when registered, then its target kind, sentinel and raw format survive.
        #[test]
        fn global_request_preserves_monitor_metadata_bytes() {
            // Given
            let runtime = Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor runtime");
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();
            let events = fixture.borrow();

            // When
            Hooks::new(events).add_monitor(
                HookMonitorSpec {
                    name: HOOK_NAME.as_bytes(),
                    kind: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                    format: b"#{session_name}-\xff",
                    flags: MonitorNotifyFlags::empty(),
                },
                super::ResolvedTarget::ZEROED,
                None,
                OptionScope::SERVER,
                true,
            );

            // Then
            with_hook_option(fixture.borrow(), |option| {
                let monitor = HookMonitor::new(
                    events.hook_monitors(),
                    option
                        .monitor()
                        .expect("registered hook monitor"),
                )
                .unwrap();
                let (kind, id, format) = monitor.target();
                assert!(kind == MonitorTargetKind::MONITOR_SESSION, "monitor target kind changed");
                assert_eq!(id, -1);
                assert_eq!(format, b"#{session_name}-\xff");
                let monitor = HookMonitor::new(
                    events.hook_monitors(),
                    option
                        .monitor()
                        .unwrap(),
                )
                .unwrap();
                let serialized = monitor
                    .to_bytes(HOOK_NAME.as_bytes())
                    .unwrap();
                assert_eq!(serialized, b"@monitor-test::#{session_name}-\xff");
            });
        }

        fn remove_hook_monitor(events: EventsBorrow<'_>) {
            let globals = events
                .mux()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            let entry = options
                .get_only_mut(HOOK_NAME.as_bytes())
                .expect("hook option exists");
            let monitor = entry.take_monitor();
            drop(options);
            if let Some(monitor) = monitor {
                super::super::release_hook_monitor(events, monitor);
            }
        }

        /// Drops the populated store after ending its borrow so monitor cleanup can re-enter the root.
        fn drop_hook_options(events: EventsBorrow<'_>) {
            let globals = events
                .mux()
                .globals();
            let mut options = globals
                .global_options()
                .replace(Box::new(OptionStore::new(None)));
            for monitor in options.take_monitors() {
                super::super::release_hook_monitor(events, monitor);
            }
            drop(options);
        }

        #[test]
        fn replacing_and_removing_a_hook_monitor_releases_exactly_one_set_each_time() {
            let runtime = Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor runtime");
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();

            add_hook_monitor(fixture.borrow());
            let first = hook_monitor(fixture.borrow()).expect("the hook monitors through a set");

            add_hook_monitor(fixture.borrow());
            let second = hook_monitor(fixture.borrow()).expect("the replacement monitors too");

            assert_ne!(first, second, "the replacement got its own set, so the old key must not still name one",);
            let armed = |key| {
                let mux = fixture
                    .borrow()
                    .mux();
                mux.deadlines()
                    .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            };
            assert!(!armed(first), "the replaced set released its check");
            assert!(armed(second), "the current set is the one being checked");

            remove_hook_monitor(fixture.borrow());

            assert!(!armed(second), "removing the hook released the set it was monitoring through",);
            assert!(
                with_hook_option(fixture.borrow(), |option| option
                    .monitor()
                    .is_none()),
                "the option keeps no freed hook monitor",
            );

            remove_hook_monitor(fixture.borrow());

            // Store owners explicitly return their leases at the options-free boundary.
            add_hook_monitor(fixture.borrow());
            let third = hook_monitor(fixture.borrow()).expect("the hook monitors again");
            drop_hook_options(fixture.borrow());
            assert!(!armed(third), "freeing the option released the set it was monitoring through",);
        }

        /// What readers see of a format the hook monitor owns: the same raw bytes for
        /// as long as that hook is the option's, and nothing once it is not.
        #[test]
        fn a_hook_reports_its_own_format_until_it_is_replaced_or_removed() {
            let runtime = Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("hook monitor format runtime");
            let _entered = runtime.enter();
            let fixture = EventsFixture::new();

            // An embedded NUL cannot reach here: the format arrives as a C string.
            const FIRST: &str = "#{session_name}";
            const SECOND: &str = "#{pane_dead}";

            add_hook_monitor_with_format(fixture.borrow(), FIRST);
            assert_eq!(
                read_format(fixture.borrow()),
                Some(BString::from(FIRST)),
                "the hook reports the format it was given, byte for byte",
            );
            assert_eq!(
                read_to_string(fixture.borrow()),
                Some(BString::from(b"@monitor-test::#{session_name}")),
                "a session monitor prints as name::format",
            );

            add_hook_monitor_with_format(fixture.borrow(), SECOND);
            assert_eq!(
                read_format(fixture.borrow()),
                Some(BString::from(SECOND)),
                "the replacement reports its own format, not the freed one",
            );

            remove_hook_monitor(fixture.borrow());
            assert_eq!(read_format(fixture.borrow()), None, "a removed hook reports no subscription",);
            assert_eq!(read_to_string(fixture.borrow()), None, "a removed hook has no value to print",);

            drop_hook_options(fixture.borrow());
        }

        /// The format the monitor hands back, copied while the hook owns it.
        fn read_format(events: EventsBorrow<'_>) -> Option<BString> {
            with_hook_option(events, |option| {
                let monitor = HookMonitor::new(events.hook_monitors(), option.monitor()?)?;
                let (r#type, id, format) = monitor.target();
                assert!(
                    r#type == MonitorTargetKind::MONITOR_SESSION,
                    "the hook reports the type it was added with",
                );
                assert_eq!(id, -1, "the hook's id");
                Some(BString::from(format))
            })
        }

        /// The printed value, which the caller owns and frees as it always did.
        fn read_to_string(events: EventsBorrow<'_>) -> Option<BString> {
            with_hook_option(events, |option| {
                HookMonitor::new(events.hook_monitors(), option.monitor()?)?.to_bytes(option.name())
            })
        }
    }
}
