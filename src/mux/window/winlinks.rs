use super::*;
use crate::mux::model::ModelRegistry;

/// Indexed winlink queries within one registry borrow.
#[derive(Clone, Copy)]
pub(crate) struct WinLinks<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> WinLinks<'a> {
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(crate) fn winlink_by_window(&self, links: &WinLinkMap, window: WindowKey) -> Option<WinLinkKey> {
        links
            .values()
            .copied()
            .find(|&key| {
                self.registry
                    .winlink(key)
                    .is_some_and(|link| link.window_key() == Some(window))
            })
    }

    pub(crate) fn winlink_by_window_id(&self, links: &WinLinkMap, id: WindowId) -> Option<WinLinkKey> {
        links
            .values()
            .copied()
            .find(|&key| {
                let link = self
                    .registry
                    .winlink(key)
                    .expect("session link disappeared");
                let window = self
                    .registry
                    .window(
                        link.window_key()
                            .expect("link has no window"),
                    );
                window.is_some_and(|window| window.id() == id)
            })
    }

    pub(crate) fn advance_winlink(
        &self,
        mut key: WinLinkKey,
        session: SessionKey,
        count: i32,
        forward: bool,
    ) -> WinLinkKey {
        for _ in 0..count {
            let link = self
                .registry
                .winlink(key)
                .expect("ordered link disappeared");
            let owner = self
                .registry
                .session(
                    link.session_key()
                        .expect("link owner key"),
                )
                .expect("link owner disappeared");
            let neighbor = if forward {
                owner.next_winlink_key(link.index())
            } else {
                owner.previous_winlink_key(link.index())
            };
            key = match neighbor {
                Some(key) => key,
                None => {
                    let session = self
                        .registry
                        .session(session)
                        .expect("session disappeared");
                    let mut links = session.winlink_keys();
                    if forward { links.next() } else { links.next_back() }.expect("cycling an empty session")
                }
            };
        }
        key
    }
}
