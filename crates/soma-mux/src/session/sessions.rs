use std::mem;
use std::time::Duration;

use bstr::BString;
use rustix::termios::Termios;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_emulator::pane_screens;
use soma_kernel::deferred_free::DeferredFree;
use soma_kernel::environment::environment::Environment;
use soma_kernel::error::{MuxError, Result, WinLinkIndexFormat};
use soma_kernel::model_key::{SessionKey, WinLinkKey, WindowKey};
use soma_kernel::mux_id;
use soma_kernel::sort::SortCriteria;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::log_enabled;
use soma_text::c_string::c_string_bytes;
use tokio::time::Instant;

use super::session::{Session, SessionTime};
use crate::model_registry::ModelRegistry;
use crate::mux_borrow::MuxBorrow;
use crate::options::option_views::OptionViews;
use crate::sort::sort_get_sessions;
use crate::window::flags::WinLinkFlags;
use crate::window::links::{CurrentLinkChange, WinLinkMap};
use crate::window::windows::Windows;

/// Session data steps over live mux segments; registry borrows end before effects.
/// A borrowed facade for `session.c` creation, pins, link and selection data steps, and option
/// propagation; the notifying use cases are in `server::session_links`. Owning session storage and
/// keep-alive pins remain in the registry.
#[derive(Clone, Copy)]
pub struct Sessions<'a> {
    input: MuxBorrow<'a>,
}

/// Whether a requested window exists and changes the session's selection.
/// Typed result of `session_set_current()` and its callers: missing and unchanged
/// selections leave history, focus, alerts, and notifications untouched.
#[derive(Debug, PartialEq, Eq)]
pub enum WindowSelection {
    /// No window link was available for the requested selection.
    Missing,
    /// The requested link was already current, so selection effects were skipped.
    Unchanged,
    /// A different link became current and its selection effects were applied.
    Changed,
}

/// Owned inputs for creating a session; byte strings retain the legacy NUL boundary.
/// Mirrors the arguments of `session_create()`: environment, options, and termios
/// transfer into the new owner, while prefix/name/cwd slices are copied during creation.
pub struct SessionInit<'a> {
    /// Optional prefix for generated names of the form `prefix-id`; ignored for an explicit name.
    pub prefix: Option<&'a [u8]>,
    /// Explicit session-name bytes, or `None` to generate a collision-free name from the allocated ID.
    pub name: Option<&'a [u8]>,
    /// Initial child working-directory bytes, copied into the session when present.
    pub cwd: Option<&'a [u8]>,
    /// Child-environment overlay transferred into the new session owner.
    pub environment: Box<Environment>,
    /// Session-local option storage transferred into the new session owner.
    pub options: Box<OptionStore>,
    /// Optional terminal settings retained for subsequently spawned panes.
    pub termios: Option<Termios>,
}

/// Replacement indexes remembered while old links still identify selection and the marked target.
/// Used only during `session_renumber_windows()`; neither index retains a link or changes the mark.
pub struct RenumberedSelection {
    /// Absent when the marked link does not belong to the replaced map.
    marked_index: Option<i32>,
    /// Preserves C's zero-index lookup when no old link was current.
    current_index: i32,
}

impl<'a> Sessions<'a> {
    /// Borrows live session data without acquiring a keep-alive pin.
    pub fn new(input: MuxBorrow<'a>) -> Self {
        Self {
            input,
        }
    }

    /// Replaces the registered session's inactivity-lock deadline from the current instant.
    /// Implements the timer portion of `session_update_activity()`; disarms first,
    /// then arms only for attached sessions and a nonzero delay using their stable order.
    pub(crate) fn sync_lock(&self, key: SessionKey, lock_after_seconds: u64) {
        let input = self.input;
        let owner = DeadlineOwner::Session(key);
        input
            .deadlines()
            .disarm(owner, DeadlineKind::SessionLock);
        let (attached, order) = input.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("registered session disappeared");
            (session.attached(), session.lock_deadline_order())
        });
        if attached == 0 || lock_after_seconds == 0 {
            return;
        }
        let order = order.expect("registered session has no deadline order");
        input
            .deadlines()
            .arm(
                owner,
                DeadlineKind::SessionLock,
                order,
                Instant::now() + Duration::from_secs(lock_after_seconds),
            );
    }
    /// Registers session storage and issues its key before status initialization and public indexing.
    /// Port of `session_create()`; explicit names must be checked for uniqueness by
    /// the caller, while generated names skip collisions. Transfers local inputs,
    /// binding an initial keep-alive pin and lock order. The caller must update status
    /// before `finish_session_creation` publishes the session. No window is created.
    pub fn register_session(&self, init: SessionInit<'_>) -> SessionKey {
        let input = self.input;
        let lock_order = input
            .deadlines()
            .new_deadline_order();
        // Step 1: preserve the ID allocation and generated-name collision order.
        let (id, name) = if let Some(name) = init.name {
            let name = BString::from(c_string_bytes(name));
            (input.with_registry_mut(|registry| registry.allocate_session_id()), name)
        } else {
            loop {
                let id = input.with_registry_mut(|registry| registry.allocate_session_id());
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
                if input.with_registry(|registry| {
                    registry
                        .session_key_by_name(&name)
                        .is_none()
                }) {
                    break (id, name);
                }
            }
        };
        // Step 2: bind storage without publishing its name or sampling creation time yet.
        let mut owner = Session::create(init, id, name, SessionTime::default());
        owner.initialize_lock(lock_order);
        input.with_registry_mut(|registry| {
            let key = registry.insert_session(owner);
            registry
                .session_mut(key)
                .expect("newly registered session disappeared")
                .bind_key(key);
            key
        })
    }

    /// Publishes a status-initialized session, then records its shared creation/activity sample.
    /// Port of the tail of `session_create()`; the caller must initialize the cache before indexing.
    pub fn finish_session_creation(&self, key: SessionKey) {
        let input = self.input;
        // Step 1: publish the name and ID only after the caller has updated status.
        input.with_registry_mut(|registry| registry.index_session(key));
        input.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("newly registered session disappeared");
            soma_platform::log_debug!(
                "new session {} ${}",
                LogBytes::new(session.name()),
                session
                    .id()
                    .get()
            );
        });
        // Step 2: creation and initial activity retain the original single sampling point.
        let creation_time = SessionTime::now();
        input.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .expect("newly registered session disappeared")
                .record_creation_time(creation_time);
        });
        self.update_activity(key, Some(creation_time));
    }
    /// Retains registered session storage across later turns and logs the ownership source.
    /// Port of `session_add_ref()`; every pin must be paired with an unpin. Missing
    /// storage or pin overflow is fatal rather than silently losing lifetime protection.
    pub fn pin(&self, key: SessionKey, source: &[u8]) {
        let input = self.input;
        let references = {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
            registry.pin_session(key)
        }
        .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin session"));
        let registry = input
            .mux()
            .borrow_registry();
        let session = registry
            .session(key)
            .expect("pinned session disappeared");
        soma_platform::log_debug!(
            "session_add_ref: {} {}, now {}",
            LogBytes::new(session.name()),
            LogBytes::new(source),
            references
        );
    }

    /// Releases one keep-alive pin and schedules reclamation when the count reaches zero.
    /// Port of `session_remove_ref()`; requires registered storage and a matching
    /// pin. Does not destroy the owner inline; a missing or unbalanced pin is fatal.
    pub fn unpin(&self, key: SessionKey, source: &[u8]) {
        let input = self.input;
        let references = {
            let mut registry = input
                .mux()
                .registry()
                .borrow_mut();
            registry.unpin_session(key)
        }
        .unwrap_or_else(|_| soma_platform::fatalx!("failed to unpin session"));
        {
            let registry = input
                .mux()
                .borrow_registry();
            let session = registry
                .session(key)
                .expect("unpinned session disappeared");
            soma_platform::log_debug!(
                "session_remove_ref: {} {}, now {}",
                LogBytes::new(session.name()),
                LogBytes::new(source),
                references
            );
        }
        if references == 0 {
            input.defer_free(DeferredFree::Session(key));
        }
    }

    /// Rechecks pins at the turn boundary and transfers the reclaimable owner to its lifecycle use case.
    /// Port of `session_free()`; stale keys or newly acquired pins leave storage untouched.
    pub fn take_reclaimable_session(&self, key: SessionKey) -> Option<Session> {
        let logging = log_enabled();
        let entry = self
            .input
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
        let (references, name) = entry?;
        if let Some(name) = name {
            soma_platform::log_debug!("session {} freed ({} references)", LogBytes::new(&name), references);
        }
        if references != 0 {
            return None;
        }
        let owner = self
            .input
            .with_registry_mut(|registry| registry.remove_session(key))
            .expect("session registry entry disappeared before final free");
        Some(owner)
    }

    /// Retires a destroyed session from its deadlines, current selection and public indexes.
    /// The data preamble of `session_destroy()`; requires registered storage. Returns false and
    /// changes nothing when the session already lacks a current link, i.e. was destroyed before.
    pub fn retire(&self, key: SessionKey, source: &'static str) -> bool {
        let input = self.input;
        let has_current = input.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("destroyed session disappeared");
            soma_platform::log_debug!("session {} destroyed ({})", LogBytes::new(session.name()), source);
            session
                .current_key()
                .is_some()
        });
        if !has_current {
            return false;
        }
        input
            .deadlines()
            .remove_owner(DeadlineOwner::Session(key));
        input.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .expect("destroyed session disappeared")
                .assign_current(None);
            registry.detach_session_indices(key);
        });
        true
    }

    /// Empties the registered session's MRU history, clearing each former entry's visited mark.
    pub fn clear_history(&self, key: SessionKey) {
        self.input
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .expect("session with history disappeared");
                let history = mem::take(session.last_windows_mut());
                for link in history {
                    registry
                        .winlink_mut(link)
                        .expect("history link disappeared")
                        .clear_visited();
                }
            });
    }

    /// Drops one link from the session's MRU history without touching the link itself.
    pub fn remove_history(&self, key: SessionKey, link: WinLinkKey) {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .remove_history(key, link)
            });
    }

    /// Clears a registered link's alert flags, as a link leaving its session does.
    pub fn clear_link_alerts(&self, link: WinLinkKey) {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .winlink_mut(link)
                    .expect("link with alerts disappeared")
                    .clear_alerts();
            });
    }

    /// Detaches the session's whole link map, leaving the links registered for the caller to release.
    pub fn take_links(&self, key: SessionKey) -> WinLinkMap {
        self.input
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .expect("session with links disappeared");
                mem::take(session.windows_mut())
            })
    }
    /// Resolves and logs a live, attached session due for locking, without locking clients or resizing.
    /// Unrelated deadlines, stale keys and unattached sessions produce no lock target.
    pub fn due_lock_session(&self, due: DueDeadline) -> Option<SessionKey> {
        let DeadlineOwner::Session(key) = due.owner else {
            return None;
        };
        if due.kind != DeadlineKind::SessionLock {
            return None;
        }
        self.input
            .with_registry(|registry| {
                let session = registry.session(key)?;
                if session.attached() == 0 {
                    return None;
                }
                soma_platform::log_debug!(
                    "session {} locked, activity time {}",
                    LogBytes::new(session.name()),
                    session
                        .activity_time()
                        .as_second()
                );
                Some(key)
            })
    }
    /// Resolves the name prefix before the first NUL against publicly indexed sessions.
    /// Port of `session_find()`; missing or detached names return `None`.
    pub fn find(&self, name: &[u8]) -> Option<SessionKey> {
        let input = self.input;
        let registry = input
            .mux()
            .borrow_registry();
        registry.session_key_by_name(c_string_bytes(name))
    }

    /// Resolves a public session ID without retaining its owner.
    /// Port of `session_find_by_id()`; absent or detached identities return `None`.
    pub fn find_by_id(&self, id: mux_id::SessionId) -> Option<SessionKey> {
        let input = self.input;
        let registry = input
            .mux()
            .borrow_registry();
        registry.session_key_by_id(id)
    }

    /// Links a live window into a registered session, retaining shared window ownership; publishes nothing.
    /// The link step of `session_attach()`; negative indexes encode a next-free search. Returns
    /// `WinLinkIndexInUse` if no link can be allocated.
    pub fn link_window(&self, key: SessionKey, window: WindowKey, index: i32) -> Result<WinLinkKey> {
        let link_key = self
            .input
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(key, index)
            })
            .ok_or(MuxError::WinLinkIndexInUse {
                index,
                format: WinLinkIndexFormat::Label,
            })?;
        Windows::new(self.input).bind_new_link(link_key, window);
        Ok(link_key)
    }

    /// Commits a requested current link and its MRU history, without focus, alert or notification effects.
    /// The commit step of `session_set_current()`; a supplied link must belong to the registered session.
    pub fn commit_current(&self, key: SessionKey, link: Option<WinLinkKey>) -> CurrentLinkChange {
        self.input
            .with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .set_current_winlink(key, link)
            })
    }

    /// Marks every pane of the registered session's linked windows for theme propagation.
    /// Port of `session_theme_changed()`; links/windows/panes must be live. Shared
    /// windows may be visited repeatedly; this sets flags without dispatching callbacks.
    pub fn theme_changed(&self, key: SessionKey) {
        let input = self.input;
        input.with_registry_mut(|registry| {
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
                    input
                        .screens()
                        .insert_flags(key, pane_screens::ScreenFlags::THEMECHANGED);
                }
            }
        });
    }

    /// Applies the session history limit to linked panes and immediately collects excess history.
    /// Port of `session_update_history()`; the session and all linked owners must be
    /// registered. Mutates base grids, including shared windows, without notification effects.
    pub fn update_history(&self, key: SessionKey) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let history_limit = options
            .at(OptionOwner::Session(key))
            .number(b"history-limit") as u32;
        input.with_registry_and_screens_mut(|registry, screens| {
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
                    let grid = screens
                        .get_mut(key)
                        .expect("window pane screens disappeared")
                        .base_mut()
                        .grid_mut();
                    let old_history_size = grid.history_size();
                    grid.set_history_limit(history_limit);
                    grid.collect_history(true);
                    if grid.history_size() != old_history_size {
                        soma_platform::log_debug!(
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

    /// Recreates consecutive links with alert bits and remembers where current/marked links moved.
    /// Port of the replacement loop in `session_renumber_windows()`; `old_windows` is detached,
    /// its owners remain live, and the caller has checked index capacity. Emits no notifications.
    ///
    /// # Panics
    /// Panics if an old owner disappears or a replacement index is not free.
    pub fn replace_renumbered_links(
        &self,
        key: SessionKey,
        new_index: i32,
        old_windows: &WinLinkMap,
    ) -> RenumberedSelection {
        let input = self.input;
        let mut selection = RenumberedSelection {
            marked_index: None,
            current_index: 0,
        };
        for (next_index, &old_key) in (new_index..=i32::MAX).zip(old_windows.values()) {
            let (window, alert_flags, is_current) = input.with_registry(|registry| {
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
            let new_key = input
                .with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .add_winlink(key, next_index)
                })
                .expect("renumbered link index is free");
            Windows::new(input).bind_new_link(new_key, window);
            let index = input.with_registry_mut(|registry| {
                let link = registry
                    .winlink_mut(new_key)
                    .expect("new link disappeared");
                link.add_alerts(alert_flags);
                link.index()
            });
            let marked = input
                .mux()
                .marked();
            if marked.winlink_key() == Some(old_key) {
                selection.marked_index = Some(index)
            }
            if is_current {
                selection.current_index = index
            }
        }
        selection
    }

    /// Rebuilds MRU order using each old link's window, clearing old visits and marking replacements.
    /// Port of the history loop in `session_renumber_windows()`; both generations of links must exist
    /// within this exclusive registry borrow. Duplicate window links resolve to the first new index.
    ///
    /// # Panics
    /// Panics if the session, an old history link/window, or its replacement disappears.
    pub fn remap_renumbered_history(registry: &mut ModelRegistry, key: SessionKey) {
        let session = registry
            .session_mut(key)
            .expect("renumbered session disappeared");
        let history = mem::take(session.last_windows_mut());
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
            let Some(replacement) = replacement else {
                continue;
            };
            let session = registry
                .session_mut(key)
                .expect("renumbered session disappeared");
            session
                .last_windows_mut()
                .push(replacement);
            registry
                .winlink_mut(replacement)
                .expect("replacement link disappeared")
                .mark_visited();
        }
    }

    /// Repairs the stored mark before selecting the remembered replacement index, without selection effects.
    /// Port of the selection tail in `session_renumber_windows()`; replacement links must already exist.
    /// Only a mark on an old link is updated; its other target fields remain untouched.
    ///
    /// # Panics
    /// Panics if the registered session disappears before selection is restored.
    pub fn restore_renumbered_selection(&self, key: SessionKey, selection: RenumberedSelection) {
        let input = self.input;
        if let Some(index) = selection.marked_index {
            let marked = input.with_registry(|registry| {
                let session = registry
                    .session(key)
                    .expect("renumbered session disappeared");
                let marked = session.winlink_at_index(index);
                input
                    .mux()
                    .update_marked(|state| state.set_winlink(marked.and_then(|key| registry.winlink(key))));
                marked
            });
            if marked.is_none() {
                input
                    .mux()
                    .clear_marked()
            }
        }
        input.with_registry_mut(|registry| {
            let session = registry
                .session_mut(key)
                .expect("renumbered session disappeared");
            session.set_current_key(session.winlink_at_index(selection.current_index));
        });
    }

    /// Uses the supplied sampling point, or samples now, then resynchronizes the session lock.
    /// Port of `session_update_activity()`; requires a registered session. Commits
    /// activity before reading `lock-after-time` and replacing its deadline.
    pub fn update_activity(&self, key: SessionKey, source_time: Option<SessionTime>) {
        let input = self.input;
        let options = OptionViews::new(input.mux(), input.globals());
        let activity_time = source_time.unwrap_or_else(SessionTime::now);
        let logging = log_enabled();
        let log_data = input.with_registry_mut(|registry| {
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
            soma_platform::log_debug!(
                "session ${} {} activity {}.{:06}",
                id.get(),
                LogBytes::new(&name),
                activity_time.as_second(),
                activity_time.subsec_microsecond(),
            );
        }
        let lock_after_seconds = options
            .at(OptionOwner::Session(key))
            .number(b"lock-after-time") as u64;
        self.sync_lock(key, lock_after_seconds);
    }
}

/// Cycles live sessions in the requested sort order, wrapping in either direction.
/// Ports `session_next_session()` and `session_previous_session()`; a sole live
/// session selects itself. Missing or detached input keys return `None`; a live
/// key absent from the sorted snapshot is a fatal invariant violation.
pub fn session_adjacent(
    input: MuxBorrow<'_>,
    key: SessionKey,
    criteria: &SortCriteria,
    forward: bool,
) -> Option<SessionKey> {
    if !input.with_registry(|registry| {
        registry
            .session_records()
            .is_alive(key)
    }) {
        return None;
    }
    let sessions = sort_get_sessions(input.mux(), criteria);
    let index = match sessions
        .iter()
        .position(|&candidate| candidate == key)
    {
        Some(index) => index,
        None => input.with_registry(|registry| {
            let session = registry
                .session(key)
                .expect("indexed session disappeared");
            soma_platform::fatalx!("session {} not found in sorted list", LogBytes::new(session.name()));
        }),
    };
    let adjacent = if forward {
        (index + 1) % sessions.len()
    } else if index == 0 {
        sessions.len() - 1
    } else {
        index - 1
    };
    Some(sessions[adjacent])
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use soma_config::options::option_store::OptionStore;
    use soma_deadline::deadline_kind::DeadlineKind;
    use soma_deadline::deadline_owner::DeadlineOwner;
    use soma_kernel::mux_id::SessionId;

    use super::*;
    use crate::test_fixtures::{MuxFixture, insert_session, register_session, session_init};

    mod sorted_neighbors {
        use soma_kernel::sort::SortOrder;

        use super::*;

        /// Given equal activity times and byte-ordered names, when cycling, then ties, wraps and reverse order agree.
        #[test]
        fn cycling_preserves_ties_wraps_and_detached_membership() {
            // Given
            let fixture = MuxFixture::bare();
            let mux = fixture.mux();
            let names: [&[u8]; 3] = [b"alpha", b"middle", b"z\xff"];
            let keys = names.map(|name| {
                let key = insert_session(mux, 0);
                mux.with_registry_mut(|registry| {
                    let session = registry
                        .session_mut(key)
                        .unwrap();
                    session.rename(BString::from(name));
                    registry.index_session(key);
                });
                key
            });
            let mut criteria = SortCriteria::new(SortOrder::SORT_ACTIVITY, 0, &[]);

            // When / Then
            assert_eq!(session_adjacent(mux, keys[0], &criteria, true), Some(keys[1]), "activity tie");
            assert_eq!(session_adjacent(mux, keys[2], &criteria, true), Some(keys[0]), "forward wrap");
            assert_eq!(session_adjacent(mux, keys[0], &criteria, false), Some(keys[2]), "backward wrap");
            criteria.set_reversed(1);
            assert_eq!(session_adjacent(mux, keys[0], &criteria, true), Some(keys[2]), "reversed order");
            mux.with_registry_mut(|registry| {
                registry.detach_session_indices(keys[1]);
                registry.detach_session_indices(keys[2]);
            });
            assert_eq!(session_adjacent(mux, keys[0], &criteria, true), Some(keys[0]), "single session");
            assert_eq!(session_adjacent(mux, keys[1], &criteria, false), None, "detached session");
        }
    }

    mod id_lookup {
        use super::*;

        /// Given an indexed public ID, when detached, then key lookup excludes the retained session.
        #[test]
        fn numeric_ids_resolve_only_indexed_sessions() {
            // Given
            let fixture = MuxFixture::bare();
            let id = SessionId::new(10);
            let key = register_session(fixture.mux(), id.get(), b"", 0);
            let mux = fixture.mux();
            mux.with_registry_mut(|registry| registry.index_session(key));
            // When / Then
            assert_eq!(Sessions::new(mux).find_by_id(id), Some(key), "indexed public ID");
            assert_eq!(Sessions::new(mux).find_by_id(SessionId::new(11)), None, "missing public ID");
            mux.with_registry_mut(|registry| registry.detach_session_indices(key));
            assert_eq!(Sessions::new(mux).find_by_id(id), None, "detached public ID");
            assert!(
                mux.with_registry(|registry| registry
                    .session(key)
                    .is_some()),
                "still retained"
            );
        }

        /// Given an indexed maximum public ID, when ID text crosses the C NUL boundary,
        /// then the valid prefix resolves and malformed or overflowing IDs do not.
        #[test]
        fn maximum_id_and_nul_boundary_are_preserved() {
            // Given
            let fixture = MuxFixture::bare();
            let key = register_session(fixture.mux(), u32::MAX, b"maximum", 0);
            fixture
                .mux()
                .with_registry_mut(|registry| registry.index_session(key));

            // When / Then
            fixture
                .mux()
                .with_registry(|registry| {
                    for text in [b"$4294967295".as_slice(), b"$4294967295\0ignored"] {
                        assert_eq!(
                            registry
                                .session_records()
                                .key_by_id_text(text),
                            Some(key),
                            "ID text {text:?}"
                        );
                    }
                    for text in [b"$4294967296".as_slice(), b"$", b"4294967295", b"$-1", b"$\xff"] {
                        assert_eq!(
                            registry
                                .session_records()
                                .key_by_id_text(text),
                            None,
                            "invalid ID text {text:?}"
                        );
                    }
                });
        }
    }

    #[test]
    fn keyed_queries_preserve_index_order_alert_wrap_and_detached_current() {
        use soma_kernel::mux_id;

        use crate::test_fixtures;
        let fixture = MuxFixture::bare();
        let session = insert_session(fixture.mux(), 0);
        let (window_key, links) = fixture
            .mux()
            .with_registry_mut(|registry| {
                assert_eq!(
                    registry
                        .session_records()
                        .adjacent_winlink(session, true, false),
                    None
                );
                let window = test_fixtures::window_empty();
                let window_key = registry.insert_window(window);
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .bind(mux_id::WindowId::new(29), window_key);
                let mut links = Vec::new();
                for index in [9, 2, 5] {
                    let key = registry
                        .winlinks_mut()
                        .add_winlink(session, index)
                        .expect("link fixture");
                    links.push(key);
                }
                (window_key, links)
            });
        for &link in &links {
            Windows::new(fixture.mux()).bind_link(link, window_key);
        }
        fixture
            .mux()
            .with_registry_mut(|registry| {
                let [last, first, middle] = links.as_slice() else {
                    unreachable!()
                };
                let owner = registry
                    .session_mut(session)
                    .unwrap();
                owner.set_current_key(Some(*last));
                owner
                    .last_windows_mut()
                    .push(*middle);
                assert_eq!(
                    owner
                        .winlink_keys()
                        .collect::<Vec<_>>(),
                    [*first, *middle, *last]
                );
                assert_eq!(owner.winlink_at_index(5), Some(*middle));
                assert_eq!(owner.winlink_at_index(3), None);
                assert_eq!(owner.next_winlink_key(5), Some(*last));
                assert_eq!(owner.previous_winlink_key(5), Some(*first));
                assert_eq!(
                    registry
                        .session_records()
                        .current(session)
                        .unwrap()
                        .index(),
                    9
                );
                assert_eq!(
                    registry
                        .session_records()
                        .last_link(session)
                        .unwrap()
                        .index(),
                    5
                );
                assert_eq!(
                    registry
                        .session_records()
                        .adjacent_winlink(session, true, false),
                    Some(*first)
                );
                assert_eq!(
                    registry
                        .session_records()
                        .adjacent_winlink(session, false, false),
                    Some(*middle)
                );
                assert_eq!(
                    registry
                        .session_records()
                        .adjacent_winlink(session, true, true),
                    None
                );
                registry
                    .winlink_mut(*middle)
                    .unwrap()
                    .add_alerts(WinLinkFlags::ALERTS);
                assert_eq!(
                    registry
                        .session_records()
                        .adjacent_winlink(session, true, true),
                    Some(*middle)
                );
                assert_eq!(
                    registry
                        .winlinks()
                        .advance_winlink(*last, session, 4, true),
                    *first
                );
                assert_eq!(
                    registry
                        .winlinks()
                        .advance_winlink(*first, session, 4, false),
                    *last
                );
                assert_eq!(
                    registry
                        .winlinks()
                        .advance_winlink(*first, session, -1, true),
                    *first
                );
                assert!(
                    registry
                        .session_records()
                        .has_window(session, window_key)
                );
                let owner = registry
                    .session(session)
                    .unwrap();
                assert_eq!(
                    registry
                        .winlinks()
                        .winlink_by_window(owner.windows(), window_key),
                    Some(*first)
                );
                assert_eq!(
                    registry
                        .winlinks()
                        .winlink_by_window_id(owner.windows(), mux_id::WindowId::new(29)),
                    Some(*first)
                );
                registry
                    .session_mut(session)
                    .unwrap()
                    .windows_mut()
                    .remove(&9);
                assert_eq!(
                    registry
                        .session_records()
                        .current(session)
                        .unwrap()
                        .index(),
                    9
                );
                assert_eq!(
                    registry
                        .session_records()
                        .adjacent_winlink(session, true, false),
                    Some(*first)
                );
                assert_eq!(
                    registry
                        .winlinks_mut()
                        .set_current_winlink(session, None),
                    CurrentLinkChange::Missing
                );
                assert_eq!(
                    registry
                        .winlinks_mut()
                        .set_current_winlink(session, Some(*last)),
                    CurrentLinkChange::Unchanged
                );
                registry
                    .winlink_mut(*middle)
                    .unwrap()
                    .mark_visited();
                assert_eq!(
                    registry
                        .winlinks_mut()
                        .set_current_winlink(session, Some(*first)),
                    CurrentLinkChange::Changed(Some(*last))
                );
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .last_windows(),
                    &[*last, *middle]
                );
                assert_eq!(
                    registry
                        .winlinks_mut()
                        .set_current_winlink(session, Some(*middle)),
                    CurrentLinkChange::Changed(Some(*first))
                );
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .last_windows(),
                    &[*first, *last]
                );
                assert_eq!(
                    registry
                        .winlink(*middle)
                        .unwrap()
                        .flags()
                        & WinLinkFlags::VISITED,
                    WinLinkFlags::empty()
                );
            });
    }

    /// Given byte-indexed sessions, when detaching and renaming, then lookups exclude the old name before reindexing.
    #[test]
    fn name_index_uses_bytes_and_reindexes_before_publishing_a_rename() {
        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        // Given
        let [first_key, second_key] =
            [(10, b"alpha".as_slice()), (11, b"z\xff")].map(|(id, name)| register_session(mux, id, name, 1));
        // When / Then
        assert_eq!(mux.with_registry_mut(|registry| registry.index_session(first_key)), None);
        assert_eq!(mux.with_registry_mut(|registry| registry.index_session(second_key)), None);
        assert_eq!(mux.with_registry(|registry| registry.first_session_key()), Some(first_key));
        assert_eq!(mux.with_registry(|registry| registry.next_session_key(b"alpha")), Some(second_key));
        assert_eq!(Sessions::new(mux).find_by_id(SessionId::new(10)), Some(first_key));
        mux.with_registry(|registry| {
            assert!(
                registry
                    .session_records()
                    .is_alive(first_key)
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$10"),
                Some(first_key)
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"10"),
                None
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$-1"),
                None
            );
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$4294967296"),
                None
            );
        });

        mux.with_registry_mut(|registry| registry.detach_session_indices(first_key));
        assert_eq!(Sessions::new(mux).find_by_id(SessionId::new(10)), None);
        assert!(!mux.with_registry(|registry| {
            registry
                .session_records()
                .is_alive(first_key)
        }));
        assert!(mux.with_registry(|registry| {
            registry
                .session(first_key)
                .is_some()
        }));
        let renamed = b"z\xfe";
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(first_key)
                .unwrap()
                .rename(BString::from(renamed))
        });
        assert_eq!(mux.with_registry_mut(|registry| registry.index_session(first_key)), None);
        assert_eq!(Sessions::new(mux).find(b"alpha"), None);
        assert_eq!(Sessions::new(mux).find(renamed), Some(first_key));
        assert_eq!(mux.with_registry(|registry| registry.next_session_key(renamed)), Some(second_key));
        mux.with_registry_mut(|registry| {
            registry.detach_session_indices(first_key);
            registry.detach_session_indices(second_key);
            drop(registry.remove_session(first_key));
            drop(registry.remove_session(second_key));
        });
    }

    mod history_limit {
        use soma_emulator::grid::grid::{GridFlags, GridStringFlags};

        use crate::session::sessions::Sessions;
        use crate::test_fixtures::MuxFixture;

        /// Given excess pane history, when the session limit shrinks, then collection uses the new limit immediately.
        #[test]
        fn shrinking_collects_oldest_history_under_the_new_limit() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = MuxFixture::new();
            let pane = fixture.linked_pane();
            let mux = fixture.mux();
            let session = Sessions::new(mux)
                .find(b"input-fixture")
                .unwrap();
            mux.with_registry_and_screens_mut(|registry, screens| {
                let pane = screens
                    .get_mut(pane)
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
            fixture.write_base(pane, b"zero\r\none\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix");

            // When
            Sessions::new(mux).update_history(session);

            // Then
            mux.with_registry_and_screens(|_, screens| {
                let pane = screens
                    .get(pane)
                    .unwrap();
                let grid = pane
                    .base()
                    .grid();
                assert_eq!((grid.history_limit(), grid.history_size()), (1, 1));
                assert_eq!(grid.string_cells(0, 0, 20, None, GridStringFlags::TRIM_SPACES, None), b"one");
                assert_eq!(grid.view_string_cells(0, 0, 20), b"two");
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
            let fixture = MuxFixture::bare();
            let key = fixture.session(session_init());
            let mux = fixture.mux();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(key)
                    .unwrap()
                    .note_attached_client()
            });
            let sample = SessionTime::new(7, 999_999_000).unwrap();

            // When
            Sessions::new(mux).update_activity(key, Some(sample));

            // Then
            let activity = mux.with_registry(|registry| {
                registry
                    .session(key)
                    .unwrap()
                    .activity_time()
            });
            assert_eq!(activity, sample, "activity {activity:?} differs from sample {sample:?}");
            assert!(
                !mux.deadlines()
                    .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock),
                "disabled lock left an armed deadline for {key:?}"
            );
        }
    }

    #[test]
    fn activity_uses_supplied_or_current_time_and_resynchronizes_lock_options() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = MuxFixture::bare();
        let mut init = session_init();
        init.options
            .set_number(b"lock-after-time", 30);
        let key = fixture.session(init);
        let mux = fixture.mux();
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .note_attached_client()
        });
        let supplied = SessionTime::new(123, 456_000).unwrap();
        Sessions::new(mux).update_activity(key, Some(supplied));
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
        mux.with_registry(|registry| {
            assert_eq!(
                registry
                    .session(key)
                    .unwrap()
                    .activity_time(),
                supplied
            )
        });

        mux.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .options_mut()
                .set_number(b"lock-after-time", 0);
        });
        let before = SessionTime::now();
        Sessions::new(mux).update_activity(key, None);
        let after = SessionTime::now();
        mux.with_registry(|registry| {
            let session = registry
                .session(key)
                .unwrap();
            assert!(before <= session.activity_time() && session.activity_time() <= after);
        });
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
    }

    #[test]
    fn lock_deadline_rearm_reuses_rank_and_one_registration() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = MuxFixture::bare();
        let key = insert_session(fixture.mux(), 1);
        let mux = fixture.mux();
        let order = mux.with_registry(|registry| {
            registry
                .session(key)
                .unwrap()
                .lock_deadline_order()
        });
        Sessions::new(mux).sync_lock(key, 30);
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
        Sessions::new(mux).sync_lock(key, 60);
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
        mux.with_registry(|registry| {
            assert_eq!(
                registry
                    .session(key)
                    .unwrap()
                    .lock_deadline_order(),
                order
            )
        });
        assert_eq!(
            mux.deadlines()
                .remove_owner(DeadlineOwner::Session(key)),
            1
        );
    }

    #[test]
    fn lock_deadline_disarms_when_session_is_detached_or_disabled() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = MuxFixture::bare();
        let key = insert_session(fixture.mux(), 1);

        let mux = fixture.mux();
        Sessions::new(mux).sync_lock(key, 30);
        mux.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .reset_attached()
        });
        Sessions::new(mux).sync_lock(key, 30);
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );

        mux.with_registry_mut(|registry| {
            registry
                .session_mut(key)
                .unwrap()
                .note_attached_client()
        });
        Sessions::new(mux).sync_lock(key, 30);
        Sessions::new(mux).sync_lock(key, 0);
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
    }

    #[test]
    fn session_owner_removal_drops_armed_lock_deadline() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = MuxFixture::bare();
        let key = insert_session(fixture.mux(), 1);

        Sessions::new(fixture.mux()).sync_lock(key, 30);
        assert!(
            fixture
                .mux()
                .deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
        let mux = fixture.mux();
        mux.deadlines()
            .remove_owner(DeadlineOwner::Session(key));
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Session(key), DeadlineKind::SessionLock)
        );
    }

    #[test]
    fn deferred_free_rechecks_references_before_removing_registry_owner() {
        use soma_config::options;
        let fixture = MuxFixture::bare();
        let key = insert_session(fixture.mux(), 0);
        let mux = fixture.mux();
        mux.with_registry_mut(|registry| {
            let session = registry
                .session_mut(key)
                .unwrap();
            session.rename(BString::from(b"deferred-test"));
            *session.options_mut() = OptionStore::new(Some(options::schema::OptionScope::SESSION));
        });
        let sessions = Sessions::new(mux);
        sessions.pin(key, b"test");
        drop(sessions.take_reclaimable_session(key));
        assert!(
            mux.with_registry(|registry| registry
                .session(key)
                .is_some()),
            "pinned session {:?} was reclaimed",
            key
        );

        sessions.unpin(key, b"test");
        let mut cutoff = mux
            .deferred_frees()
            .turn_cutoff(64);
        assert_eq!(cutoff, 1);
        assert_eq!(
            mux.deferred_frees()
                .pop(&mut cutoff),
            Some(DeferredFree::Session(key))
        );
        assert_eq!(
            mux.deferred_frees()
                .pop(&mut cutoff),
            None
        );
        drop(sessions.take_reclaimable_session(key));
        assert!(
            mux.with_registry(|registry| registry
                .session(key)
                .is_none()),
            "unpinned session {:?} was retained",
            key
        );
        drop(sessions.take_reclaimable_session(key));
    }
}
