use crate::kernel::model_key::WinLinkKey;
use std::collections::BTreeMap;

/// Session-owned links ordered by window index.
/// Mirrors tmux's `struct winlinks` RB tree; keys refer to registry-owned links and do not pin windows.
pub type WinLinkMap = BTreeMap<i32, WinLinkKey>;

/// Most recently visited link is at the front.
/// Mirrors tmux's `struct winlink_stack`; membership is paired with the link's `VISITED` flag.
pub type WinLinkStack = Vec<WinLinkKey>;

/// Result of committing session window selection, carrying the old key only on a change.
/// `Missing` means no candidate was supplied; this value owns no link and emits no notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentLinkChange {
    Missing,
    Unchanged,
    Changed(Option<WinLinkKey>),
}

#[cfg(test)]
mod tests {
    use crate::mux::test_support::MuxFixture;
    use crate::mux::test_support::window_empty;
    use crate::mux::window::WinLinksMut;

    #[test]
    fn link_allocation_shuffle_and_swap_keep_keys_indexes_and_reference_counts() {
        let fixture = MuxFixture::bare();
        let session = crate::mux::test_support::register_session(fixture.mux(), 0, b"links", 0);
        fixture
            .mux()
            .with_registry_mut(|registry| {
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
                    let key = registry.insert_window(window_empty());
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
