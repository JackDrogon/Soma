//! Default model targets and ordered relationship navigation from tmux `cmd-find.c`.

use std::iter;

use soma_kernel::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::mouse::MouseEvent;
use soma_kernel::target::ResolvedTarget;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log_debug;

use crate::model_registry::ModelRegistry;
use crate::session::session::Session;

/// Preference among usable sessions; equal candidates retain their input order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionChoice {
    /// Selects the usable session with the latest recorded activity.
    MostRecent,
    /// Prefers unattached sessions over attached ones, breaking ties by latest activity.
    PreferUnattached,
}

/// Non-owning model navigation within one registry borrow, without callbacks or retention.
#[must_use]
pub struct TargetNavigator<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> TargetNavigator<'a> {
    /// Uses the caller's existing registry borrow for every relationship query.
    pub(super) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Selects a session's current window and active pane, leaving the index unset.
    /// Port of `cmd_find_from_session()`.
    ///
    /// # Panics
    /// The session, its current link and that link's window must be live.
    #[must_use]
    pub fn session_target(&self, session: SessionKey) -> ResolvedTarget {
        let mut target = ResolvedTarget {
            session: Some(session),
            ..ResolvedTarget::EMPTY
        };
        self.use_session_current(&mut target);
        self.log(&target, "cmd_find_from_session");
        target
    }

    /// Selects a link and its active pane, leaving the index unset.
    /// Port of `cmd_find_from_winlink()`.
    ///
    /// # Panics
    /// The link and its window must be live.
    #[must_use]
    pub fn winlink_target(&self, winlink: WinLinkKey) -> ResolvedTarget {
        let link = self
            .registry
            .winlink(winlink)
            .expect("target link is live");
        let mut target = ResolvedTarget {
            session: link.session_key(),
            winlink: Some(winlink),
            window: link.window_key(),
            ..ResolvedTarget::EMPTY
        };
        self.use_active_pane(&mut target);
        self.log(&target, "cmd_find_from_winlink");
        target
    }

    /// Selects the best link showing a window in a session, including its index.
    /// Returns `None` without logging if no link matches (`cmd_find_from_session_window()`).
    ///
    /// # Panics
    /// A matching link and its window must be live.
    #[must_use]
    pub fn session_window_target(&self, session: SessionKey, window: WindowKey) -> Option<ResolvedTarget> {
        let mut target = ResolvedTarget {
            session: Some(session),
            window: Some(window),
            ..ResolvedTarget::EMPTY
        };
        if !self.best_winlink_with_window(&mut target) {
            return None;
        }
        self.use_active_pane(&mut target);
        self.log(&target, "cmd_find_from_session_window");
        Some(target)
    }

    /// Selects a window's best session, link/index and active pane (`cmd_find_from_window()`).
    /// Returns `None` without logging when no usable session/link exists.
    ///
    /// # Panics
    /// Selected links and their windows must be live.
    #[must_use]
    pub fn window_target(&self, window: WindowKey, choice: SessionChoice) -> Option<ResolvedTarget> {
        let mut target = ResolvedTarget {
            window: Some(window),
            ..ResolvedTarget::EMPTY
        };
        if !self.best_session_with_window(&mut target, choice) || !self.best_winlink_with_window(&mut target) {
            return None;
        }
        self.use_active_pane(&mut target);
        self.log(&target, "cmd_find_from_window");
        Some(target)
    }

    /// Selects an explicit pane and a link's actual index without checking pane membership.
    /// Port of `cmd_find_from_winlink_pane()`.
    ///
    /// # Panics
    /// The link and its retained window storage must be live.
    #[must_use]
    pub fn winlink_pane_target(&self, winlink: WinLinkKey, pane: PaneKey) -> ResolvedTarget {
        let link = self
            .registry
            .winlink(winlink)
            .expect("target link is live");
        let target = ResolvedTarget {
            session: link.session_key(),
            winlink: Some(winlink),
            window: link.window_key(),
            pane: Some(pane),
            index: Some(link.index()),
        };
        self.log(&target, "cmd_find_from_winlink_pane");
        target
    }

    /// Selects a pane via its window's best session; logs the window before the explicit pane.
    /// Returns `None` if that window has no usable session/link (`cmd_find_from_pane()`).
    ///
    /// # Panics
    /// The pane must be live and belong to a window; selected links/windows must be live.
    #[must_use]
    pub fn pane_target(&self, pane: PaneKey, choice: SessionChoice) -> Option<ResolvedTarget> {
        let pane_state = self
            .registry
            .pane(pane)
            .expect("target pane is live");
        let window = pane_state
            .window_key()
            .expect("target pane has a window");
        let mut target = self.window_target(window, choice)?;
        target.pane = Some(pane);
        self.log(&target, "cmd_find_from_pane");
        Some(target)
    }

    /// Selects the best usable session in name order and its current link/index/active pane.
    /// Returns `None` without logging when none is usable (`cmd_find_from_nothing()`).
    ///
    /// # Panics
    /// A usable session's selected link and window must be live.
    #[must_use]
    pub fn default_target(&self, choice: SessionChoice) -> Option<ResolvedTarget> {
        let session = self.best_session(self.session_keys(), choice)?;
        let owner = self
            .registry
            .session(session)
            .expect("best session is live");
        let mut target = ResolvedTarget {
            session: Some(session),
            winlink: owner.current_key(),
            ..ResolvedTarget::EMPTY
        };
        self.use_winlink(&mut target);
        self.use_active_pane(&mut target);
        self.log(&target, "cmd_find_from_nothing");
        Some(target)
    }

    /// Selects a mouse pane without assigning an index (`cmd_find_from_mouse()`).
    /// Missing IDs, foreign window membership or another modal pane return `None` without logging.
    ///
    /// # Panics
    /// Indexed mouse links and their windows must be live.
    #[must_use]
    pub fn mouse_target(&self, mouse: &MouseEvent) -> Option<ResolvedTarget> {
        let (pane, session, winlink) = self.mouse_pane_target(mouse)?;
        let link = self
            .registry
            .winlink(winlink)
            .expect("mouse link is live");
        let target = ResolvedTarget {
            session: Some(session),
            winlink: Some(winlink),
            pane: Some(pane),
            window: link.window_key(),
            ..ResolvedTarget::EMPTY
        };
        self.log(&target, "cmd_find_from_mouse");
        Some(target)
    }

    /// Logs stored parts and index with the `cmd_find_log_state()` byte format and order.
    ///
    /// # Panics
    /// A stored live link requires a window key and live retained window storage.
    pub fn log(&self, target: &ResolvedTarget, prefix: &str) {
        let registry = self.registry;
        match target
            .session
            .and_then(|key| registry.session(key))
        {
            Some(session) => log_debug!(
                "{prefix}: s=${} {}",
                session
                    .id()
                    .get(),
                LogBytes::new(session.name())
            ),
            None => log_debug!("{prefix}: s=none"),
        }
        match target
            .winlink
            .and_then(|key| registry.winlink(key))
        {
            Some(winlink) => {
                let window_key = target
                    .window
                    .expect("logged link has a window");
                let window = registry
                    .window_storage(window_key)
                    .expect("logged window is live");
                // C printed the index as unsigned, including its negative sentinel.
                log_debug!(
                    "{prefix}: wl={} {} w=@{} {}",
                    winlink.index() as u32,
                    i32::from(winlink.window_key() == target.window),
                    window
                        .id()
                        .get(),
                    LogBytes::new(window.name())
                );
            }
            None => log_debug!("{prefix}: wl=none"),
        }
        match target
            .pane
            .and_then(|key| registry.pane(key))
        {
            Some(pane) => log_debug!(
                "{prefix}: wp=%{}",
                pane.id()
                    .get()
            ),
            None => log_debug!("{prefix}: wp=none"),
        }
        match target.index {
            Some(index) => log_debug!("{prefix}: idx={index}"),
            None => log_debug!("{prefix}: idx=none"),
        }
    }

    /// Takes the stored link's active pane, or leaves the pane unchanged if there is no link.
    ///
    /// # Panics
    /// A stored link and its window must be live.
    pub fn use_active_pane(&self, target: &mut ResolvedTarget) {
        let Some(key) = target.winlink else {
            return;
        };
        let link = self
            .registry
            .winlink(key)
            .expect("resolved winlink is live");
        let window = link
            .window_key()
            .expect("resolved winlink has a window");
        let window = self
            .registry
            .window(window)
            .expect("resolved winlink's window is live");
        target.pane = window.active_key();
    }

    /// Selects the best live session containing the stored window, then its best link/index.
    /// Failure may unset the session, but preserves the previous link/index.
    ///
    /// # Panics
    /// The target must have a window key; selected indexed links must be live.
    #[must_use]
    pub fn best_session_with_window(&self, target: &mut ResolvedTarget, choice: SessionChoice) -> bool {
        let window = target
            .window
            .expect("target has a window");
        let holding = self
            .session_keys()
            .filter(|&key| {
                self.registry
                    .session_records()
                    .has_window(key, window)
            });
        target.session = self.best_session(holding, choice);
        target
            .session
            .is_some()
            && self.best_winlink_with_window(target)
    }

    /// Selects the current or first link showing the stored window/session, recording its index.
    /// No match leaves the previous link/index unchanged.
    ///
    /// # Panics
    /// Session and window keys must be set; selected indexed links must be live.
    #[must_use]
    pub fn best_winlink_with_window(&self, target: &mut ResolvedTarget) -> bool {
        let session = target
            .session
            .expect("target has a session");
        let window = target
            .window
            .expect("target has a window");
        let Some(key) = self.best_winlink(session, window) else {
            return false;
        };
        let link = self
            .registry
            .winlink(key)
            .expect("matched link is live");
        target.winlink = Some(key);
        target.index = Some(link.index());
        true
    }

    /// Copies the stored link's window and actual index, without changing its session/pane.
    ///
    /// # Panics
    /// The target must store a live link.
    pub fn use_winlink(&self, target: &mut ResolvedTarget) {
        let key = target
            .winlink
            .expect("resolved target has a winlink");
        let link = self
            .registry
            .winlink(key)
            .expect("resolved winlink is live");
        target.index = Some(link.index());
        target.window = link.window_key();
    }

    /// Selects the stored session's current link and active pane, preserving the optional index.
    ///
    /// # Panics
    /// The target must store a live session with a live current link and window.
    pub fn use_session_current(&self, target: &mut ResolvedTarget) {
        let key = target
            .session
            .expect("target has a session");
        let session = self
            .registry
            .session(key)
            .expect("target session is live");
        target.winlink = session.current_key();
        let index = target.index;
        self.use_winlink(target);
        target.index = index;
        self.use_active_pane(target);
    }

    /// Sessions in name order, also the tie-breaking order for default targets.
    ///
    /// # Panics
    /// Indexed sessions must be live.
    pub fn session_keys(&self) -> impl Iterator<Item = SessionKey> + 'a {
        let registry = self.registry;
        iter::successors(registry.first_session_key(), move |&key| {
            let session = registry
                .session(key)
                .expect("indexed session is live");
            registry.next_session_key(session.name())
        })
    }

    /// Prefers usable sessions by policy and recency; ties retain candidate order.
    /// A usable session is indexed, with a current link/window and active pane.
    ///
    /// # Panics
    /// A session admitted by the registry's liveness query must resolve.
    #[must_use]
    pub fn best_session(
        &self,
        candidates: impl IntoIterator<Item = SessionKey>,
        choice: SessionChoice,
    ) -> Option<SessionKey> {
        let mut best = None;
        for key in candidates {
            if !self
                .registry
                .session_records()
                .is_alive(key)
            {
                continue;
            }
            let Some(link) = self
                .registry
                .session_records()
                .current(key)
            else {
                continue;
            };
            let Some(window) = link
                .window_key()
                .and_then(|key| {
                    self.registry
                        .window(key)
                })
            else {
                continue;
            };
            if window
                .active_key()
                .is_none()
            {
                continue;
            }
            let session = self
                .registry
                .session(key)
                .expect("indexed session is live");
            let other = best.and_then(|key| {
                self.registry
                    .session(key)
            });
            if Self::is_better_session(session, other, choice) {
                best = Some(key);
            }
        }
        best
    }

    /// Compares attachment preference before activity, retaining the earlier candidate on ties.
    fn is_better_session(session: &Session, than: Option<&Session>, choice: SessionChoice) -> bool {
        let Some(than) = than else {
            return true;
        };
        if choice == SessionChoice::PreferUnattached {
            let than_attached = than.attached() != 0;
            let attached = session.attached() != 0;
            if than_attached != attached {
                return !attached;
            }
        }
        session.activity_time() > than.activity_time()
    }

    /// Selects the current link if it shows the window, otherwise the first matching link.
    /// Returns `None` for a missing session or missing match.
    ///
    /// # Panics
    /// Links indexed by a session must be live.
    #[must_use]
    pub(crate) fn best_winlink(&self, session: SessionKey, window: WindowKey) -> Option<WinLinkKey> {
        let session = self
            .registry
            .session(session)?;
        if let Some(key) = session.current_key()
            && self
                .registry
                .winlink(key)?
                .window_key()
                == Some(window)
        {
            return Some(key);
        }
        session
            .winlink_keys()
            .find(|&key| {
                self.registry
                    .winlink(key)
                    .expect("session link is live")
                    .window_key()
                    == Some(window)
            })
    }

    /// The mouse session and link; a missing link can still identify a live session.
    ///
    /// # Panics
    /// Indexed mouse sessions must resolve.
    #[must_use]
    pub fn mouse_window(&self, mouse: &MouseEvent) -> (Option<SessionKey>, Option<WinLinkKey>) {
        let (true, Some(session_id)) = (mouse.valid, mouse.session_id) else {
            return (None, None);
        };
        let registry = self.registry;
        let Some(session_key) = registry.session_key_by_id(session_id) else {
            return (None, None);
        };
        let session = registry
            .session(session_key)
            .expect("mouse session is live");
        let winlink = if let Some(window_id) = mouse.window_id {
            let Some(window) = registry.window_key_by_id(window_id) else {
                return (None, None);
            };
            registry
                .winlinks()
                .winlink_by_window(session.windows(), window)
        } else {
            session.current_key()
        };
        (Some(session_key), winlink)
    }

    /// The mouse pane must belong to the window and cannot bypass another pane's modal state.
    /// Missing pane/link preserves the session from the window lookup.
    ///
    /// # Panics
    /// Indexed mouse links and their windows must resolve.
    #[must_use]
    pub fn mouse_pane(&self, mouse: &MouseEvent) -> (Option<SessionKey>, Option<(WinLinkKey, PaneKey)>) {
        let (session, winlink) = self.mouse_window(mouse);
        let Some(winlink_key) = winlink else {
            return (session, None);
        };
        let winlink = self
            .registry
            .winlink(winlink_key)
            .expect("mouse link is live");
        let window_key = winlink
            .window_key()
            .expect("mouse link has a window");
        let window = self
            .registry
            .window(window_key)
            .expect("mouse window is live");
        let pane = if let Some(id) = mouse.pane_id {
            self.registry
                .pane_key_by_id(id)
        } else {
            window.active_key()
        };
        let Some(pane) = pane else {
            return (session, None);
        };
        if !window
            .panes()
            .contains(&pane)
            || window
                .modal_key()
                .is_some_and(|modal| modal != pane)
        {
            return (session, None);
        }
        (session, Some((winlink_key, pane)))
    }

    /// Returns only complete mouse window targets, preserving the partial lookup's rules.
    #[must_use]
    pub fn mouse_window_target(&self, mouse: &MouseEvent) -> Option<(WinLinkKey, SessionKey)> {
        let (session, winlink) = self.mouse_window(mouse);
        Some((winlink?, session?))
    }

    /// Returns only complete mouse pane targets, respecting membership and modal panes.
    #[must_use]
    pub fn mouse_pane_target(&self, mouse: &MouseEvent) -> Option<(PaneKey, SessionKey, WinLinkKey)> {
        let (session, target) = self.mouse_pane(mouse);
        let (winlink, pane) = target?;
        Some((pane, session?, winlink))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{MuxFixture, indexed_session};

    #[test]
    fn best_session_filters_invalid_and_prefers_unattached_before_recency() {
        let fixture = MuxFixture::new();
        let (older, newer, invalid) = fixture
            .mux()
            .with_registry_mut(|registry| {
                let older = indexed_session(registry, b"older", 0, 1);
                let newer = indexed_session(registry, b"newer", 1, 9);
                let invalid = indexed_session(registry, b"invalid", 0, 20);
                (older, newer, invalid)
            });
        fixture.link_window(older, 0, b"one");
        fixture.link_window(newer, 0, b"two");
        fixture
            .mux()
            .with_registry_mut(|registry| {
                assert_eq!(
                    registry
                        .targets()
                        .best_session([invalid, older, newer], SessionChoice::MostRecent),
                    Some(newer)
                );
                assert_eq!(
                    registry
                        .targets()
                        .best_session([invalid, older, newer], SessionChoice::PreferUnattached),
                    Some(older)
                );
                registry.detach_session_indices(older);
                assert_eq!(
                    registry
                        .targets()
                        .best_session([older, invalid], SessionChoice::MostRecent),
                    None
                );
            });
    }

    /// Given equally active sessions, when candidates are compared, then the first candidate wins the tie.
    #[test]
    fn equal_activity_keeps_the_first_candidate() {
        let fixture = MuxFixture::new();
        let (first, second) = fixture
            .mux()
            .with_registry_mut(|registry| {
                let first = indexed_session(registry, b"first", 0, 7);
                let second = indexed_session(registry, b"second", 0, 7);
                (first, second)
            });
        fixture.link_window(first, 0, b"one");
        fixture.link_window(second, 0, b"two");
        fixture
            .mux()
            .with_registry(|registry| {
                assert_eq!(
                    registry
                        .targets()
                        .best_session([first, second], SessionChoice::MostRecent),
                    Some(first)
                );
                assert_eq!(
                    registry
                        .targets()
                        .best_session([second, first], SessionChoice::MostRecent),
                    Some(second)
                );
            });
    }

    /// Given a registered session and link, when each target source is selected, then optional indices stay exact.
    #[test]
    fn source_kinds_keep_their_window_index_contract() {
        let fixture = MuxFixture::new();
        let session = fixture
            .mux()
            .with_registry_mut(|registry| indexed_session(registry, b"source", 0, 0));
        let winlink = fixture.link_window(session, 7, b"window");
        fixture
            .mux()
            .with_registry(|registry| {
                let link = registry
                    .winlink(winlink)
                    .unwrap();
                let window = link
                    .window_key()
                    .unwrap();
                let window_state = registry
                    .window(window)
                    .unwrap();
                let pane = window_state
                    .active_key()
                    .unwrap();
                let targets = registry.targets();
                assert_eq!(
                    targets
                        .session_target(session)
                        .index,
                    None,
                    "session source keeps the unset index"
                );
                assert_eq!(
                    targets
                        .winlink_target(winlink)
                        .index,
                    None,
                    "link source keeps the unset index"
                );
                assert_eq!(
                    targets
                        .winlink_pane_target(winlink, pane)
                        .index,
                    Some(7),
                    "explicit link and pane select the link index"
                );
                let target = targets
                    .window_target(window, SessionChoice::MostRecent)
                    .unwrap();
                assert_eq!(target.index, Some(7), "window source selects its matching link index");
                let target = targets
                    .pane_target(pane, SessionChoice::MostRecent)
                    .unwrap();
                assert_eq!(target.pane, Some(pane), "pane source retains the named pane");
                assert!(
                    targets
                        .session_window_target(session, window)
                        .is_some()
                );
                let target = targets
                    .default_target(SessionChoice::MostRecent)
                    .expect("clientless source selects the best session");
                assert_eq!(target.index, Some(7), "best-session source takes its current link index");
            });
    }

    /// Given a mouse naming another window's pane, when selected, then it cannot cross window membership.
    #[test]
    fn mouse_panes_cannot_cross_window_membership() {
        let fixture = MuxFixture::new();
        let session = fixture
            .mux()
            .with_registry_mut(|registry| indexed_session(registry, b"mouse", 0, 0));
        let first = fixture.link_window(session, 0, b"first");
        let second = fixture.link_window(session, 1, b"second");
        fixture
            .mux()
            .with_registry(|registry| {
                let first_link = registry
                    .winlink(first)
                    .unwrap();
                let first_window = registry
                    .window(
                        first_link
                            .window_key()
                            .unwrap(),
                    )
                    .unwrap();
                let second_link = registry
                    .winlink(second)
                    .unwrap();
                let second_window = registry
                    .window(
                        second_link
                            .window_key()
                            .unwrap(),
                    )
                    .unwrap();
                let pane = registry
                    .pane(
                        second_window
                            .active_key()
                            .unwrap(),
                    )
                    .unwrap();
                let mouse = MouseEvent {
                    valid: true,
                    session_id: Some(
                        registry
                            .session(session)
                            .unwrap()
                            .id(),
                    ),
                    window_id: Some(first_window.id()),
                    pane_id: Some(pane.id()),
                    ..MouseEvent::default()
                };
                assert_eq!(
                    registry
                        .targets()
                        .mouse_target(&mouse),
                    None,
                    "foreign pane unexpectedly became a mouse target"
                );
            });
    }

    /// Given a mouse without window/pane IDs, when selected, then current link and active pane are used.
    #[test]
    fn mouse_defaults_to_the_current_link_and_active_pane() {
        let fixture = MuxFixture::new();
        let session = fixture
            .mux()
            .with_registry_mut(|registry| indexed_session(registry, b"mouse-default", 0, 0));
        let link = fixture.link_window(session, 7, b"current");
        fixture
            .mux()
            .with_registry(|registry| {
                let mouse = MouseEvent {
                    valid: true,
                    session_id: Some(
                        registry
                            .session(session)
                            .unwrap()
                            .id(),
                    ),
                    window_id: None,
                    pane_id: None,
                    ..MouseEvent::default()
                };
                let target = registry
                    .targets()
                    .mouse_target(&mouse)
                    .unwrap();
                assert_eq!(target.session, Some(session));
                assert_eq!(target.winlink, Some(link));
                assert_eq!(target.index, None, "mouse targets keep the unset window index");
                assert!(
                    target
                        .pane
                        .is_some()
                );
                assert_eq!(
                    registry
                        .targets()
                        .mouse_target(&MouseEvent::default()),
                    None
                );
            });
    }
}
