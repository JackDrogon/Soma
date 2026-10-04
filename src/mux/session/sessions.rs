use std::time::Duration;

use bstr::BString;
use rustix::termios::Termios;
use tokio::time::Instant;

use crate::app::core::{CoreState, DeferredFree};
use crate::app::log::LogBytes;
use crate::command::cmd_find::{FindFlags, FindState};
use crate::config::options::{OptionOwner, OptionStore, number as option_number};
use crate::environment::Environment;
use crate::error::{MuxError, Result, WinLinkIndexFormat};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::model::{SessionKey, WinLinkKey, WindowKey};
use crate::mux::resize::WindowResizes;
use crate::mux::window::{CurrentLinkChange, PaneFlags, WinLinkFlags};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};

use super::{Session, SessionGroups, SessionRecords, SessionTime};

/// Session orchestration over the role root; registry borrows end before effects.
#[derive(Clone, Copy)]
pub(crate) struct Sessions<'a> {
    core: &'a CoreState,
}

/// Whether a requested window exists and changes the session's selection.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WindowSelection {
    Missing,
    Unchanged,
    Changed,
}

impl<'a> Sessions<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    pub(crate) fn sync_lock(&self, key: SessionKey, lock_after_seconds: u64) {
        let core = self.core;
        let owner = DeadlineOwner::Session(key);
        core.disarm(owner, DeadlineKind::SessionLock);
        let (attached, order) = core.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("registered session disappeared");
            (session.attached(), session.lock_deadline_order())
        });
        if attached == 0 || lock_after_seconds == 0 {
            return;
        }
        let order = order.expect("registered session has no deadline order");
        core.arm(
            owner,
            DeadlineKind::SessionLock,
            order,
            Instant::now() + Duration::from_secs(lock_after_seconds),
        );
    }
}

/// Owned inputs for creating a session; byte strings retain the legacy NUL boundary.
pub struct SessionInit<'a> {
    pub prefix: Option<&'a [u8]>,
    pub name: Option<&'a [u8]>,
    pub cwd: Option<&'a [u8]>,
    pub environment: Box<Environment>,
    pub options: Box<OptionStore>,
    pub termios: Option<Termios>,
}

impl Sessions<'_> {
    /// Registers a session before initializing its status cache and activity deadline.
    pub(crate) fn create(&self, init: SessionInit<'_>) -> SessionKey {
        let core = self.core;
        let lock_order = core.new_deadline_order();
        let (id, name) = if let Some(name) = init.name {
            let name = BString::from(c_string_bytes(name));
            (core.with_registry_mut(|registry| registry.allocate_session_id()), name)
        } else {
            loop {
                let id = core.with_registry_mut(|registry| registry.allocate_session_id());
                let generated = if let Some(prefix) = init.prefix {
                    let mut generated = c_string_bytes(prefix).to_vec();
                    generated.extend_from_slice(format!("-{}", id.get()).as_bytes());
                    generated
                } else {
                    id.get()
                        .to_string()
                        .into_bytes()
                };
                let name = BString::from(generated);
                if core.with_registry(|registry| {
                    registry
                        .session_key_by_name(&name)
                        .is_none()
                }) {
                    break (id, name);
                }
            }
        };
        let mut owner = Box::new(Session::create(init, id, name, SessionTime::default()));
        owner.initialize_lock(lock_order);
        let key = core.with_registry_mut(|registry| {
            let key = registry.insert_session(owner);
            registry
                .session_mut(key)
                .expect("newly registered session disappeared")
                .bind_key(key);
            key
        });
        core.status_line()
            .update_cache(key);
        core.with_registry_mut(|registry| registry.index_session(key));
        core.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("newly registered session disappeared");
            crate::log_debug!(
                "new session {} ${}",
                LogBytes::new(session.name()),
                session
                    .id()
                    .get()
            );
        });
        let creation_time = SessionTime::now();
        core.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .expect("newly registered session disappeared")
                .record_creation_time(creation_time);
        });
        self.update_activity(key, Some(creation_time));
        key
    }
}

impl Sessions<'_> {
    pub(crate) fn pin(&self, key: SessionKey, source: &[u8]) {
        let references = self
            .core
            .with_registry_mut(|registry| registry.pin_session(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin session"));
        self.core
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .expect("pinned session disappeared");
                crate::log_debug!(
                    "session_add_ref: {} {}, now {}",
                    LogBytes::new(session.name()),
                    LogBytes(source),
                    references
                );
            });
    }

    pub(crate) fn unpin(&self, key: SessionKey, source: &[u8]) {
        let references = self
            .core
            .with_registry_mut(|registry| registry.unpin_session(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to unpin session"));
        self.core
            .with_registry(|registry| {
                let session = registry
                    .session(key)
                    .expect("unpinned session disappeared");
                crate::log_debug!(
                    "session_remove_ref: {} {}, now {}",
                    LogBytes::new(session.name()),
                    LogBytes(source),
                    references
                );
            });
        if references == 0 {
            self.core
                .defer_free(DeferredFree::Session(key));
        }
    }

    /// Rechecks pins at the turn boundary and drops the owner outside the registry borrow.
    pub(crate) fn reclaim(&self, key: SessionKey) {
        let logging = crate::app::log::log_enabled();
        let entry = self
            .core
            .with_registry(|registry| {
                let session = registry.session(key)?;
                let references = registry
                    .session_pins(key)
                    .expect("session pin entry disappeared");
                let name = if logging {
                    Some(
                        session
                            .name()
                            .to_owned(),
                    )
                } else {
                    None
                };
                Some((references, name))
            });
        let Some((references, name)) = entry else {
            return;
        };
        if let Some(name) = name {
            crate::log_debug!("session {} freed ({} references)", LogBytes(&name), references);
        }
        if references != 0 {
            return;
        }
        let owner = self
            .core
            .with_registry_mut(|registry| registry.remove_session(key))
            .expect("session registry entry disappeared before final free");
        drop(owner);
    }

    /// Detaches session relationships and releases its initial pin; storage is reclaimed later.
    pub(crate) fn destroy(&self, key: SessionKey, notify: bool, source: &'static str) {
        let core = self.core;
        let has_current = core.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("destroyed session disappeared");
            crate::log_debug!("session {} destroyed ({})", LogBytes::new(session.name()), source);
            session
                .current_key()
                .is_some()
        });
        if !has_current {
            return;
        }
        core.remove_deadline_owner(DeadlineOwner::Session(key));
        core.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .expect("destroyed session disappeared")
                .assign_current(None);
        });
        core.with_registry_mut(|registry| registry.detach_session_indices(key));
        if notify {
            // The detached session has no current target; retain only the session payload, as before.
            let mut payload = NotificationData::new();
            payload.set_session_key(core, b"session", key);
            core.events()
                .fire(Notification::SessionClosed(payload));
        }
        SessionGroups::new(core).remove(key);
        core.with_registry_mut(|registry| {
            let session = registry
                .session_mut(key)
                .expect("destroyed session disappeared");
            let history = std::mem::take(session.last_windows_mut());
            for link in history {
                registry
                    .winlink_mut(link)
                    .expect("history link disappeared")
                    .clear_visited();
            }
        });
        while let Some(link) = core.with_registry(|registry| {
            registry
                .session(key)
                .expect("destroyed session disappeared")
                .winlink_keys()
                .next()
        }) {
            let payload = NotificationData::for_winlink_key(core, link);
            core.events()
                .fire(Notification::WindowUnlinked(payload));
            core.windows()
                .remove_link(link, None);
        }
        self.unpin(key, b"session_destroy");
    }
}

impl Sessions<'_> {
    /// Dispatches only live, attached session lock owners.
    pub(crate) fn handle_deadline(&self, due: DueDeadline) {
        let DeadlineOwner::Session(key) = due.owner else {
            return;
        };
        if due.kind != DeadlineKind::SessionLock {
            return;
        }
        let is_attached = self
            .core
            .with_registry(|registry| {
                let Some(session) = registry.session(key) else {
                    return false;
                };
                if session.attached() == 0 {
                    return false;
                }
                crate::log_debug!(
                    "session {} locked, activity time {}",
                    LogBytes::new(session.name()),
                    session
                        .activity_time()
                        .as_second()
                );
                true
            });
        if !is_attached {
            return;
        }
        crate::app::server_actions::ServerActions::new(self.core).lock_session(key);
        WindowResizes::new(self.core).recalculate_all(false);
    }
}

impl Sessions<'_> {
    pub(crate) fn find(&self, name: &[u8]) -> Option<SessionKey> {
        self.core
            .with_registry(|registry| registry.session_key_by_name(c_string_bytes(name)))
    }

    pub(crate) fn find_by_id(&self, id: crate::mux::SessionId) -> Option<SessionKey> {
        self.core
            .with_registry(|registry| registry.session_key_by_id(id))
    }

    pub(crate) fn attach(&self, key: SessionKey, window: WindowKey, index: i32) -> Result<WinLinkKey> {
        let link_key = self
            .core
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(key, index)
            })
            .ok_or(MuxError::WinLinkIndexInUse {
                index,
                format: WinLinkIndexFormat::Label,
            })?;
        self.core
            .windows()
            .set_link_window(link_key, window);
        let payload = NotificationData::for_winlink_key(self.core, link_key);
        self.core
            .events()
            .fire(Notification::WindowLinked(payload));
        SessionGroups::new(self.core).synchronize_from(key);
        Ok(link_key)
    }

    pub(crate) fn detach(&self, key: SessionKey, link: WinLinkKey) -> bool {
        let is_current = self
            .core
            .with_registry(|registry| {
                registry
                    .session(key)
                    .expect("link owner disappeared")
                    .current_key()
                    == Some(link)
            });
        if is_current
            && self.last(key) != WindowSelection::Changed
            && self.previous(key, false) != WindowSelection::Changed
        {
            self.next(key, false);
        }
        self.core
            .with_registry_mut(|registry| {
                registry
                    .winlink_mut(link)
                    .expect("detached link disappeared")
                    .clear_alerts();
            });
        let payload = NotificationData::for_winlink_key(self.core, link);
        self.core
            .events()
            .fire(Notification::WindowUnlinked(payload));
        self.core
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .remove_history(key, link)
            });
        self.core
            .windows()
            .remove_link(link, None);
        SessionGroups::new(self.core).synchronize_from(key);
        self.core
            .with_registry(|registry| {
                registry
                    .session(key)
                    .expect("link owner disappeared")
                    .windows()
                    .is_empty()
            })
    }

    pub(crate) fn next(&self, key: SessionKey, alerts_only: bool) -> WindowSelection {
        let link = self
            .core
            .with_registry(|registry| SessionRecords::new(registry).adjacent_winlink(key, true, alerts_only));
        self.set_current(key, link)
    }

    pub(crate) fn previous(&self, key: SessionKey, alerts_only: bool) -> WindowSelection {
        let link = self
            .core
            .with_registry(|registry| SessionRecords::new(registry).adjacent_winlink(key, false, alerts_only));
        self.set_current(key, link)
    }

    pub(crate) fn select(&self, key: SessionKey, index: i32) -> WindowSelection {
        let link = self
            .core
            .with_registry(|registry| {
                registry
                    .session(key)
                    .expect("selected session disappeared")
                    .winlink_at_index(index)
            });
        self.set_current(key, link)
    }

    pub(crate) fn last(&self, key: SessionKey) -> WindowSelection {
        let link = self
            .core
            .with_registry(|registry| {
                SessionRecords::new(registry)
                    .last_link(key)
                    .and_then(|link| link.key())
            });
        self.set_current(key, link)
    }

    pub(crate) fn set_current(&self, key: SessionKey, link: Option<WinLinkKey>) -> WindowSelection {
        let previous = match self
            .core
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .set_current_winlink(key, link)
            }) {
            CurrentLinkChange::Missing => return WindowSelection::Missing,
            CurrentLinkChange::Unchanged => return WindowSelection::Unchanged,
            CurrentLinkChange::Changed(previous) => previous,
        };
        let link = link.expect("changed selection has no link");
        let (focus_window, previous_window) = self
            .core
            .with_registry(|registry| {
                let window = registry
                    .winlink(link)
                    .expect("selected link disappeared")
                    .window_key();
                let previous = previous.map(|key| {
                    registry
                        .winlink(key)
                        .expect("previous link disappeared")
                        .window_key()
                });
                (window, previous)
            });
        let focus_events = self
            .core
            .options(OptionOwner::Global)
            .number(b"focus-events")
            != 0;
        let windows = self
            .core
            .windows();
        if focus_events {
            if let Some(previous) = previous_window {
                windows.update_focus(previous);
            }
            windows.update_focus(focus_window);
        }
        windows.clear_link_flags(link);
        let window = self
            .core
            .with_registry(|registry| {
                registry
                    .winlink(link)
                    .expect("selected link disappeared")
                    .window_key()
                    .expect("activity window key")
            });
        windows.update_activity(window);
        windows.update_offset(window);

        let mut event_payload = NotificationData::new();
        let mut target = FindState::default();
        target.fill_from_winlink(self.core, link, FindFlags::empty());
        event_payload.set_target_keys(self.core, &target);
        event_payload.set_session_key(self.core, b"session", key);
        let (window, index, old) = self
            .core
            .with_registry(|registry| {
                let winlink = registry
                    .winlink(link)
                    .expect("selected link disappeared");
                let window = winlink
                    .window_key()
                    .expect("event window key");
                let old = previous.map(|key| {
                    let winlink = registry
                        .winlink(key)
                        .expect("previous link disappeared");
                    (
                        winlink
                            .window_key()
                            .expect("event window key"),
                        winlink.index(),
                    )
                });
                (window, winlink.index(), old)
            });
        event_payload.set_window_key(self.core, b"window", window);
        event_payload.set_window_key(self.core, b"new_window", window);
        event_payload.set_int(b"window_index", index);
        event_payload.set_int(b"new_window_index", index);
        if let Some((window, index)) = old {
            event_payload.set_window_key(self.core, b"old_window", window);
            event_payload.set_int(b"old_window_index", index);
        }
        Events::new(self.core).fire(Notification::SessionWindowChanged(event_payload));
        WindowSelection::Changed
    }

    pub(crate) fn theme_changed(&self, key: SessionKey) {
        self.core
            .with_registry_mut(|registry| {
                let links = registry
                    .session_winlink_keys(key)
                    .expect("theme session disappeared");
                for link in links {
                    let window = registry
                        .winlink(link)
                        .expect("session link disappeared")
                        .window_key()
                        .expect("linked window missing");
                    let panes = registry
                        .window_pane_keys(window)
                        .expect("linked window disappeared");
                    for key in panes {
                        registry
                            .pane_mut(key)
                            .expect("window pane disappeared")
                            .insert_flags(PaneFlags::THEMECHANGED);
                    }
                }
            });
    }

    pub(crate) fn update_history(&self, key: SessionKey) {
        let history_limit = option_number(self.core, OptionOwner::Session(key), b"history-limit") as u32;
        self.core
            .with_registry_mut(|registry| {
                let links = registry
                    .session_winlink_keys(key)
                    .expect("history session disappeared");
                for link in links {
                    let window = registry
                        .winlink(link)
                        .expect("session link disappeared")
                        .window_key()
                        .expect("linked window missing");
                    let panes = registry
                        .window_pane_keys(window)
                        .expect("linked window disappeared");
                    for key in panes {
                        let pane = registry
                            .pane_mut(key)
                            .expect("window pane disappeared");
                        let pane_id = pane
                            .id()
                            .get();
                        let grid = pane
                            .base_mut()
                            .grid_mut();
                        let old_history_size = grid.history_size();
                        grid.set_history_limit(history_limit);
                        grid.collect_history(true);
                        if grid.history_size() != old_history_size {
                            crate::log_debug!(
                                "session_update_history: %{} {} -> {}",
                                pane_id,
                                old_history_size,
                                grid.history_size()
                            );
                        }
                    }
                }
            });
    }

    pub(crate) fn renumber_windows(&self, key: SessionKey) {
        let new_index = option_number(self.core, OptionOwner::Session(key), b"base-index") as i32;
        let mut old_windows = self
            .core
            .with_registry_mut(|registry| {
                std::mem::take(
                    registry
                        .session_mut(key)
                        .expect("renumbered session disappeared")
                        .windows_mut(),
                )
            });
        let mut marked_index = None;
        let mut current_index = 0;
        for (next_index, &old_key) in (new_index..).zip(old_windows.values()) {
            let (window, alert_flags, is_current) = self
                .core
                .with_registry(|registry| {
                    let old = registry
                        .winlink(old_key)
                        .expect("renumbered link disappeared");
                    let session = registry
                        .session(key)
                        .expect("renumbered session disappeared");
                    (
                        old.window_key()
                            .expect("linked window key"),
                        old.flags() & WinLinkFlags::ALERTS,
                        session.current_key() == Some(old_key),
                    )
                });
            let new_key = self
                .core
                .with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(key, next_index)
                })
                .expect("renumbered link index is free");
            self.core
                .windows()
                .set_link_window(new_key, window);
            let index = self
                .core
                .with_registry_mut(|registry| {
                    let link = registry
                        .winlink_mut(new_key)
                        .expect("new link disappeared");
                    link.add_alerts(alert_flags);
                    link.index()
                });
            if self
                .core
                .server_state()
                .marked_pane()
                .winlink_key()
                == Some(old_key)
            {
                marked_index = Some(index)
            }
            if is_current {
                current_index = index
            }
        }
        self.core
            .with_registry_mut(|registry| {
                let history = std::mem::take(
                    registry
                        .session_mut(key)
                        .expect("renumbered session disappeared")
                        .last_windows_mut(),
                );
                for old_key in history {
                    let old = registry
                        .winlink_mut(old_key)
                        .expect("history link disappeared");
                    old.clear_visited();
                    let window_key = old
                        .window_key()
                        .expect("history link has no window");
                    let session = registry
                        .session(key)
                        .expect("renumbered session disappeared");
                    let replacement = registry
                        .winlinks()
                        .winlink_by_window(session.windows(), window_key);
                    if let Some(replacement) = replacement {
                        registry
                            .session_mut(key)
                            .expect("renumbered session disappeared")
                            .last_windows_mut()
                            .push(replacement);
                        registry
                            .winlink_mut(replacement)
                            .expect("replacement link disappeared")
                            .mark_visited();
                    }
                }
            });
        if let Some(index) = marked_index {
            let marked = self
                .core
                .with_registry(|registry| {
                    let session = registry
                        .session(key)
                        .expect("renumbered session disappeared");
                    let marked = session.winlink_at_index(index);
                    self.core
                        .server_state()
                        .update_marked_pane(|state| {
                            state.set_winlink(marked.and_then(|key| registry.winlink(key)))
                        });
                    marked
                });
            if marked.is_none() {
                self.core
                    .server_state()
                    .clear_marked()
            }
        }
        self.core
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .expect("renumbered session disappeared");
                session.set_current_key(session.winlink_at_index(current_index));
            });
        while let Some(&old_key) = old_windows
            .values()
            .next()
        {
            self.core
                .windows()
                .remove_link(old_key, Some(&mut old_windows));
        }
    }

    /// Uses the supplied sampling point, or samples now, then resynchronizes the session lock.
    pub(crate) fn update_activity(&self, key: SessionKey, source_time: Option<SessionTime>) {
        let activity_time = source_time.unwrap_or_else(SessionTime::now);
        let logging = crate::app::log::log_enabled();
        let log_data = self
            .core
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .expect("active session disappeared");
                session.touch_activity(activity_time);
                if logging {
                    Some((
                        session.id(),
                        session
                            .name()
                            .to_owned(),
                    ))
                } else {
                    None
                }
            });
        if let Some((id, name)) = log_data {
            crate::log_debug!(
                "session ${} {} activity {}.{:06}",
                id.get(),
                LogBytes(&name),
                activity_time.as_second(),
                activity_time.subsec_microsecond(),
            );
        }
        let lock_after_seconds = option_number(self.core, OptionOwner::Session(key), b"lock-after-time") as u64;
        self.sync_lock(key, lock_after_seconds);
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    /// Registers unindexed session storage with the requested keep-alive pins.
    pub(crate) fn register_session(core: &CoreState, id: u32, name: &[u8], pins: usize) -> SessionKey {
        let owner = Box::new(Session::create(
            SessionInit {
                prefix: None,
                name: None,
                cwd: None,
                environment: Box::default(),
                options: Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION))),
                termios: None,
            },
            crate::mux::SessionId::new(id),
            BString::from(name),
            SessionTime::default(),
        ));
        core.with_registry_mut(|registry| {
            let key = registry.insert_session(owner);
            registry
                .session_mut(key)
                .expect("new test session disappeared")
                .bind_key(key);
            let mut current = registry
                .session_pins(key)
                .expect("new test session disappeared");
            while current < pins {
                current = registry
                    .pin_session(key)
                    .expect("failed to pin test session");
            }
            while current > pins {
                current = registry
                    .unpin_session(key)
                    .expect("failed to unpin test session");
            }
            key
        })
    }
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use tokio::time::Instant;

    use crate::app::server::tests::message::global_options_guard;
    use crate::config::options::OptionStore;
    use crate::mux::session::tests::{RegisteredSession, insert_session};
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, Deadlines};
    use crate::runtime::slots::GenerationalKey;

    use super::*;

    fn session_init() -> SessionInit<'static> {
        let mut options = Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION)));
        options.set_number(b"status", 2);
        options.set_number(b"status-position", 1);
        options.set_number(b"lock-after-time", 0);
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        }
    }

    mod creation_inputs {
        use super::*;

        /// Given one role root, when sessions are created, then each keeps a distinct increasing lock order.
        #[test]
        fn session_creation_allocates_distinct_lock_orders() {
            // Given
            let core = crate::app::core::test_support::test_core();

            // When
            let first = core
                .sessions()
                .create(session_init());
            let second = core
                .sessions()
                .create(session_init());

            // Then
            assert_ne!(first, second, "session registrations must remain independent");
            core.with_registry(|registry| {
                let first = registry
                    .session(first)
                    .unwrap();
                let second = registry
                    .session(second)
                    .unwrap();
                let first = first
                    .lock_deadline_order()
                    .unwrap();
                let second = second
                    .lock_deadline_order()
                    .unwrap();
                assert!(first < second, "lock orders: {first:?}, {second:?}");
            });
        }

        /// Given owned environment and local options, when creating a session, then both remain local.
        #[test]
        fn local_components_survive_registration_without_changing_global_state() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut init = session_init();
            init.environment
                .set(b"LOCAL", b"value\xff", true);
            init.options
                .set_string(b"@local", b"option\xfe", false);

            // When
            let key = core
                .sessions()
                .create(init);

            // Then
            core.with_registry(|registry| {
                let session = registry
                    .session(key)
                    .unwrap();
                let local = session
                    .environ()
                    .find(b"LOCAL")
                    .unwrap();
                assert_eq!(local.value(), Some(BString::from(b"value\xff")), "environment bytes");
                assert!(local.is_hidden(), "hidden marker lost");
                assert!(
                    session
                        .options()
                        .get_only(b"@local")
                        .is_some(),
                    "local option lost"
                );
                assert_eq!(session.key(), Some(key), "identity not bound");
                assert_eq!(session.creation_time(), session.activity_time(), "sampling point changed");
                assert_eq!(session.current_key(), None, "creation selected a window");
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "creation added history"
                );
            });
            assert_eq!(
                core.options(OptionOwner::Session(key))
                    .string(b"@local"),
                BString::from(b"option\xfe")
            );
            assert!(
                core.global_environment()
                    .borrow()
                    .find(b"LOCAL")
                    .is_none(),
                "environment escaped its owner"
            );
            assert!(
                core.global_session_options()
                    .borrow()
                    .get_only(b"@local")
                    .is_none(),
                "option escaped its owner"
            );
        }
    }

    mod history_limit {
        use crate::terminal::grid::GridFlags;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given excess pane history, when the session limit shrinks, then collection uses the new limit immediately.
        #[test]
        fn shrinking_collects_oldest_history_under_the_new_limit() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let session = core
                .sessions()
                .find(b"input-fixture")
                .unwrap();
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(fixture.pane())
                    .unwrap();
                let grid = pane
                    .base_mut()
                    .grid_mut();
                grid.set_history_limit(10);
                grid.insert_grid_flags(GridFlags::HISTORY);
                let session = registry
                    .session_mut(session)
                    .unwrap();
                session
                    .options_mut()
                    .set_number(b"history-limit", 1);
            });
            fixture.parse(b"zero\r\none\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix");

            // When
            core.sessions()
                .update_history(session);

            // Then
            core.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                let grid = pane
                    .base()
                    .grid();
                assert_eq!((grid.history_limit(), grid.history_size()), (1, 1));
                assert_eq!(
                    grid.string_cells(0, 0, 20, None, crate::terminal::grid::GridStringFlags::TRIM_SPACES, None),
                    b"one"
                );
                assert_eq!(grid.view_string_cells(0, 0, 20), b"two");
            });
        }
    }

    mod window_contracts {
        use super::*;

        /// Given an occupied index, when attaching again, then the error and original link stay unchanged.
        #[test]
        fn occupied_index_keeps_link() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = core
                .sessions()
                .create(session_init());
            let window = window(&core);
            let original = core
                .sessions()
                .attach(session, window, 3)
                .unwrap();

            // When
            let error = core
                .sessions()
                .attach(session, window, 3)
                .unwrap_err();

            // Then
            assert_eq!(crate::error::Message::message(&error), b"index in use: 3");
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .winlink_at_index(3),
                    Some(original)
                );
            });
        }

        /// A registered empty window with alert monitoring disabled, so selection has no timer effects.
        fn window(core: &CoreState) -> WindowKey {
            let mut options = Box::new(OptionStore::new(Some(crate::config::options::OptionScope::WINDOW)));
            for definition in crate::config::options::OPTIONS_TABLE {
                if definition
                    .scope
                    .contains(crate::config::options::OptionScope::WINDOW)
                {
                    options.set_default(core, definition);
                }
            }
            options.set_number(b"monitor-bell", 0);
            options.set_number(b"monitor-silence", 0);
            options.set_number(b"monitor-activity", 0);
            let orders = (core.new_deadline_order(), core.new_deadline_order(), core.new_deadline_order());
            let window = Box::new(crate::mux::window::Window::create(
                crate::geometry::Size::default(),
                crate::geometry::Size::default(),
                orders,
                options,
                Default::default(),
            ));
            core.with_registry_mut(|registry| {
                let id = registry.allocate_window_id();
                let key = registry.insert_window(window);
                registry
                    .window_mut(key)
                    .unwrap()
                    .bind(id, key);
                registry.index_window(key);
                key
            })
        }

        /// Given no windows, when selection has no target, then the current link and history stay empty.
        #[test]
        fn missing_targets_leave_selection_and_history_empty() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = core
                .sessions()
                .create(session_init());

            // When
            core.sessions()
                .set_current(session, None);
            core.sessions()
                .select(session, 99);
            core.sessions()
                .next(session, false);
            core.sessions()
                .previous(session, false);
            core.sessions()
                .last(session);

            // Then
            core.with_registry(|registry| {
                let session = registry
                    .session(session)
                    .unwrap();
                assert_eq!(session.current_key(), None);
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "missing targets must not add history"
                );
            });
        }

        /// Given one current window with alerts, when selected again or cycled, then no alerts or history change.
        #[test]
        fn unchanged_selection_keeps_alerts_and_history() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let focus_events = crate::config::options::OptionDef::find(b"focus-events").unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, focus_events);
            let session = core
                .sessions()
                .create(session_init());
            let link = core
                .sessions()
                .attach(session, window(&core), 3)
                .unwrap();
            core.sessions()
                .set_current(session, Some(link));
            core.with_registry_mut(|registry| {
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .add_alerts(WinLinkFlags::ALERTS);
            });

            // When
            core.sessions()
                .set_current(session, Some(link));
            core.sessions()
                .select(session, 3);
            core.sessions()
                .next(session, false);
            core.sessions()
                .previous(session, false);
            core.sessions()
                .set_current(session, None);

            // Then
            core.with_registry(|registry| {
                let session = registry
                    .session(session)
                    .unwrap();
                assert_eq!(session.current_key(), Some(link));
                assert!(
                    session
                        .last_windows()
                        .is_empty(),
                    "unchanged selection must not add history"
                );
                assert_eq!(
                    registry
                        .winlink(link)
                        .unwrap()
                        .flags()
                        & WinLinkFlags::ALERTS,
                    WinLinkFlags::ALERTS
                );
            });
        }

        /// Given three links with one alert, when selecting, wrapping and returning to the last link,
        /// then selection outcomes, alert clearing and history follow the existing session rules.
        #[test]
        fn selection_wraps_clears_alerts_and_keeps_last_history() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let focus_events = crate::config::options::OptionDef::find(b"focus-events")
                .expect("focus-events is a known option");
            core.global_options()
                .borrow_mut()
                .set_default(&core, focus_events);
            let session = core
                .sessions()
                .create(session_init());
            let links = [2, 5, 9].map(|index| {
                core.sessions()
                    .attach(session, window(&core), index)
                    .unwrap()
            });
            assert_eq!(
                core.sessions()
                    .last(session),
                WindowSelection::Missing,
                "empty history must fail"
            );
            assert_eq!(
                core.sessions()
                    .select(session, 99),
                WindowSelection::Missing,
                "missing index must fail"
            );

            // When / Then
            assert_eq!(
                core.sessions()
                    .select(session, 9),
                WindowSelection::Changed
            );
            assert_eq!(
                core.sessions()
                    .select(session, 9),
                WindowSelection::Unchanged
            );
            assert_eq!(
                core.sessions()
                    .next(session, true),
                WindowSelection::Missing
            );
            core.with_registry_mut(|registry| {
                registry
                    .winlink_mut(links[1])
                    .unwrap()
                    .add_alerts(WinLinkFlags::ALERTS)
            });
            assert_eq!(
                core.sessions()
                    .next(session, true),
                WindowSelection::Changed
            );
            assert_eq!(
                core.sessions()
                    .last(session),
                WindowSelection::Changed
            );
            assert_eq!(
                core.sessions()
                    .next(session, false),
                WindowSelection::Changed
            );
            assert_eq!(
                core.sessions()
                    .previous(session, false),
                WindowSelection::Changed
            );
            core.with_registry(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .current_key(),
                    Some(links[2])
                );
                assert_eq!(
                    registry
                        .winlink(links[1])
                        .unwrap()
                        .flags()
                        & WinLinkFlags::ALERTS,
                    WinLinkFlags::empty()
                );
            });
        }

        /// Given grouped sessions with sparse indexes and alerts, when synchronized and renumbered,
        /// then both members share windows while selection and alert flags survive renumbering.
        #[test]
        fn group_sync_and_renumber_preserve_windows_selection_and_alerts() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let focus_events = crate::config::options::OptionDef::find(b"focus-events")
                .expect("focus-events is a known option");
            core.global_options()
                .borrow_mut()
                .set_default(&core, focus_events);
            let source = core
                .sessions()
                .create(session_init());
            let member = core
                .sessions()
                .create(session_init());
            // As in new-session, a member already has a current window when it joins the group.
            let initial = core
                .sessions()
                .attach(member, window(&core), 0)
                .unwrap();
            let first = core
                .sessions()
                .attach(source, window(&core), 3)
                .unwrap();
            let second = core
                .sessions()
                .attach(source, window(&core), 8)
                .unwrap();
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(source)
                    .unwrap()
                    .set_current_key(Some(second));
                registry
                    .session_mut(member)
                    .unwrap()
                    .set_current_key(Some(initial));
                registry
                    .session_mut(source)
                    .unwrap()
                    .last_windows_mut()
                    .push(first);
                registry
                    .session_mut(source)
                    .unwrap()
                    .options_mut()
                    .set_number(b"base-index", 1);
                registry
                    .winlink_mut(first)
                    .unwrap()
                    .add_alerts(WinLinkFlags::ALERTS);
                registry
                    .winlink_mut(first)
                    .unwrap()
                    .mark_visited();
            });
            let group = core
                .session_groups()
                .ensure(b"contract-group");
            core.session_groups()
                .add(group, source);
            core.session_groups()
                .add(group, member);

            // When
            core.session_groups()
                .synchronize_to(member);
            core.sessions()
                .renumber_windows(source);

            // Then
            core.with_registry(|registry| {
                let source = registry
                    .session(source)
                    .unwrap();
                let member = registry
                    .session(member)
                    .unwrap();
                assert_eq!(
                    source
                        .windows()
                        .keys()
                        .copied()
                        .collect::<Vec<_>>(),
                    [1, 2]
                );
                assert_eq!(
                    member
                        .windows()
                        .keys()
                        .copied()
                        .collect::<Vec<_>>(),
                    [3, 8]
                );
                assert_eq!(
                    registry
                        .winlink(
                            source
                                .current_key()
                                .unwrap()
                        )
                        .unwrap()
                        .index(),
                    2
                );
                let first = registry
                    .winlink(
                        source
                            .winlink_at_index(1)
                            .unwrap(),
                    )
                    .unwrap();
                assert_eq!(first.flags() & WinLinkFlags::ALERTS, WinLinkFlags::ALERTS);
                assert_eq!(
                    first.window_key(),
                    registry
                        .winlink(
                            member
                                .winlink_at_index(3)
                                .unwrap()
                        )
                        .unwrap()
                        .window_key()
                );
                assert_eq!(
                    registry
                        .winlink(
                            source
                                .last_link_key()
                                .unwrap()
                        )
                        .unwrap()
                        .index(),
                    1
                );
            });
        }
    }

    mod lock_boundaries {
        use super::*;

        /// Given an attached session, when locking is disabled, then activity preserves the supplied sample
        /// without leaving a lock registration behind.
        #[test]
        fn disabled_lock_keeps_the_activity_sample_without_a_deadline() {
            // Given
            let core = CoreState::new();
            let key = core
                .sessions()
                .create(session_init());
            core.with_registry_mut(|registry| {
                registry
                    .session_mut(key)
                    .unwrap()
                    .note_attached_client()
            });
            let sample = SessionTime::new(7, 999_999_000).unwrap();

            // When
            core.sessions()
                .update_activity(key, Some(sample));

            // Then
            let activity = core.with_registry(|registry| {
                registry
                    .session(key)
                    .unwrap()
                    .activity_time()
            });
            assert_eq!(activity, sample, "activity {activity:?} differs from sample {sample:?}");
            assert!(
                !core.is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock),
                "disabled lock left an armed deadline for {key:?}"
            );
        }
    }

    #[test]
    fn create_session_preserves_bytes_retries_names_and_shares_the_creation_sample() {
        let core = CoreState::new();
        let mut named = session_init();
        named.name = Some(b"\xff-1\0ignored");
        let first = core
            .sessions()
            .create(named);
        let mut generated = session_init();
        generated.prefix = Some(b"\xff\0ignored");
        generated.cwd = Some(b"/tmp/\xff\0ignored");
        let second = core
            .sessions()
            .create(generated);
        let third = core
            .sessions()
            .create(session_init());
        core.with_registry(|registry| {
            let first_session = registry
                .session(first)
                .unwrap();
            let second_session = registry
                .session(second)
                .unwrap();
            let third_session = registry
                .session(third)
                .unwrap();
            assert_eq!(
                first_session
                    .id()
                    .get(),
                0
            );
            assert_eq!(
                second_session
                    .id()
                    .get(),
                2
            );
            assert_eq!(second_session.name(), b"\xff-2");
            assert_eq!(second_session.cwd(), Some(bstr::BStr::new(b"/tmp/\xff")));
            assert_eq!((second_session.status_lines(), second_session.status_at()), (2, 1));
            assert_eq!(second_session.creation_time(), second_session.activity_time());
            assert!(
                second_session
                    .tio()
                    .is_none()
            );
            assert_eq!(registry.session_key_by_name(b"\xff-1"), Some(first));
            assert_eq!(registry.session_key_by_name(b"\xff-2"), Some(second));
            assert_eq!(third_session.name(), b"3");
            assert_eq!(registry.session_pins(second), Some(1));
        });
    }

    #[test]
    fn activity_uses_supplied_or_current_time_and_resynchronizes_lock_options() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = CoreState::new();
        let mut init = session_init();
        init.options
            .set_number(b"lock-after-time", 30);
        let key = core
            .sessions()
            .create(init);
        core.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .note_attached_client()
        });
        let supplied = SessionTime::new(123, 456_000).unwrap();
        core.sessions()
            .update_activity(key, Some(supplied));
        assert!(core.is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock));
        core.with_registry(|registry| {
            assert_eq!(
                registry
                    .session(key)
                    .unwrap()
                    .activity_time(),
                supplied
            )
        });

        core.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .options_mut()
                .set_number(b"lock-after-time", 0);
        });
        let before = SessionTime::now();
        core.sessions()
            .update_activity(key, None);
        let after = SessionTime::now();
        core.with_registry(|registry| {
            let session = registry
                .session(key)
                .unwrap();
            assert!(before <= session.activity_time() && session.activity_time() <= after);
        });
        assert!(!core.is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock));
    }

    #[test]
    fn destroy_without_a_current_link_keeps_the_existing_early_return() {
        let core = CoreState::new();
        let key = core
            .sessions()
            .create(session_init());
        core.sessions()
            .destroy(key, true, "test");
        core.sessions()
            .destroy(key, false, "test");
        core.with_registry(|registry| {
            let session = registry
                .session(key)
                .unwrap();
            assert_eq!(registry.session_key_by_name(session.name()), Some(key));
            assert_eq!(registry.session_pins(key), Some(1));
        });
    }

    #[test]
    fn lock_deadline_rearm_reuses_rank_and_one_registration() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let core = fixture.core();
        let order = core.with_registry(|registry| {
            registry
                .session(fixture.key())
                .unwrap()
                .lock_deadline_order()
        });
        core.sessions()
            .sync_lock(fixture.key(), 30);
        assert!(fixture.is_armed());
        core.sessions()
            .sync_lock(fixture.key(), 60);
        assert!(fixture.is_armed());
        core.with_registry(|registry| {
            assert_eq!(
                registry
                    .session(fixture.key())
                    .unwrap()
                    .lock_deadline_order(),
                order
            )
        });
        assert_eq!(core.remove_deadline_owner(fixture.owner()), 1);
    }

    #[test]
    fn lock_deadline_disarms_when_session_is_detached_or_disabled() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);

        let core = fixture.core();
        core.sessions()
            .sync_lock(fixture.key(), 30);
        core.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key())
                .unwrap()
                .reset_attached()
        });
        core.sessions()
            .sync_lock(fixture.key(), 30);
        assert!(!fixture.is_armed());

        core.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key())
                .unwrap()
                .note_attached_client()
        });
        core.sessions()
            .sync_lock(fixture.key(), 30);
        core.sessions()
            .sync_lock(fixture.key(), 0);
        assert!(!fixture.is_armed());
    }

    #[test]
    fn session_owner_removal_drops_armed_lock_deadline() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);

        fixture
            .core()
            .sessions()
            .sync_lock(fixture.key(), 30);
        assert!(fixture.is_armed());
        fixture
            .core()
            .remove_deadline_owner(fixture.owner());
        assert!(!fixture.is_armed());
    }

    #[test]
    fn session_deadline_ignores_other_owners_kinds_and_detached_sessions() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let core = CoreState::new();
        let key = core
            .sessions()
            .create(session_init());
        let order = core.with_registry(|registry| {
            registry
                .session(key)
                .unwrap()
                .lock_deadline_order()
                .unwrap()
        });
        let owner = DeadlineOwner::Session(key);
        let revision = core.arm(owner, DeadlineKind::SessionLock, order, Instant::now());
        let due = DueDeadline {
            owner,
            kind: DeadlineKind::SessionLock,
            revision,
        };
        core.sessions()
            .handle_deadline(DueDeadline {
                owner: DeadlineOwner::Role,
                ..due
            });
        core.sessions()
            .handle_deadline(DueDeadline {
                kind: DeadlineKind::ServerTidy,
                ..due
            });
        core.sessions()
            .handle_deadline(due);
        assert!(core.is_armed(owner, DeadlineKind::SessionLock));
        core.with_registry(|registry| {
            assert_eq!(
                registry
                    .session(key)
                    .unwrap()
                    .attached(),
                0
            )
        });
    }

    #[test]
    fn stale_session_slot_deadline_does_not_resolve_or_dispatch() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let old_key = fixture.key();
        let core = fixture.core();
        let old_order = core.with_registry(|registry| {
            registry
                .session(old_key)
                .unwrap()
                .lock_deadline_order()
                .unwrap()
        });
        let now = Instant::now();
        let mut deadlines = Deadlines::default();
        deadlines.register(DeadlineOwner::Session(old_key), DeadlineKind::SessionLock, old_order, now);
        let cutoff = deadlines.revision_cutoff();
        let due = deadlines
            .pop_due(now, cutoff)
            .unwrap();

        let old_owner = core
            .with_registry_mut(|registry| registry.remove_session(old_key))
            .unwrap();
        drop(old_owner);
        let replacement_key = insert_session(core, 1);
        assert_eq!(replacement_key.slot(), old_key.slot());
        assert_ne!(replacement_key.generation(), old_key.generation());

        assert!(core.with_registry(|registry| {
            registry
                .session(old_key)
                .is_none()
        }));
        core.sessions()
            .handle_deadline(due);

        let owner = core
            .with_registry_mut(|registry| registry.remove_session(replacement_key))
            .unwrap();
        drop(owner);
    }

    #[test]
    fn deferred_free_rechecks_references_before_removing_registry_owner() {
        let _options = global_options_guard();
        let fixture = RegisteredSession::new(0);
        fixture
            .core()
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(fixture.key())
                    .unwrap();
                session.rename(BString::from(b"deferred-test"));
                *session.options_mut() = OptionStore::new(Some(crate::config::options::OptionScope::SESSION));
            });
        let sessions = Sessions::new(fixture.core());
        sessions.pin(fixture.key(), b"test");
        sessions.reclaim(fixture.key());
        assert!(
            fixture
                .core()
                .with_registry(|registry| registry
                    .session(fixture.key())
                    .is_some()),
            "pinned session {:?} was reclaimed",
            fixture.key()
        );

        sessions.unpin(fixture.key(), b"test");
        sessions.reclaim(fixture.key());
        assert!(
            fixture
                .core()
                .with_registry(|registry| registry
                    .session(fixture.key())
                    .is_none()),
            "unpinned session {:?} was retained",
            fixture.key()
        );
        sessions.reclaim(fixture.key());
    }
}
