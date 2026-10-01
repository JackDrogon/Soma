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
            .window_key
            .expect("registered link has no window");
        let second_window = registry
            .winlink(second)
            .expect("registered link disappeared")
            .window_key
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
            .window_key = Some(second_window);
        registry
            .window_mut(second_window)
            .expect("linked window disappeared")
            .winlinks
            .push(first);
        registry
            .winlink_mut(second)
            .expect("registered link disappeared")
            .window_key = Some(first_window);
        registry
            .window_mut(first_window)
            .expect("linked window disappeared")
            .winlinks
            .push(second);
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
        let mut history = mem::take(&mut owner.lastw);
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
        owner.lastw = history;
        owner.curw = Some(key);
        CurrentLinkChange::Changed(previous)
    }

    pub(crate) fn remove_history(&mut self, session: SessionKey, link: WinLinkKey) {
        let owner = self
            .registry
            .session_mut(session)
            .expect("link owner disappeared");
        let mut history = mem::take(&mut owner.lastw);
        self.registry
            .winlink_mut(link)
            .expect("history link disappeared")
            .remove_from_stack(&mut history);
        self.registry
            .session_mut(session)
            .expect("link owner disappeared")
            .lastw = history;
    }

    pub(crate) fn add_winlink(
        &mut self,
        session: SessionKey,
        index: i32,
        model: ModelHandle,
    ) -> Option<WinLinkKey> {
        let registry = &mut *self.registry;
        let links = &registry
            .session(session)
            .expect("link owner disappeared")
            .windows;
        let index = if index < 0 {
            next_free_index(links, -index - 1)?
        } else if links.contains_key(&index) {
            return None;
        } else {
            index
        };
        let link = Box::new(WinLink {
            idx: index,
            model,
            key: None,
            session,
            window_key: None,
            flags: 0,
        });
        let key = registry
            .try_insert_winlink(link)
            .unwrap_or_else(|_| crate::fatalx!("failed to register winlink"));
        registry
            .winlink_mut(key)
            .expect("inserted link disappeared")
            .key = Some(key);
        registry
            .session_mut(session)
            .expect("link owner disappeared")
            .windows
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
            .idx
            + i32::from(!before);
        let mut last_index = index;
        let owner = registry
            .session(session)
            .expect("registered session disappeared");
        while last_index < INT_MAX
            && owner
                .windows
                .contains_key(&last_index)
        {
            last_index += 1;
        }
        if last_index == INT_MAX {
            return None;
        }
        while last_index > index {
            let owner = registry
                .session_mut(session)
                .expect("registered session disappeared");
            let key = owner
                .windows
                .remove(&(last_index - 1))
                .expect("shuffled link disappeared");
            registry
                .winlink_mut(key)
                .expect("shuffled link disappeared")
                .idx += 1;
            registry
                .session_mut(session)
                .expect("registered session disappeared")
                .windows
                .insert(last_index, key);
            last_index -= 1;
        }
        Some(index)
    }
}
