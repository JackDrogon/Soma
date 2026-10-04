use std::ops::Bound;

use crate::command::arguments::parse_number;
use crate::mux::SessionId;
use crate::mux::model::{ModelRegistry, SessionGroupKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::window::{WinLink, WinLinkFlags};
use crate::platform::bytes::c_string_bytes;

/// Session and group queries during a single registry borrow, without root effects.
#[derive(Clone, Copy)]
pub(crate) struct SessionRecords<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> SessionRecords<'a> {
    pub(crate) fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    pub(crate) fn window_is_linked(&self, session: SessionKey, window: WindowKey) -> bool {
        let references = self
            .registry
            .window_usage(window)
            .expect("registered window disappeared");
        let expected = match self.group_for(session) {
            Some(group) => self
                .registry
                .group(group)
                .expect("registered group disappeared")
                .len(),
            None => 1,
        };
        references.links + references.pins != expected
    }

    pub(crate) fn is_alive(&self, key: SessionKey) -> bool {
        let Some(session) = self
            .registry
            .session(key)
        else {
            return false;
        };
        self.registry
            .session_key_by_name(session.name())
            == Some(key)
    }

    pub(crate) fn current(&self, key: SessionKey) -> Option<&'a WinLink> {
        self.registry
            .winlink(
                self.registry
                    .session(key)?
                    .current_key()?,
            )
    }

    pub(crate) fn last_link(&self, key: SessionKey) -> Option<&'a WinLink> {
        self.registry
            .winlink(
                self.registry
                    .session(key)?
                    .last_link_key()?,
            )
    }

    pub(crate) fn key_by_id_text(&self, text: &[u8]) -> Option<SessionKey> {
        let text = c_string_bytes(text);
        let digits = text.strip_prefix(b"$")?;
        let id = parse_number(digits, 0, i64::from(u32::MAX)).ok()?;
        self.registry
            .session_key_by_id(SessionId::new(id as u32))
    }

    pub(crate) fn has_window(&self, session: SessionKey, window: WindowKey) -> bool {
        let Some(window) = self
            .registry
            .window(window)
        else {
            return false;
        };
        window
            .winlinks()
            .iter()
            .any(|&key| {
                self.registry
                    .winlink(key)
                    .is_some_and(|link| link.session_key() == Some(session))
            })
    }

    pub(crate) fn adjacent_winlink(
        &self,
        key: SessionKey,
        forward: bool,
        alerts_only: bool,
    ) -> Option<WinLinkKey> {
        let session = self
            .registry
            .session(key)?;
        let index = self
            .current(key)?
            .index();
        let matches = |&&key: &&WinLinkKey| {
            !alerts_only
                || self
                    .registry
                    .winlink(key)
                    .expect("session link disappeared")
                    .flags()
                    .intersects(WinLinkFlags::ALERTS)
        };
        if forward {
            let next = session
                .windows()
                .range((Bound::Excluded(index), Bound::Unbounded));
            let keys = next.map(|(_, key)| key);
            keys.chain(
                session
                    .windows()
                    .values(),
            )
            .find(matches)
            .copied()
        } else {
            let previous = session
                .windows()
                .range(..index)
                .rev();
            let keys = previous.map(|(_, key)| key);
            keys.chain(
                session
                    .windows()
                    .values()
                    .rev(),
            )
            .find(matches)
            .copied()
        }
    }

    pub(crate) fn group_for(&self, session: SessionKey) -> Option<SessionGroupKey> {
        let mut key = self
            .registry
            .first_group();
        while let Some(current) = key {
            let group = self
                .registry
                .group(current)
                .expect("indexed group disappeared");
            if group
                .session_keys()
                .any(|member| member == session)
            {
                return Some(current);
            }
            key = self
                .registry
                .next_group(group.name());
        }
        None
    }

    pub(crate) fn group_attached_count(&self, key: SessionGroupKey) -> u32 {
        let group = self
            .registry
            .group(key)
            .expect("registered group disappeared");
        group
            .session_keys()
            .map(|key| {
                self.registry
                    .session(key)
                    .expect("group member disappeared")
                    .attached()
            })
            .sum()
    }
}
