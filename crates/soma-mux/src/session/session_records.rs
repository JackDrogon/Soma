use std::ops::Bound;

use soma_kernel::model_key::{SessionGroupKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::mux_id::SessionId;
use soma_text::c_string::c_string_bytes;
use soma_text::strtonum;

use crate::model_registry::ModelRegistry;
use crate::window::flags::WinLinkFlags;
use crate::window::win_link::WinLink;

/// Session and group queries during a single registry borrow, without root effects.
#[derive(Clone, Copy)]
pub struct SessionRecords<'a> {
    registry: &'a ModelRegistry,
}

impl<'a> SessionRecords<'a> {
    /// Borrows model storage without retaining sessions or permitting notification effects.
    pub fn new(registry: &'a ModelRegistry) -> Self {
        Self {
            registry,
        }
    }

    /// Tests whether window references differ from the session or group's expected ownership.
    /// Port of `session_is_linked()`: the window must already belong to the session,
    /// and both it and any group must be registered. Temporary pins count as references.
    pub fn window_is_linked(&self, session: SessionKey, window: WindowKey) -> bool {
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

    /// Distinguishes publicly indexed sessions from storage retained after destruction.
    /// Port of `session_alive()`; missing or detached keys are not alive.
    pub fn is_alive(&self, key: SessionKey) -> bool {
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

    /// Borrows the current link for this registry borrow, even if removed from the session map.
    /// Returns `None` for missing session storage, no selection, or a stale link key.
    pub fn current(&self, key: SessionKey) -> Option<&'a WinLink> {
        self.registry
            .winlink(
                self.registry
                    .session(key)?
                    .current_key()?,
            )
    }

    /// Borrows the most recently used link without changing selection or history.
    /// Returns `None` for a missing session, empty history, or stale history head.
    pub fn last_link(&self, key: SessionKey) -> Option<&'a WinLink> {
        self.registry
            .winlink(
                self.registry
                    .session(key)?
                    .last_link_key()?,
            )
    }

    /// Resolves `$n` up to the first NUL against the public session index.
    /// Port of `session_find_by_id_str()`; absent prefixes, invalid or out-of-range
    /// numbers, and unindexed IDs return `None` without changing model state.
    pub fn key_by_id_text(&self, text: &[u8]) -> Option<SessionKey> {
        let text = c_string_bytes(text);
        let digits = text.strip_prefix(b"$")?;
        let id = strtonum::strtonum(digits, 0, i64::from(u32::MAX)).ok()?;
        self.registry
            .session_key_by_id(SessionId::new(id as u32))
    }

    /// Tests live window links for membership in the given session.
    /// Port of `session_has()`; missing or destroyed windows and unmatched links return false.
    pub fn has_window(&self, session: SessionKey, window: WindowKey) -> bool {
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

    /// Finds the next or previous link in window-index order, wrapping at either end.
    /// Ports the lookup portions of `session_next()` and `session_previous()`;
    /// alert filtering may include the current link after wrapping. Returns `None`
    /// if the session/current link is missing or no map entry matches. Map keys must be live.
    pub fn adjacent_winlink(&self, key: SessionKey, forward: bool, alerts_only: bool) -> Option<WinLinkKey> {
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

    /// Finds the session's group in byte-name order without retaining either owner.
    /// Port of `session_group_contains()`; returns `None` for an ungrouped key.
    /// Indexed groups must remain registered throughout this borrow.
    pub fn group_for(&self, session: SessionKey) -> Option<SessionGroupKey> {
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

    /// Sums the cached attached-client counts, not merely the number of attached members.
    /// Port of `session_group_attached_count()`; the group and all members must be registered.
    pub fn group_attached_count(&self, key: SessionGroupKey) -> u32 {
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

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{MuxFixture, register_session};

    #[test]
    fn key_by_id_text_preserves_number_bounds_and_byte_syntax() {
        let fixture = MuxFixture::bare();
        let mux = fixture.mux();
        let first = register_session(mux, 0, b"first", 0);
        let last = register_session(mux, u32::MAX, b"last", 0);
        mux.with_registry_mut(|registry| {
            assert_eq!(registry.index_session(first), None);
            assert_eq!(registry.index_session(last), None);
        });

        mux.with_registry(|registry| {
            let records = registry.session_records();
            for (text, expected) in [
                (b"$0".as_slice(), Some(first)),
                (b"$4294967295", Some(last)),
                (b"$-0", Some(first)),
                (b"$ \t+000", Some(first)),
                (b"$+4294967295", Some(last)),
                (b"$0\0ignored", Some(first)),
                (b"$", None),
                (b"0", None),
                (b"$-1", None),
                (b"$4294967296", None),
                (b"$9223372036854775808", None),
                (b"$0 ", None),
                (b"$0x", None),
                (b"$\xff0", None),
                (b"$1", None),
            ] {
                assert_eq!(records.key_by_id_text(text), expected, "{text:?}");
            }
        });

        mux.with_registry_mut(|registry| {
            registry.detach_session_indices(last);
            assert_eq!(
                registry
                    .session_records()
                    .key_by_id_text(b"$4294967295"),
                None
            );
        });
    }
}
