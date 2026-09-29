use std::ptr;
use std::time::{SystemTime, UNIX_EPOCH};

use bstr::BString;

use crate::app::core::CoreHandle;
use crate::config::options::{OptionOwner, OptionStore};
use crate::environment::Environment;
use crate::mux::SessionId;
use crate::mux::model::{SessionGroupKey, SessionKey, WinLinkKey};
use crate::mux::window::{WinLink, WinLinkMap, WinLinkStack};
use crate::platform::libc_bindings::{termios, timeval};
use crate::runtime::deadline::DeadlineDispatchOrder;

/// Wall-clock time retains microseconds for activity and creation ordering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionTime {
    pub tv_sec: i64,
    pub tv_usec: i64,
}

impl SessionTime {
    /// Samples wall-clock time with microsecond precision.
    pub fn now() -> Self {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before the Unix epoch");
        Self {
            tv_sec: i64::try_from(elapsed.as_secs()).expect("wall-clock seconds exceed i64"),
            tv_usec: elapsed
                .subsec_micros()
                .into(),
        }
    }
}

impl From<timeval> for SessionTime {
    fn from(time: timeval) -> Self {
        Self {
            tv_sec: time.tv_sec,
            tv_usec: time.tv_usec,
        }
    }
}

pub struct Session {
    pub id: SessionId,
    pub(crate) model: Option<CoreHandle>,
    pub(crate) key: Option<SessionKey>,
    pub name: BString,
    pub cwd: Option<BString>,
    pub creation_time: SessionTime,
    pub last_attached_time: SessionTime,
    pub activity_time: SessionTime,
    pub last_activity_time: SessionTime,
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
    /// Borrows the session-owned tree for APIs that still use raw option handles.
    pub fn options(&self) -> *mut OptionStore {
        ptr::from_ref(
            self.options
                .as_ref(),
        )
        .cast_mut()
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

    /// The most recently selected previous link, if any.
    pub fn last_link(&self) -> *mut WinLink {
        let Some(key) = self.last_link_key() else {
            return ptr::null_mut();
        };
        self.winlink(key)
    }

    fn winlink(&self, key: WinLinkKey) -> *mut WinLink {
        let model = self.model();
        // SAFETY: a registered session's handle names the live core, which owns every linked winlink.
        unsafe { crate::mux::window::winlink_pointer(model, key) }
    }

    pub(super) fn registry_identity(&self) -> (CoreHandle, SessionKey) {
        (
            self.model(),
            self.key
                .expect("registered session has no model key"),
        )
    }
}

pub struct SessionGroup {
    pub name: BString,
    pub sessions: Vec<SessionKey>,
    pub(super) model: CoreHandle,
    pub(super) key: Option<SessionGroupKey>,
}

pub use SessionGroup as session_group;

pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: i32 = 0x8;

#[cfg(test)]
mod tests {
    use crate::mux::session::tests::RegisteredSession;
    use crate::mux::window::{winlink_add, winlink_remove};

    use super::*;

    #[test]
    fn wall_clock_order_retains_microseconds() {
        let earlier = SessionTime {
            tv_sec: 123,
            tv_usec: 1,
        };
        let later = SessionTime {
            tv_sec: 123,
            tv_usec: 2,
        };
        assert!(earlier < later);
        assert_eq!((later.tv_sec, later.tv_usec), (123, 2));
    }

    #[test]
    fn detached_current_link_remains_addressable_until_session_teardown() {
        let fixture = RegisteredSession::new(0);
        unsafe {
            let session_pointer = fixture.pointer;
            let session = &mut *session_pointer;
            let link = winlink_add(&raw mut session.windows, 0);
            session.assign_current(link.as_ref());
            winlink_remove(&raw mut session.windows, link);
            assert!(
                session
                    .windows
                    .is_empty()
            );
            assert_eq!(session.current(), link);
            let current = &*session.current();
            assert_eq!(current.idx, 0);

            session.assign_current(None);
            let key = current
                .key
                .expect("registered winlink must have a key");
            let owner = fixture
                .handle
                .with_registry(|registry| registry.remove_winlink(key));
            drop(owner.expect("deferred winlink owner disappeared"));
            assert!(
                session
                    .current()
                    .is_null()
            );
        }
    }
}
