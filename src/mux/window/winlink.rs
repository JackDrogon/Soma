use super::*;
use crate::mux::alerts::AlertFlags;

bitflags::bitflags! {
    /// Per-link alerts and history membership, matching the fixed tmux flag bits.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WinLinkFlags: i32 {
        const BELL = 0x1;
        const ACTIVITY = 0x2;
        const SILENCE = 0x4;
        const VISITED = 0x8;
        const ALERTS = Self::BELL.bits() | Self::ACTIVITY.bits() | Self::SILENCE.bits();
    }
}

impl From<AlertFlags> for WinLinkFlags {
    fn from(alerts: AlertFlags) -> Self {
        let mut flags = Self::empty();
        flags.set(Self::BELL, alerts.contains(AlertFlags::BELL));
        flags.set(Self::ACTIVITY, alerts.contains(AlertFlags::ACTIVITY));
        flags.set(Self::SILENCE, alerts.contains(AlertFlags::SILENCE));
        flags
    }
}

/// One session's indexed reference to a window.
pub struct WinLink {
    idx: i32,
    key: Option<WinLinkKey>,
    session: SessionKey,
    window_key: Option<WindowKey>,
    flags: WinLinkFlags,
}

impl WinLink {
    /// Returns the stored window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.window_key
    }

    /// Returns the stored owning-session key without checking whether it still resolves.
    #[inline]
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        Some(self.session)
    }

    pub(super) fn push_to_stack(&mut self, stack: &mut WinLinkStack) {
        self.remove_from_stack(stack);
        stack.insert(
            0,
            self.key
                .expect("registered winlink has no key"),
        );
        self.mark_visited();
    }

    pub(super) fn remove_from_stack(&mut self, stack: &mut WinLinkStack) {
        if !self
            .flags()
            .contains(WinLinkFlags::VISITED)
        {
            return;
        }
        let index = stack
            .iter()
            .position(|&key| Some(key) == self.key)
            .expect("visited link belongs to stack");
        stack.remove(index);
        self.clear_visited();
    }
}

impl WinLink {
    /// A link not yet registered or attached to a window; the registry binds its key.
    pub(crate) fn new(index: i32, session: SessionKey) -> Self {
        Self {
            idx: index,
            key: None,
            session,
            window_key: None,
            flags: WinLinkFlags::empty(),
        }
    }

    pub(crate) fn index(&self) -> i32 {
        self.idx
    }

    /// Commits an already chosen index; the caller maintains the session's indexed map.
    pub(crate) fn renumber(&mut self, index: i32) {
        self.idx = index;
    }

    pub(crate) fn key(&self) -> Option<WinLinkKey> {
        self.key
    }

    pub(crate) fn bind_key(&mut self, key: WinLinkKey) {
        self.key = Some(key);
    }

    pub(crate) fn flags(&self) -> WinLinkFlags {
        self.flags
    }

    pub(crate) fn clear_alerts(&mut self) {
        self.flags
            .remove(WinLinkFlags::ALERTS);
    }

    /// Copies alerts without importing another link's history membership.
    pub(crate) fn add_alerts(&mut self, flags: WinLinkFlags) {
        self.flags
            .insert(flags & WinLinkFlags::ALERTS);
    }

    pub(crate) fn mark_visited(&mut self) {
        self.flags
            .insert(WinLinkFlags::VISITED);
    }

    pub(crate) fn clear_visited(&mut self) {
        self.flags
            .remove(WinLinkFlags::VISITED);
    }

    /// Commits the association; reverse links and reference counts remain registry responsibilities.
    pub(crate) fn link_window(&mut self, key: WindowKey) {
        self.window_key = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::mux::session::fixtures::register_session;
    use crate::mux::window::test_support::window_empty;

    /// A registered link to an empty window, with no pane or client callbacks.
    fn linked_window(core: &CoreState, session: SessionKey, index: i32) -> WinLinkKey {
        let window = core.with_registry_mut(|registry| {
            registry
                .window_registry_mut()
                .create_window(Box::new(window_empty()))
        });
        let key = core.with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .add_winlink(session, index)
                .unwrap()
        });
        core.windows()
            .set_link_window(key, window);
        key
    }

    mod flag_bits {
        use super::*;

        /// Given the fixed tmux flags, when inspected, then alerts and visits occupy their original bits.
        #[test]
        fn bits_match_the_fixed_constants() {
            // Given / When / Then
            assert_eq!(
                (
                    WinLinkFlags::BELL.bits(),
                    WinLinkFlags::ACTIVITY.bits(),
                    WinLinkFlags::SILENCE.bits(),
                    WinLinkFlags::VISITED.bits()
                ),
                (1, 2, 4, 8)
            );
            assert_eq!(WinLinkFlags::ALERTS.bits(), 7, "alert mask excludes visits");
            assert_eq!(WinLinkFlags::BELL.bits(), 1, "bell bit");
            assert_eq!(WinLinkFlags::ACTIVITY.bits(), 2, "activity bit");
            assert_eq!(WinLinkFlags::SILENCE.bits(), 4, "silence bit");
            assert_eq!(WinLinkFlags::VISITED.bits(), 8, "visited bit");
            assert_eq!(WinLinkFlags::ALERTS.bits(), 7, "alert mask");
        }
    }

    mod alerts {
        use super::*;

        /// Given a visited destination, when alerts are added and cleared, then only alerts change.
        #[test]
        fn adding_masks_source_bits_and_clearing_preserves_other_state() {
            // Given
            let core = test_core();
            let session = register_session(&core, 0, b"mask", 0);
            let key = linked_window(&core, session, 0);
            core.with_registry_mut(|registry| {
                let link = registry
                    .winlink_mut(key)
                    .unwrap();
                for source in (0..32).chain([-1]) {
                    link.flags = WinLinkFlags::BELL | WinLinkFlags::VISITED;
                    let flags = WinLinkFlags::from_bits_truncate(source);

                    // When
                    link.add_alerts(flags);

                    // Then
                    let expected = WinLinkFlags::BELL | WinLinkFlags::VISITED | (flags & WinLinkFlags::ALERTS);
                    assert_eq!(link.flags(), expected, "source {source:#x}");
                    link.clear_alerts();
                    assert_eq!(link.flags(), WinLinkFlags::VISITED, "clearing source {source:#x}");
                    link.clear_alerts();
                    assert_eq!(link.flags(), WinLinkFlags::VISITED, "repeated clearing is a no-op");
                }
            });
        }

        /// Given alerts and a visit, when renumbered, then only alerts transfer to the replacement.
        #[test]
        fn renumbering_copies_only_alert_bits() {
            // Given
            let core = test_core();
            core.global_session_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"base-index").unwrap());
            let session = register_session(&core, 0, b"alerts", 0);
            let link = linked_window(&core, session, 3);
            core.with_registry_mut(|registry| {
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .flags = WinLinkFlags::ALERTS | WinLinkFlags::VISITED;
            });

            // When
            core.sessions()
                .renumber_windows(session);

            // Then
            core.with_registry(|registry| {
                let owner = registry
                    .session(session)
                    .unwrap();
                let replacement = owner
                    .winlink_keys()
                    .next()
                    .unwrap();
                assert_ne!(replacement, link, "renumbering replaces the link");
                let flags = registry
                    .winlink(replacement)
                    .unwrap()
                    .flags;
                assert_eq!(flags, WinLinkFlags::ALERTS, "visits must not transfer: {flags:?}");
            });
        }
    }

    mod history {
        use super::*;

        /// Given a link with alerts, when added twice and removed from history, then visits alone change.
        #[test]
        fn visiting_and_removing_preserve_alerts_without_duplicate_history() {
            // Given
            let core = test_core();
            let session = register_session(&core, 0, b"history", 0);
            let key = linked_window(&core, session, 0);
            let mut stack = WinLinkStack::new();
            core.with_registry_mut(|registry| {
                let link = registry
                    .winlink_mut(key)
                    .unwrap();
                link.flags = WinLinkFlags::ALERTS;

                // When
                link.push_to_stack(&mut stack);
                link.push_to_stack(&mut stack);

                // Then
                assert_eq!(stack, [key], "repeated visit must not duplicate history");
                assert_eq!(link.flags, WinLinkFlags::ALERTS | WinLinkFlags::VISITED, "visit retains alerts");
                link.remove_from_stack(&mut stack);
                assert!(stack.is_empty(), "removed history {stack:?}");
                assert_eq!(link.flags, WinLinkFlags::ALERTS, "removal clears only the visit bit");
                link.remove_from_stack(&mut stack);
                assert!(stack.is_empty(), "removing an unvisited link is a no-op");
            });
        }
    }

    mod window_swap {
        use super::*;

        /// Given links in different sessions, when swapped, then only their window associations change.
        #[test]
        fn swapping_windows_keeps_link_identity_and_alerts() {
            // Given
            let core = test_core();
            let first_session = register_session(&core, 0, b"first", 0);
            let second_session = register_session(&core, 1, b"second", 0);
            let first = linked_window(&core, first_session, 2);
            let second = linked_window(&core, second_session, 5);
            core.with_registry_mut(|registry| {
                registry
                    .winlink_mut(first)
                    .unwrap()
                    .flags = WinLinkFlags::BELL;
                registry
                    .winlink_mut(second)
                    .unwrap()
                    .flags = WinLinkFlags::SILENCE;
                let first_window = registry
                    .winlink(first)
                    .unwrap()
                    .window_key();
                let second_window = registry
                    .winlink(second)
                    .unwrap()
                    .window_key();

                // When
                registry
                    .winlinks_mut()
                    .swap_link_windows(first, second);

                // Then
                let first_link = registry
                    .winlink(first)
                    .unwrap();
                let second_link = registry
                    .winlink(second)
                    .unwrap();
                assert_eq!(first_link.window_key(), second_window, "first window association");
                assert_eq!(second_link.window_key(), first_window, "second window association");
                assert_eq!(
                    (first_link.key, first_link.idx, first_link.session, first_link.flags),
                    (Some(first), 2, first_session, WinLinkFlags::BELL),
                    "first link identity and alerts"
                );
                assert_eq!(
                    (second_link.key, second_link.idx, second_link.session, second_link.flags),
                    (Some(second), 5, second_session, WinLinkFlags::SILENCE),
                    "second link identity and alerts"
                );
            });
        }
    }
}
