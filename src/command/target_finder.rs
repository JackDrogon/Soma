use crate::app::server_client::Client;
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::session::Session;
use crate::mux::{PaneId, SessionId, WindowId};
use crate::platform::compat::strtonum::strtonum;
use crate::platform::fnmatch;
use crate::terminal::tty_keys::MouseEvent;

use super::cmd_find::{FindError, FindFlags, client_target_matches, client_target_name};

/// Target selection over one registry borrow; relation chains never re-enter the root.
#[derive(Clone, Copy)]
pub(crate) struct TargetFinder<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> TargetFinder<'a> {
    /// Uses the caller's existing registry borrow for the entire lookup.
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// The mouse's session and link; a missing link still identifies its live session.
    pub(super) fn mouse_window(&self, mouse: &MouseEvent) -> (Option<SessionKey>, Option<WinLinkKey>) {
        if !mouse.valid || mouse.session_id == -1 {
            return (None, None);
        }
        let Some(session_key) = self
            .registry
            .session_key_by_id(SessionId::new(mouse.session_id as u32))
        else {
            return (None, None);
        };
        let session = self
            .registry
            .session(session_key)
            .expect("mouse session is live");
        let winlink = if mouse.window_id == -1 {
            session.current_key()
        } else {
            let Some(window) = self
                .registry
                .window_key_by_id(WindowId::new(mouse.window_id as u32))
            else {
                return (None, None);
            };
            self.registry
                .winlinks()
                .winlink_by_window(&session.windows, window)
        };
        (Some(session_key), winlink)
    }

    /// The mouse pane must belong to its window and cannot bypass another pane's modal state.
    pub(super) fn mouse_pane(&self, mouse: &MouseEvent) -> (Option<SessionKey>, Option<(WinLinkKey, PaneKey)>) {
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
        let pane = if mouse.pane_id == -1 {
            window.active_key()
        } else {
            self.registry
                .pane_key_by_id(PaneId::new(mouse.pane_id as u32))
        };
        let Some(pane) = pane else { return (session, None) };
        if !window
            .panes
            .contains(&pane)
            || window
                .modal_key()
                .is_some_and(|modal| modal != pane)
        {
            return (session, None);
        }
        (session, Some((winlink_key, pane)))
    }

    /// Sessions in the registry's name order, which also determines unresolved ties.
    pub(super) fn session_keys(&self) -> impl Iterator<Item = SessionKey> + 'a {
        let registry = self.registry;
        std::iter::successors(registry.first_session_key(), move |&key| {
            let session = registry
                .session(key)
                .expect("indexed session is live");
            registry.next_session_key(&session.name)
        })
    }

    /// Finds an attached client by name or tty, accepting one trailing colon.
    pub(super) fn client_target(&self, name: &[u8]) -> Option<ClientKey> {
        let name = client_target_name(name);
        self.registry
            .client_keys()
            .into_iter()
            .find(|&key| {
                let client = self
                    .registry
                    .client(key)
                    .expect("active client is live");
                client
                    .session_key()
                    .is_some()
                    && client_target_matches(name, client.name(), client.tty_name())
            })
    }

    /// Finds the pane containing a client by live tty first, then its `TMUX_PANE` environment value.
    pub(super) fn inside_pane(&self, client: &Client) -> Option<PaneKey> {
        let panes = std::iter::successors(
            self.registry
                .first_pane_key(),
            |&key| {
                let pane = self
                    .registry
                    .pane(key)
                    .expect("indexed pane is live");
                self.registry
                    .next_pane_key(pane.id)
            },
        );
        for key in panes {
            let pane = self
                .registry
                .pane(key)
                .expect("indexed pane is live");
            let has_fd = pane
                .endpoint()
                .is_some_and(|endpoint| {
                    endpoint
                        .descriptor()
                        .is_some()
                });
            if has_fd
                && pane
                    .tty
                    .as_slice()
                    == client.tty_name()
            {
                return Some(key);
            }
        }
        let value = client
            .environ
            .find(b"TMUX_PANE")?
            .value()?;
        self.pane_id(&value)
    }

    /// The most recently active attached client, scoped to the session when it has clients.
    pub(super) fn best_client(&self, session: SessionKey) -> Option<ClientKey> {
        let session = self
            .registry
            .session(session)
            .expect("target session is live");
        let mut best = None;
        for key in self
            .registry
            .client_keys()
        {
            let client = self
                .registry
                .client(key)
                .expect("active client is live");
            let Some(attached_to) = client.session_key() else {
                continue;
            };
            if session.attached != 0 && Some(attached_to) != session.key {
                continue;
            }
            let newer = match best {
                Some(best) => {
                    let other = self
                        .registry
                        .client(best)
                        .expect("best client is live");
                    (
                        client
                            .activity_time
                            .tv_sec,
                        client
                            .activity_time
                            .tv_usec,
                    ) > (
                        other
                            .activity_time
                            .tv_sec,
                        other
                            .activity_time
                            .tv_usec,
                    )
                }
                None => true,
            };
            if newer {
                best = Some(key);
            }
        }
        best
    }

    /// Prefers unattached sessions when requested, then recency; equal candidates retain their order.
    pub(super) fn best_session(
        &self,
        candidates: impl IntoIterator<Item = SessionKey>,
        flags: FindFlags,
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
            if Self::is_better_session(session, other, flags) {
                best = Some(key);
            }
        }
        best
    }

    fn is_better_session(session: &Session, than: Option<&Session>, flags: FindFlags) -> bool {
        let Some(than) = than else { return true };
        if flags.contains(FindFlags::PREFER_UNATTACHED) {
            let than_attached = than.attached != 0;
            let attached = session.attached != 0;
            if than_attached != attached {
                return !attached;
            }
        }
        (
            session
                .activity_time
                .tv_sec,
            session
                .activity_time
                .tv_usec,
        ) > (
            than.activity_time
                .tv_sec,
            than.activity_time
                .tv_usec,
        )
    }

    /// Selects the current winlink when it shows the window, otherwise the first matching link.
    pub(super) fn best_winlink(&self, session: SessionKey, window: WindowKey) -> Option<WinLinkKey> {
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

    /// Resolves by ID, exact name, client, unique prefix, then unique pattern, in that order.
    pub(super) fn session_target(&self, name: &[u8], flags: FindFlags) -> Result<SessionKey, FindError> {
        if name.starts_with(b"$") {
            return self
                .registry
                .session_records()
                .key_by_id_text(name)
                .ok_or(FindError::Missing);
        }
        if let Some(key) = self
            .registry
            .session_key_by_name(name)
        {
            return Ok(key);
        }
        if let Some(client) = self.client_target(name) {
            let client = self
                .registry
                .client(client)
                .expect("matched client is live");
            return client
                .session_key()
                .ok_or(FindError::Missing);
        }
        if flags.contains(FindFlags::EXACT_SESSION) {
            return Err(FindError::Missing);
        }
        let matching = |pattern: bool| {
            let mut found = None;
            for key in self.session_keys() {
                let session = self
                    .registry
                    .session(key)
                    .expect("indexed session is live");
                let matches = if pattern {
                    fnmatch::matches(name, &session.name, false)
                } else {
                    session
                        .name
                        .starts_with(name)
                };
                if matches {
                    if found.is_some() {
                        return Err(FindError::Ambiguous);
                    }
                    found = Some(key);
                }
            }
            found.ok_or(FindError::Missing)
        };
        match matching(false) {
            Err(FindError::Missing) => matching(true),
            result => result,
        }
    }

    /// Resolves a public window ID with its `@` sigil.
    pub(super) fn window_id(&self, name: &[u8]) -> Option<WindowKey> {
        let digits = name.strip_prefix(b"@")?;
        let id = strtonum(digits, 0, u32::MAX.into()).ok()?;
        self.registry
            .window_key_by_id(WindowId::new(id as u32))
    }

    /// Resolves a public pane ID with its `%` sigil.
    pub(super) fn pane_id(&self, name: &[u8]) -> Option<PaneKey> {
        let digits = name.strip_prefix(b"%")?;
        let id = strtonum(digits, 0, u32::MAX.into()).ok()?;
        self.registry
            .pane_key_by_id(PaneId::new(id as u32))
    }

    /// Uses an attached item's client, otherwise the best client for its containing or best session.
    pub(super) fn current_client(&self, client: Option<ClientKey>) -> Option<ClientKey> {
        let client = client.and_then(|key| {
            self.registry
                .client(key)
        });
        if let Some(client) = client
            && client
                .session_key()
                .is_some()
        {
            return Some(
                client
                    .registry_identity()
                    .1,
            );
        }
        let inside = client.and_then(|client| self.inside_pane(client));
        let best = match inside {
            Some(inside) => {
                let window = self
                    .registry
                    .pane(inside)?
                    .window_key()?;
                let holding = self
                    .session_keys()
                    .filter(|&key| {
                        self.registry
                            .session_records()
                            .has_window(key, window)
                    });
                self.best_session(holding, FindFlags::QUIET)
            }
            None => self.best_session(self.session_keys(), FindFlags::QUIET),
        };
        self.best_client(best?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod ids {
        use super::*;

        /// Given an empty registry, when malformed or out-of-range IDs are resolved, then no object is found.
        #[test]
        fn malformed_ids_do_not_resolve() {
            // Given
            let core = crate::app::core::test_core();
            core.with_registry(|registry| {
                let finder = TargetFinder::new(registry);

                // When / Then
                for name in [b"4294967296".as_slice(), b"-1", b"bad", b"\xff"] {
                    assert_eq!(finder.window_id(name), None, "window ID {name:?}");
                    assert_eq!(finder.pane_id(name), None, "pane ID {name:?}");
                }
                assert_eq!(finder.window_id(b"@4294967296"), None);
                assert_eq!(finder.pane_id(b"%4294967296"), None);
            });
        }
    }
}
