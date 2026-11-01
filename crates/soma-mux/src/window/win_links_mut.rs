use std::mem;

use soma_kernel::model_key::{SessionKey, WinLinkKey};

use super::links::CurrentLinkChange;
use super::win_link::WinLink;
use crate::model_registry::ModelRegistry;

/// Indexed winlink commits within one exclusive registry borrow.
/// Updates registry-owned relationships only; effects and release notifications belong to root services.
pub struct WinLinksMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> WinLinksMut<'a> {
    /// Lends link commits for this exclusive registry borrow without adding a window link or pin.
    pub(crate) fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Exchanges two live links' window associations and reverse entries, preserving identities and flags.
    /// Both links must have live windows; each window keeps the same link count, so pins/counts are untouched.
    pub fn swap_link_windows(&mut self, first: WinLinkKey, second: WinLinkKey) {
        let registry = &mut *self.registry;
        let first_window = registry
            .winlink(first)
            .expect("registered link disappeared")
            .window_key()
            .expect("registered link has no window");
        let second_window = registry
            .winlink(second)
            .expect("registered link disappeared")
            .window_key()
            .expect("registered link has no window");
        registry
            .window_mut(first_window)
            .expect("linked window disappeared")
            .remove_winlink_key(first);
        registry
            .window_mut(second_window)
            .expect("linked window disappeared")
            .remove_winlink_key(second);
        registry
            .winlink_mut(first)
            .expect("registered link disappeared")
            .link_window(second_window);
        registry
            .window_mut(second_window)
            .expect("linked window disappeared")
            .add_winlink_key(first);
        registry
            .winlink_mut(second)
            .expect("registered link disappeared")
            .link_window(first_window);
        registry
            .window_mut(first_window)
            .expect("linked window disappeared")
            .add_winlink_key(second);
    }

    /// Commits session selection and MRU history, recording the old current link as visited.
    /// Ports the selection commit used by `session_set_current()`; a supplied key must belong to the session.
    /// Reports absent, unchanged or changed selection without firing notifications or updating activity.
    pub(crate) fn set_current_winlink(
        &mut self,
        session: SessionKey,
        key: Option<WinLinkKey>,
    ) -> CurrentLinkChange {
        let Some(key) = key else {
            return CurrentLinkChange::Missing;
        };
        let registry = &mut *self.registry;
        let owner = registry
            .session_mut(session)
            .expect("registered session disappeared");
        let previous = owner.current_key();
        if previous == Some(key) {
            return CurrentLinkChange::Unchanged;
        }
        let mut history = mem::take(owner.last_windows_mut());
        registry
            .winlink_mut(key)
            .expect("selected link disappeared")
            .remove_from_stack(&mut history);
        if let Some(previous) = previous {
            registry
                .winlink_mut(previous)
                .expect("previous link disappeared")
                .push_to_stack(&mut history);
        }
        let owner = registry
            .session_mut(session)
            .expect("registered session disappeared");
        *owner.last_windows_mut() = history;
        owner.set_current_key(Some(key));
        CurrentLinkChange::Changed(previous)
    }

    /// Removes the link's visit from its live session and clears only `VISITED`.
    /// Port of `winlink_stack_remove()`; an unvisited link is a no-op and current selection is unchanged.
    pub fn remove_history(&mut self, session: SessionKey, link: WinLinkKey) {
        let owner = self
            .registry
            .session_mut(session)
            .expect("link owner disappeared");
        let mut history = mem::take(owner.last_windows_mut());
        self.registry
            .winlink_mut(link)
            .expect("history link disappeared")
            .remove_from_stack(&mut history);
        *self
            .registry
            .session_mut(session)
            .expect("link owner disappeared")
            .last_windows_mut() = history;
    }

    /// Port of `winlink_add()`; registers a windowless link in the live session's index map.
    /// Negative indexes request the next free slot starting at `-index - 1`; explicit collisions
    /// or exhausted automatic allocation return `None`. Window ownership is attached separately.
    pub fn add_winlink(&mut self, session: SessionKey, index: i32) -> Option<WinLinkKey> {
        let registry = &mut *self.registry;
        let owner = registry
            .session(session)
            .expect("link owner disappeared");
        let index = if index < 0 {
            owner.next_free_window_index(-(index + 1))?
        } else if owner
            .windows()
            .contains_key(&index)
        {
            return None;
        } else {
            index
        };
        let link = WinLink::new(index, session);
        let key = registry.insert_winlink(link);
        registry
            .winlink_mut(key)
            .expect("inserted link disappeared")
            .bind_key(key);
        registry
            .session_mut(session)
            .expect("link owner disappeared")
            .windows_mut()
            .insert(index, key);
        Some(key)
    }

    /// Port of `winlink_shuffle_up()`; shifts a contiguous occupied run upward to open an insertion slot.
    /// The link must belong to the live session. Returns the opened index, or `None` if scanning
    /// reaches `i32::MAX`; moves from the highest index down so no link identity or association is lost.
    pub fn shuffle_winlinks_up(&mut self, session: SessionKey, link: WinLinkKey, before: bool) -> Option<i32> {
        let registry = &mut *self.registry;
        let anchor = registry
            .winlink(link)
            .expect("registered link disappeared")
            .index();
        if anchor == i32::MAX {
            return None;
        }
        let index = anchor + i32::from(!before);
        let mut last_index = index;
        let owner = registry
            .session(session)
            .expect("registered session disappeared");
        while last_index < i32::MAX
            && owner
                .windows()
                .contains_key(&last_index)
        {
            last_index += 1;
        }
        if last_index == i32::MAX {
            return None;
        }
        while last_index > index {
            let owner = registry
                .session_mut(session)
                .expect("registered session disappeared");
            let key = owner
                .windows_mut()
                .remove(&(last_index - 1))
                .expect("shuffled link disappeared");
            let link = registry
                .winlink_mut(key)
                .expect("shuffled link disappeared");
            link.renumber(link.index() + 1);
            registry
                .session_mut(session)
                .expect("registered session disappeared")
                .windows_mut()
                .insert(last_index, key);
            last_index -= 1;
        }
        Some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::MuxFixture;

    #[test]
    fn maximum_indexes_allocate_wrap_and_refuse_shuffling_without_changing_links() {
        use crate::test_fixtures;
        let fixture = MuxFixture::bare();
        let session = test_fixtures::register_session(fixture.mux(), 0, b"limits", 0);
        fixture
            .mux()
            .with_registry_mut(|registry| {
                let maximum = WinLinksMut::new(registry)
                    .add_winlink(session, i32::MIN)
                    .unwrap();
                assert_eq!(
                    registry
                        .winlink(maximum)
                        .unwrap()
                        .index(),
                    i32::MAX
                );
                let wrapped = WinLinksMut::new(registry)
                    .add_winlink(session, i32::MIN)
                    .unwrap();
                assert_eq!(
                    registry
                        .winlink(wrapped)
                        .unwrap()
                        .index(),
                    0
                );
                let before = registry
                    .session(session)
                    .unwrap()
                    .windows()
                    .clone();
                for before in [false, true] {
                    assert_eq!(WinLinksMut::new(registry).shuffle_winlinks_up(session, maximum, before), None);
                }
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .windows(),
                    &before
                );
                let penultimate = WinLinksMut::new(registry)
                    .add_winlink(session, i32::MAX - 1)
                    .unwrap();
                assert_eq!(WinLinksMut::new(registry).shuffle_winlinks_up(session, penultimate, true), None);
                assert_eq!(
                    registry
                        .winlink(penultimate)
                        .unwrap()
                        .index(),
                    i32::MAX - 1
                );
                assert_eq!(
                    registry
                        .winlink(maximum)
                        .unwrap()
                        .index(),
                    i32::MAX
                );
            });
    }

    mod registration {
        use super::*;

        /// Given an occupied window index, when adding links, then only index conflicts remain fallible.
        #[test]
        fn duplicate_indexes_are_rejected_and_automatic_indexes_are_bound() {
            use crate::test_fixtures;
            // Given
            let fixture = MuxFixture::bare();
            let session = test_fixtures::register_session(fixture.mux(), 0, b"links", 0);
            fixture
                .mux()
                .with_registry_mut(|registry| {
                    let first = WinLinksMut::new(registry)
                        .add_winlink(session, 3)
                        .unwrap();

                    // When
                    assert_eq!(WinLinksMut::new(registry).add_winlink(session, 3), None);
                    let next = WinLinksMut::new(registry)
                        .add_winlink(session, -4)
                        .unwrap();

                    // Then
                    let owner = registry
                        .session(session)
                        .unwrap();
                    assert_eq!(owner.winlink_at_index(3), Some(first), "existing link stays bound");
                    assert_eq!(owner.winlink_at_index(4), Some(next), "automatic index skips conflicts");
                    let link = registry
                        .winlink(next)
                        .unwrap();
                    assert_eq!(link.key(), Some(next), "new link identity");
                    assert_eq!(link.index(), 4, "new link index");
                });
        }
    }
}
