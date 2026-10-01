#![allow(unsafe_code)]

use std::ptr;

use bstr::BString;

use crate::app::core::CoreHandle;
use crate::config::options::{OptionOwner, OptionStore};
use crate::environment::Environment;
use crate::mux::SessionId;
use crate::mux::model::{SessionKey, WinLinkKey};
use crate::mux::window::{WinLink, WinLinkMap, WinLinkStack};
use crate::platform::libc_bindings::termios;
use crate::runtime::deadline::DeadlineDispatchOrder;

use super::SessionTime;

pub struct Session {
    pub id: SessionId,
    pub(crate) model: Option<CoreHandle>,
    pub(crate) key: Option<SessionKey>,
    pub name: BString,
    pub cwd: Option<BString>,
    pub creation_time: SessionTime,
    pub last_attached_time: SessionTime,
    pub activity_time: SessionTime,
    pub(crate) lock_deadline_order: Option<DeadlineDispatchOrder>,
    pub curw: Option<WinLinkKey>,
    pub lastw: WinLinkStack,
    pub windows: WinLinkMap,
    pub statusat: i32,
    pub statuslines: u32,
    pub options: Box<OptionStore>,
    pub flags: SessionFlags,
    pub attached: u32,
    pub tio: Option<Box<termios>>,
    pub environ: Box<Environment>,
}

bitflags::bitflags! {
    /// Session alert state, matching the fixed tmux session flag bits.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct SessionFlags: i32 {
        const ALERTED = 0x1;
    }
}

impl Session {
    pub(super) fn new(environment: Box<Environment>) -> Self {
        Self {
            id: SessionId::new(0),
            model: None,
            key: None,
            name: BString::default(),
            cwd: None,
            creation_time: SessionTime::default(),
            last_attached_time: SessionTime::default(),
            activity_time: SessionTime::default(),
            lock_deadline_order: None,
            curw: None,
            lastw: WinLinkStack::new(),
            windows: WinLinkMap::new(),
            statusat: 0,
            statuslines: 0,
            options: Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION))),
            flags: SessionFlags::empty(),
            attached: 0,
            tio: None,
            environ: environment,
        }
    }

    pub(super) fn initialize_lock(&mut self, order: DeadlineDispatchOrder) {
        self.lock_deadline_order = Some(order);
    }

    pub(super) fn lock_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.lock_deadline_order
    }

    /// Records wall-clock attach time at the existing sampling point.
    pub fn set_attached_time(&mut self) {
        self.last_attached_time = SessionTime::now();
    }

    /// Returns the stored current-winlink key without checking whether it still resolves.
    #[inline]
    pub(crate) fn current_key(&self) -> Option<WinLinkKey> {
        self.curw
    }

    /// The role handle of this registered session.
    pub(crate) fn model(&self) -> CoreHandle {
        self.model
            .expect("registered session has no model owner")
    }

    /// Names this registered session as the start of an option lookup.
    pub(crate) fn option_owner(&self) -> OptionOwner {
        OptionOwner::Session(
            self.key
                .expect("registered session has no model key"),
        )
    }

    /// Returns the current winlink without changing session history.
    #[inline]
    pub fn current(&self) -> *mut WinLink {
        let Some(key) = self.current_key() else {
            return ptr::null_mut();
        };
        self.winlink(key)
    }

    /// Assigns the current winlink without selection side effects.
    #[inline]
    pub fn assign_current(&mut self, winlink: Option<&WinLink>) {
        self.curw = winlink.and_then(|winlink| winlink.key);
    }

    /// Returns the stored previous-winlink key without checking whether it still resolves.
    #[inline]
    pub(crate) fn last_link_key(&self) -> Option<WinLinkKey> {
        self.lastw
            .first()
            .copied()
    }

    fn winlink(&self, key: WinLinkKey) -> *mut WinLink {
        let model = self.model();
        // SAFETY: a registered session's handle names the live core, which owns every linked winlink.
        unsafe { crate::mux::window::winlink_pointer(model, key) }
    }
}

pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: i32 = 0x8;

#[cfg(test)]
mod tests {
    use crate::mux::session::tests::RegisteredSession;
    use crate::mux::window::winlink_remove;

    #[test]
    fn detached_current_link_remains_addressable_until_session_teardown() {
        let fixture = RegisteredSession::new(0);
        let core = &fixture._core;
        let link_key = core.with_registry_mut(|registry| {
            let key = registry
                .winlinks_mut()
                .add_winlink(fixture.key, 0, core.handle())
                .unwrap();
            registry
                .session_mut(fixture.key)
                .unwrap()
                .curw = Some(key);
            key
        });
        winlink_remove(core, link_key, None);
        core.with_registry(|registry| {
            let session = registry
                .session(fixture.key)
                .unwrap();
            let current = registry
                .winlink(
                    session
                        .current_key()
                        .unwrap(),
                )
                .unwrap();
            assert!(
                session
                    .windows
                    .is_empty()
            );
            assert_eq!(session.current_key(), Some(link_key));
            assert_eq!(current.idx, 0);
            assert_eq!(current.key, Some(link_key));
        });
        let owner = core.with_registry_mut(|registry| {
            registry
                .session_mut(fixture.key)
                .unwrap()
                .assign_current(None);
            registry.remove_winlink(link_key)
        });
        drop(owner.expect("deferred winlink owner disappeared"));
        core.with_registry(|registry| {
            let session = registry
                .session(fixture.key)
                .unwrap();
            assert!(
                session
                    .current_key()
                    .is_none()
            );
        });
    }
}
