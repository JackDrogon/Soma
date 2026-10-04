use super::*;
use crate::mux::model::ModelRegistry;

/// Indexed winlink commits within one exclusive registry borrow.
pub(crate) struct WinLinksMut<'a> {
    registry: &'a mut ModelRegistry,
}

impl<'a> WinLinksMut<'a> {
    pub(crate) fn new(registry: &'a mut ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(crate) fn swap_link_windows(&mut self, first: WinLinkKey, second: WinLinkKey) {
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

    pub(crate) fn remove_history(&mut self, session: SessionKey, link: WinLinkKey) {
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

    pub(crate) fn add_winlink(&mut self, session: SessionKey, index: i32) -> Option<WinLinkKey> {
        let registry = &mut *self.registry;
        let owner = registry
            .session(session)
            .expect("link owner disappeared");
        let index = if index < 0 {
            owner.next_free_window_index(-index - 1)?
        } else if owner
            .windows()
            .contains_key(&index)
        {
            return None;
        } else {
            index
        };
        let link = Box::new(WinLink::new(index, session));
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

    pub(crate) fn shuffle_winlinks_up(
        &mut self,
        session: SessionKey,
        link: WinLinkKey,
        before: bool,
    ) -> Option<i32> {
        let registry = &mut *self.registry;
        let index = registry
            .winlink(link)
            .expect("registered link disappeared")
            .index()
            + i32::from(!before);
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

    mod registration {
        use super::*;

        /// Given an occupied window index, when adding links, then only index conflicts remain fallible.
        #[test]
        fn duplicate_indexes_are_rejected_and_automatic_indexes_are_bound() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"links", 0);
            core.with_registry_mut(|registry| {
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
