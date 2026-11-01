use bstr::BString;
use soma_kernel::model_key::{SessionKey, WinLinkKey, WindowKey};

use super::flags::{WinLinkFlags, WindowFlags};
use super::links::WinLinkStack;
use crate::model_registry::ModelRegistry;

/// One session's indexed reference to a window.
/// Mirrors tmux's `struct winlink`; the registry owns this allocation and the session owns
/// its index/history membership. Attaching it retains one window link, distinct from temporary pins.
/// A new link has no window until the root service commits both association and reverse membership.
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
    pub fn window_key(&self) -> Option<WindowKey> {
        self.window_key
    }

    /// Returns the stored owning-session key without checking whether it still resolves.
    #[inline]
    pub fn session_key(&self) -> Option<SessionKey> {
        Some(self.session)
    }

    /// Port of `winlink_stack_push()`; moves this registered link to its session's MRU head.
    /// Removes an existing visit first, then sets `VISITED`; alert flags and window ownership are preserved.
    ///
    /// # Panics
    /// Panics if the link is unregistered or a visited link is absent from the supplied history.
    pub(super) fn push_to_stack(&mut self, stack: &mut WinLinkStack) {
        self.remove_from_stack(stack);
        stack.insert(
            0,
            self.key
                .expect("registered winlink has no key"),
        );
        self.mark_visited();
    }

    /// Port of `winlink_stack_remove()`; clears this link's visit without changing alerts.
    /// A visited link must be present in the supplied owning-session stack; unvisited links are ignored.
    ///
    /// # Panics
    /// Panics if a visited link is absent from the supplied history.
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

    /// This session's numeric window index, independent of the linked window's public ID.
    pub fn index(&self) -> i32 {
        self.idx
    }

    /// Commits an already chosen index; the caller maintains the session's indexed map.
    pub(crate) fn renumber(&mut self, index: i32) {
        self.idx = index;
    }

    /// Non-owning registry identity, absent until registration binds the link.
    pub fn key(&self) -> Option<WinLinkKey> {
        self.key
    }

    /// Binds allocated registry identity before publishing the owning session's index entry.
    pub(crate) fn bind_key(&mut self, key: WinLinkKey) {
        self.key = Some(key);
    }

    /// Per-session alert and MRU-membership bits, not the linked window's global flags.
    pub fn flags(&self) -> WinLinkFlags {
        self.flags
    }

    /// Clears per-link alert bits while preserving MRU membership and window ownership.
    pub fn clear_alerts(&mut self) {
        self.flags
            .remove(WinLinkFlags::ALERTS);
    }

    /// Copies alerts without importing another link's history membership.
    pub(crate) fn add_alerts(&mut self, flags: WinLinkFlags) {
        self.flags
            .insert(flags & WinLinkFlags::ALERTS);
    }

    /// Marks MRU membership after the caller has placed this link in its session's history.
    pub(crate) fn mark_visited(&mut self) {
        self.flags
            .insert(WinLinkFlags::VISITED);
    }

    /// Clears the MRU-membership bit after history removal; does not change alert bits.
    pub(crate) fn clear_visited(&mut self) {
        self.flags
            .remove(WinLinkFlags::VISITED);
    }

    /// Commits the association; reverse links and reference counts remain registry responsibilities.
    pub(crate) fn link_window(&mut self, key: WindowKey) {
        self.window_key = Some(key);
    }
    /// Port of `window_printable_flags()`; builds alert, current/MRU, marked, modal and zoom markers in that order.
    /// The registered link must have a live session and retained window; `escape` doubles the activity `#`.
    ///
    /// # Panics
    /// Panics if registry identity, owning session, or retained linked-window storage is absent.
    pub fn printable_flags(
        &self,
        registry: &ModelRegistry,
        escape: bool,
        marked: Option<WinLinkKey>,
    ) -> BString {
        let key = self
            .key()
            .expect("registered link has no key");
        let session = registry
            .session(
                self.session_key()
                    .expect("link owner key"),
            )
            .expect("link session disappeared");
        let window = registry
            .window_storage(
                self.window_key()
                    .expect("link has no window"),
            )
            .expect("link window disappeared");
        let mut flags = Vec::with_capacity(9);
        if self
            .flags()
            .contains(WinLinkFlags::ACTIVITY)
        {
            flags.push(b'#');
            if escape {
                flags.push(b'#');
            }
        }
        if self
            .flags()
            .contains(WinLinkFlags::BELL)
        {
            flags.push(b'!');
        }
        if self
            .flags()
            .contains(WinLinkFlags::SILENCE)
        {
            flags.push(b'~');
        }
        if session.current_key() == Some(key) {
            flags.push(b'*');
        }
        if session.last_link_key() == Some(key) {
            flags.push(b'-');
        }
        if marked == Some(key) {
            flags.push(b'M');
        }
        if window
            .modal_key()
            .is_some()
        {
            flags.push(b'O');
        }
        if window
            .flags()
            .contains(WindowFlags::ZOOMED)
        {
            flags.push(b'Z');
        }
        flags.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{MuxFixture, register_session};

    mod alerts {
        use super::*;

        /// Given a visited destination, when alerts are added and cleared, then only alerts change.
        #[test]
        fn adding_masks_source_bits_and_clearing_preserves_other_state() {
            use crate::test_fixtures;
            // Given
            let fixture = MuxFixture::bare();
            let session = register_session(fixture.mux(), 0, b"mask", 0);
            let key = test_fixtures::linked_window(fixture.mux(), session, 0);
            fixture
                .mux()
                .with_registry_mut(|registry| {
                    let link = registry
                        .winlink_mut(key)
                        .unwrap();
                    for source in (0..32).chain([-1]) {
                        link.flags = WinLinkFlags::BELL | WinLinkFlags::VISITED;
                        let flags = WinLinkFlags::from_bits_truncate(source);

                        // When
                        link.add_alerts(flags);

                        // Then
                        let expected =
                            WinLinkFlags::BELL | WinLinkFlags::VISITED | (flags & WinLinkFlags::ALERTS);
                        assert_eq!(link.flags(), expected, "source {source:#x}");
                        link.clear_alerts();
                        assert_eq!(link.flags(), WinLinkFlags::VISITED, "clearing source {source:#x}");
                        link.clear_alerts();
                        assert_eq!(link.flags(), WinLinkFlags::VISITED, "repeated clearing is a no-op");
                    }
                });
        }
    }

    mod history {
        use super::*;

        /// Given a link with alerts, when added twice and removed from history, then visits alone change.
        #[test]
        fn visiting_and_removing_preserve_alerts_without_duplicate_history() {
            use crate::test_fixtures;
            // Given
            let fixture = MuxFixture::bare();
            let session = register_session(fixture.mux(), 0, b"history", 0);
            let key = test_fixtures::linked_window(fixture.mux(), session, 0);
            let mut stack = WinLinkStack::new();
            fixture
                .mux()
                .with_registry_mut(|registry| {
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
            use crate::test_fixtures;
            // Given
            let fixture = MuxFixture::bare();
            let first_session = register_session(fixture.mux(), 0, b"first", 0);
            let second_session = register_session(fixture.mux(), 1, b"second", 0);
            let first = test_fixtures::linked_window(fixture.mux(), first_session, 2);
            let second = test_fixtures::linked_window(fixture.mux(), second_session, 5);
            fixture
                .mux()
                .with_registry_mut(|registry| {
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
