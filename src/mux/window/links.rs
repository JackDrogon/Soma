#![allow(unsafe_code)]

use super::*;

impl Session {
    pub(crate) fn winlink_keys(&self) -> impl DoubleEndedIterator<Item = WinLinkKey> + '_ {
        self.windows
            .values()
            .copied()
    }

    pub(crate) fn winlink_at_index(&self, index: i32) -> Option<WinLinkKey> {
        if index < 0 {
            crate::fatalx!("bad index");
        }
        self.windows
            .get(&index)
            .copied()
    }

    pub(crate) fn next_winlink_key(&self, index: i32) -> Option<WinLinkKey> {
        self.windows
            .range((Bound::Excluded(index), Bound::Unbounded))
            .next()
            .map(|(_, &key)| key)
    }

    pub(crate) fn previous_winlink_key(&self, index: i32) -> Option<WinLinkKey> {
        self.windows
            .range(..index)
            .next_back()
            .map(|(_, &key)| key)
    }
}

/// Session-owned links ordered by window index.
pub type WinLinkMap = BTreeMap<i32, WinLinkKey>;

/// Most recently visited link is at the front.
pub type WinLinkStack = Vec<WinLinkKey>;

/// Resolve a link without extending a registry borrow across callbacks.
pub(crate) unsafe fn winlink_pointer(model: ModelHandle, key: WinLinkKey) -> *mut WinLink {
    model
        .state()
        .with_registry(|registry| match registry.winlink(key) {
            Some(winlink) => ptr::from_ref(winlink).cast_mut(),
            None => ptr::null_mut(),
        })
}

pub(super) fn next_free_index(winlinks: &WinLinkMap, start_index: i32) -> Option<i32> {
    let mut index = start_index;
    loop {
        if !winlinks.contains_key(&index) {
            return Some(index);
        }
        if index == INT_MAX {
            index = 0;
        } else {
            index += 1;
        }
        if index == start_index {
            break;
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurrentLinkChange {
    Missing,
    Unchanged,
    Changed(Option<WinLinkKey>),
}

fn window_release_link(core: &CoreState, key: WindowKey, source: &[u8]) {
    let references = core.with_registry(|registry| {
        registry
            .window_registry()
            .window_references(key)
    });
    if references == 1 {
        let mut target = FindState::default();
        target.fill_from_window(core, key, FindFlags::empty());
        let mut payload = NotificationData::new();
        payload.set_target_keys(core, &target);
        payload.set_window_key(core, b"window", key);
        core.events()
            .fire(Notification::WindowClosed(payload));
    }
    let remaining = core.with_registry_mut(|registry| {
        if registry
            .release_window_link(key)
            .is_err()
        {
            return None;
        }
        let usage = registry.window_usage(key)?;
        Some(usage.links + usage.pins)
    });
    let Some(remaining) = remaining else {
        crate::fatalx!("failed to release window link");
    };
    let id = core.with_registry(|registry| {
        registry
            .window(key)
            .expect("released window disappeared")
            .id
            .get()
    });
    crate::log_debug!("window_release_link: @{} {}, now {}", id, LogBytes::new(source), remaining,);
    if remaining == 0 {
        core.windows()
            .destroy_window(key);
    }
}

pub(crate) fn winlink_set_window(core: &CoreState, link_key: WinLinkKey, key: WindowKey) {
    let previous = core.with_registry(|registry| {
        registry
            .winlink(link_key)
            .expect("registered link disappeared")
            .window_key()
    });
    if previous == Some(key) {
        return;
    }
    if let Some(previous) = previous {
        core.with_registry_mut(|registry| {
            registry
                .window_mut(previous)
                .expect("linked window disappeared")
                .remove_winlink_key(link_key);
        });
        window_release_link(core, previous, b"winlink_set_window");
    }
    core.with_registry_mut(|registry| {
        registry
            .window_mut(key)
            .expect("linked window disappeared")
            .winlinks
            .push(link_key);
        registry
            .winlink_mut(link_key)
            .expect("registered link disappeared")
            .window_key = Some(key);
        registry
            .retain_window_link(key)
            .unwrap_or_else(|_| crate::fatalx!("failed to retain window link"));
    });
}

pub(crate) fn winlink_remove(core: &CoreState, key: WinLinkKey, detached: Option<&mut WinLinkMap>) {
    let (window, session, index) = core.with_registry(|registry| {
        let link = registry
            .winlink(key)
            .expect("removed link disappeared");
        (
            link.window_key(),
            link.session_key()
                .expect("link owner key"),
            link.idx,
        )
    });
    if let Some(window) = window {
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .expect("linked window disappeared")
                .remove_winlink_key(key);
        });
        window_release_link(core, window, b"winlink_remove");
    }
    match detached {
        Some(links) => {
            links.remove(&index);
        }
        None => core.with_registry_mut(|registry| {
            registry
                .session_mut(session)
                .expect("link owner disappeared")
                .windows
                .remove(&index);
        }),
    }
    core.try_defer_free(DeferredFree::WinLink(key))
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
}

pub(crate) fn winlink_clear_flags(core: &CoreState, key: WinLinkKey) {
    let window_key = core.with_registry(|registry| {
        registry
            .winlink(key)
            .expect("registered link disappeared")
            .window_key()
            .expect("registered link has no window key")
    });
    let links = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("linked window disappeared");
        window.flags &= !WINDOW_ALERTFLAGS;
        window
            .winlinks
            .clone()
    });
    for key in links {
        let session = core.with_registry_mut(|registry| {
            let link = registry
                .winlink_mut(key)
                .expect("reverse link disappeared");
            if link.flags & WINLINK_ALERTFLAGS == 0 {
                return None;
            }
            link.flags &= !WINLINK_ALERTFLAGS;
            Some(link.session)
        });
        if let Some(key) = session {
            crate::app::server_actions::ServerActions::new(core).status_session(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::runtime::slots::GenerationalKey;

    use super::*;

    mod reverse_links {
        use super::*;

        /// Given sparse session indexes, when traversing links, then numeric index order wins over insertion order.
        #[test]
        fn session_links_keep_sparse_index_order() {
            // Given
            let core = crate::app::core::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"ordered", 0);
            core.with_registry_mut(|registry| {
                let high = WinLinksMut::new(registry)
                    .add_winlink(session, 9, core.handle())
                    .unwrap();
                let low = WinLinksMut::new(registry)
                    .add_winlink(session, 2, core.handle())
                    .unwrap();
                let owner = registry
                    .session(session)
                    .unwrap();

                // When / Then
                assert_eq!(
                    owner
                        .winlink_keys()
                        .collect::<Vec<_>>(),
                    [low, high]
                );
                assert_eq!(owner.next_winlink_key(2), Some(high));
                assert_eq!(owner.previous_winlink_key(9), Some(low));
                assert_eq!(owner.next_winlink_key(9), None);
                assert_eq!(owner.previous_winlink_key(2), None);
                assert_eq!(owner.winlink_at_index(3), None);
            });
        }

        /// Given reverse links in insertion order, when the middle link is removed, then survivors keep order.
        #[test]
        fn removing_a_link_preserves_survivor_order() {
            // Given
            let keys = [1, 2, 3].map(|slot| WinLinkKey::from_parts(slot, 1).unwrap());
            let mut window = window_empty();
            window
                .winlinks
                .extend(keys);

            // When
            window.remove_winlink_key(keys[1]);

            // Then
            assert_eq!(
                window
                    .winlink_keys()
                    .collect::<Vec<_>>(),
                [keys[0], keys[2]],
                "{keys:?}"
            );
        }
    }

    #[test]
    fn next_free_index_skips_occupied_indexes_and_wraps_at_the_limit() {
        let key = WinLinkKey::from_parts(1, 1).unwrap();
        let mut links = WinLinkMap::new();
        assert_eq!(next_free_index(&links, 4), Some(4));
        links.insert(4, key);
        links.insert(5, key);
        links.insert(INT_MAX, key);
        links.insert(0, key);
        assert_eq!(next_free_index(&links, 4), Some(6));
        assert_eq!(next_free_index(&links, INT_MAX), Some(1));
    }

    #[test]
    fn link_allocation_shuffle_and_swap_keep_keys_indexes_and_reference_counts() {
        let core = crate::app::core::test_core();
        let session = crate::mux::session::fixtures::register_session(&core, 0, b"links", 0);
        core.with_registry_mut(|registry| {
            let first = WinLinksMut::new(registry)
                .add_winlink(session, 2, core.handle())
                .unwrap();
            let second = WinLinksMut::new(registry)
                .add_winlink(session, 3, core.handle())
                .unwrap();
            assert_eq!(WinLinksMut::new(registry).add_winlink(session, 2, core.handle()), None);
            let automatic = WinLinksMut::new(registry)
                .add_winlink(session, -3, core.handle())
                .unwrap();
            assert_eq!(
                registry
                    .winlink(automatic)
                    .unwrap()
                    .idx,
                4
            );
            assert_eq!(WinLinksMut::new(registry).shuffle_winlinks_up(session, first, true), Some(2));
            let owner = registry
                .session(session)
                .unwrap();
            assert_eq!(owner.winlink_at_index(2), None);
            assert_eq!(owner.winlink_at_index(3), Some(first));
            assert_eq!(
                registry
                    .winlink(second)
                    .unwrap()
                    .idx,
                4
            );
            assert_eq!(
                registry
                    .winlink(automatic)
                    .unwrap()
                    .idx,
                5
            );
            let mut windows = Vec::new();
            for link in [first, second] {
                let key = registry
                    .try_insert_window(Box::new(window_empty()))
                    .unwrap_or_else(|_| panic!("window fixture"));
                let window = registry
                    .window_mut(key)
                    .unwrap();
                window.key = Some(key);
                window
                    .winlinks
                    .push(link);
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .window_key = Some(key);
                registry
                    .retain_window_link(key)
                    .unwrap();
                windows.push(key);
            }
            let usages = [registry.window_usage(windows[0]), registry.window_usage(windows[1])];
            WinLinksMut::new(registry).swap_link_windows(first, second);
            assert_eq!(
                registry
                    .winlink(first)
                    .unwrap()
                    .window_key(),
                Some(windows[1])
            );
            let window = registry
                .window(windows[0])
                .unwrap();
            assert_eq!(
                window
                    .winlink_keys()
                    .collect::<Vec<_>>(),
                [second]
            );
            assert_eq!(usages, [registry.window_usage(windows[0]), registry.window_usage(windows[1])]);
            WinLinksMut::new(registry).swap_link_windows(first, second);
            assert_eq!(
                registry
                    .winlink(first)
                    .unwrap()
                    .window_key(),
                Some(windows[0])
            );
        });
    }
}
