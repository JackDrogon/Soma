use super::*;

impl Session {
    pub(crate) fn winlink_keys(&self) -> impl DoubleEndedIterator<Item = WinLinkKey> + '_ {
        self.windows()
            .values()
            .copied()
    }

    pub(crate) fn winlink_at_index(&self, index: i32) -> Option<WinLinkKey> {
        if index < 0 {
            crate::fatalx!("bad index");
        }
        self.windows()
            .get(&index)
            .copied()
    }

    pub(crate) fn next_winlink_key(&self, index: i32) -> Option<WinLinkKey> {
        self.windows()
            .range((Bound::Excluded(index), Bound::Unbounded))
            .next()
            .map(|(_, &key)| key)
    }

    pub(crate) fn previous_winlink_key(&self, index: i32) -> Option<WinLinkKey> {
        self.windows()
            .range(..index)
            .next_back()
            .map(|(_, &key)| key)
    }
}

/// Session-owned links ordered by window index.
pub type WinLinkMap = BTreeMap<i32, WinLinkKey>;

/// Most recently visited link is at the front.
pub type WinLinkStack = Vec<WinLinkKey>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CurrentLinkChange {
    Missing,
    Unchanged,
    Changed(Option<WinLinkKey>),
}

#[cfg(test)]
mod tests {
    use crate::mux::window::test_support::window_empty;
    use crate::runtime::slots::GenerationalKey;

    use super::*;

    mod reverse_links {
        use super::*;

        /// Given sparse session indexes, when traversing links, then numeric index order wins over insertion order.
        #[test]
        fn session_links_keep_sparse_index_order() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"ordered", 0);
            core.with_registry_mut(|registry| {
                let high = WinLinksMut::new(registry)
                    .add_winlink(session, 9)
                    .unwrap();
                let low = WinLinksMut::new(registry)
                    .add_winlink(session, 2)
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
            for key in keys {
                window.add_winlink_key(key);
            }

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

    mod index_limit {
        use super::*;

        /// Given the last signed index, when allocating it and searching again, then the next index wraps to zero.
        #[test]
        fn maximum_index_is_available_before_wrapping() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"limit", 0);
            core.with_registry_mut(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .next_free_window_index(i32::MAX),
                    Some(i32::MAX)
                );
                // When
                WinLinksMut::new(registry)
                    .add_winlink(session, i32::MAX)
                    .unwrap();
                // Then
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .next_free_window_index(i32::MAX),
                    Some(0)
                );
            });
        }

        /// Given occupied indexes across the signed limit, when searched, then the first free index wins.
        #[test]
        fn occupied_indexes_are_skipped_across_the_limit() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = crate::mux::session::fixtures::register_session(&core, 0, b"occupied", 0);
            core.with_registry_mut(|registry| {
                assert_eq!(
                    registry
                        .session(session)
                        .unwrap()
                        .next_free_window_index(4),
                    Some(4)
                );
                for index in [4, 5, i32::MAX, 0] {
                    WinLinksMut::new(registry)
                        .add_winlink(session, index)
                        .unwrap();
                }
                // When / Then
                let owner = registry
                    .session(session)
                    .unwrap();
                assert_eq!(owner.next_free_window_index(4), Some(6));
                assert_eq!(owner.next_free_window_index(i32::MAX), Some(1));
            });
        }
    }

    #[test]
    fn link_allocation_shuffle_and_swap_keep_keys_indexes_and_reference_counts() {
        let core = crate::app::core::test_support::test_core();
        let session = crate::mux::session::fixtures::register_session(&core, 0, b"links", 0);
        core.with_registry_mut(|registry| {
            let first = WinLinksMut::new(registry)
                .add_winlink(session, 2)
                .unwrap();
            let second = WinLinksMut::new(registry)
                .add_winlink(session, 3)
                .unwrap();
            assert_eq!(WinLinksMut::new(registry).add_winlink(session, 2), None);
            let automatic = WinLinksMut::new(registry)
                .add_winlink(session, -3)
                .unwrap();
            assert_eq!(
                registry
                    .winlink(automatic)
                    .unwrap()
                    .index(),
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
                    .index(),
                4
            );
            assert_eq!(
                registry
                    .winlink(automatic)
                    .unwrap()
                    .index(),
                5
            );
            let mut windows = Vec::new();
            for link in [first, second] {
                let key = registry.insert_window(Box::new(window_empty()));
                let window = registry
                    .window_mut(key)
                    .unwrap();
                window.bind(window.id(), key);
                window.add_winlink_key(link);
                registry
                    .winlink_mut(link)
                    .unwrap()
                    .link_window(key);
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
