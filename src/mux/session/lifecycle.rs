use std::ffi::{CStr, c_char};
use std::ptr;
use std::time::Duration;

use bstr::BString;
use tokio::time::Instant;

use crate::app::core::{CoreHandle, DeferredFree};
use crate::app::log::LogBytes;
use crate::app::server_fn::server_lock_session;
use crate::config::options::{OptionStore, number as option_number};
use crate::environment::Environment;
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::SessionId;
use crate::mux::resize::recalculate_sizes;
use crate::mux::window::{WinLinkMap, WinLinkStack};
use crate::mux::window::{
    winlink_pointer, winlink_remove, winlink_stack_remove, winlinks_empty, winlinks_first,
};
use crate::platform::bytes::c_string_bytes;
use crate::platform::libc_bindings::{termios, timeval};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::ui::status::status_update_cache;

use super::{
    Session, SessionFlags, SessionTime, session_group_remove, sessions_find, sessions_insert, sessions_remove,
};

macro_rules! c_bytes {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
}

impl Session {
    pub(super) unsafe fn remove_deadline_owner(&self) {
        let key = self
            .key
            .expect("registered session has no model key");
        self.model()
            .remove_deadline_owner(DeadlineOwner::Session(key));
    }

    pub(super) unsafe fn sync_lock_deadline(&self, lock_after_seconds: u64) {
        let model = self.model();
        let key = self
            .key
            .expect("registered session has no model key");
        let owner = DeadlineOwner::Session(key);
        model.disarm(owner, DeadlineKind::SessionLock);
        if self.attached == 0 || lock_after_seconds == 0 {
            return;
        }
        let order = self
            .lock_deadline_order
            .expect("registered session has no deadline order");
        model
            .try_arm(
                owner,
                DeadlineKind::SessionLock,
                order,
                Instant::now() + Duration::from_secs(lock_after_seconds),
            )
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}

#[cfg(test)]
pub(crate) unsafe fn session_test_reference_count(session_pointer: *mut Session) -> usize {
    let session = &*session_pointer;
    let (model, key) = session.registry_identity();
    model
        .with_registry(|registry| registry.session_pins(key))
        .expect("test session disappeared")
}

#[cfg(test)]
pub(crate) unsafe fn session_test_fixture(
    model: CoreHandle,
    id: u32,
    name: &[u8],
    references: usize,
) -> *mut Session {
    let mut owner = Box::new(new_session(Box::default()));
    owner.id = SessionId::new(id);
    owner.model = Some(model);
    owner.name = BString::from(name);
    let session_pointer = owner.as_mut() as *mut Session;
    let key = model.with_registry(|registry| {
        let key = registry
            .try_insert_session(owner)
            .unwrap_or_else(|_| panic!("test session registry is full"));
        registry
            .session_mut(key)
            .expect("new test session disappeared")
            .key = Some(key);
        let mut current = registry
            .session_pins(key)
            .expect("new test session disappeared");
        while current < references {
            current = registry
                .pin_session(key)
                .expect("failed to pin test session");
        }
        while current > references {
            current = registry
                .unpin_session(key)
                .expect("failed to unpin test session");
        }
        key
    });
    debug_assert_eq!((*session_pointer).key, Some(key));
    session_pointer
}

pub(super) fn new_session(environment: Box<Environment>) -> Session {
    Session {
        id: SessionId::new(0),
        model: None,
        key: None,
        name: BString::default(),
        cwd: None,
        creation_time: SessionTime::default(),
        last_attached_time: SessionTime::default(),
        activity_time: SessionTime::default(),
        last_activity_time: SessionTime::default(),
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

pub unsafe fn session_create(
    model: CoreHandle,
    prefix: Option<&[u8]>,
    name: Option<&[u8]>,
    cwd: Option<&[u8]>,
    environment: Box<Environment>,
    options: Box<OptionStore>,
    termios: *mut termios,
) -> *mut Session {
    let mut owner = Box::new(new_session(environment));
    owner.model = Some(model);
    owner.lock_deadline_order = Some(
        model
            .allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("session deadline order exhausted")),
    );
    let session_pointer = owner.as_mut() as *mut Session;
    (*session_pointer).cwd = cwd.map(|cwd| BString::from(c_string_bytes(cwd)));
    (*session_pointer).options = options;
    if !termios.is_null() {
        (*session_pointer).tio = Some(Box::new(ptr::read(termios)));
    }
    if let Some(name) = name {
        (*session_pointer).name = BString::from(c_string_bytes(name));
        (*session_pointer).id = model.with_registry(|registry| registry.allocate_session_id());
    } else {
        loop {
            (*session_pointer).id = model.with_registry(|registry| registry.allocate_session_id());
            let generated = if let Some(prefix) = prefix {
                let mut generated = c_string_bytes(prefix).to_vec();
                generated.extend_from_slice(format!("-{}", (*session_pointer).id.get()).as_bytes());
                generated
            } else {
                (*session_pointer)
                    .id
                    .get()
                    .to_string()
                    .into_bytes()
            };
            (*session_pointer).name = BString::from(generated);
            if sessions_find(session_pointer).is_null() {
                break;
            }
        }
    }
    let key = model.with_registry(|registry| {
        let key = registry
            .try_insert_session(owner)
            .unwrap_or_else(|_| crate::fatalx!("session registry full"));
        registry
            .session_mut(key)
            .expect("newly registered session disappeared")
            .key = Some(key);
        key
    });
    debug_assert_eq!((*session_pointer).key, Some(key));
    status_update_cache(session_pointer);

    sessions_insert(session_pointer);
    crate::log_debug!(
        "new session {} ${}",
        LogBytes(
            (*session_pointer)
                .name
                .as_slice()
        ),
        (*session_pointer)
            .id
            .get(),
    );
    let creation_time = SessionTime::now();
    (*session_pointer).creation_time = creation_time;
    let mut creation_time = timeval {
        tv_sec: creation_time.tv_sec,
        tv_usec: creation_time.tv_usec,
    };
    session_update_activity(session_pointer, &raw mut creation_time);
    session_pointer
}

pub unsafe fn session_add_ref(session_pointer: *mut Session, source: *const c_char) {
    let (model, key) = (&*session_pointer).registry_identity();
    let references = model
        .with_registry(|registry| registry.pin_session(key))
        .unwrap_or_else(|_| crate::fatalx!("failed to pin session"));
    let session = &*session_pointer;
    crate::log_debug!(
        "session_add_ref: {} {}, now {}",
        LogBytes(
            session
                .name
                .as_slice()
        ),
        LogBytes::new(c_bytes!(source)),
        references,
    );
}

pub unsafe fn session_remove_ref(session_pointer: *mut Session, source: *const c_char) {
    let (model, key) = (&*session_pointer).registry_identity();
    let references = model
        .with_registry(|registry| registry.unpin_session(key))
        .unwrap_or_else(|_| crate::fatalx!("failed to unpin session"));
    let session = &*session_pointer;
    crate::log_debug!(
        "session_remove_ref: {} {}, now {}",
        LogBytes(
            session
                .name
                .as_slice()
        ),
        LogBytes::new(c_bytes!(source)),
        references,
    );
    if references == 0 {
        model
            .try_defer_free(DeferredFree::Session(key))
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}

pub(crate) unsafe fn session_free_deferred(session_pointer: *mut Session) {
    let (model, key) = (&*session_pointer).registry_identity();
    let references = model
        .with_registry(|registry| registry.session_pins(key))
        .expect("session registry entry disappeared before final free");
    let session = &*session_pointer;
    crate::log_debug!(
        "session {} freed ({} references)",
        LogBytes(
            session
                .name
                .as_slice()
        ),
        references,
    );
    if references == 0 {
        let owner = model
            .with_registry(|registry| registry.remove_session(key))
            .expect("session registry entry disappeared before final free");
        assert_eq!(owner.as_ref() as *const Session, session_pointer as *const Session);
        drop(owner);
    }
}

pub unsafe fn session_destroy(session_pointer: *mut Session, notify: i32, source: *const c_char) {
    let session = &mut *session_pointer;
    crate::log_debug!(
        "session {} destroyed ({})",
        LogBytes(
            session
                .name
                .as_slice()
        ),
        LogBytes::new(c_bytes!(source)),
    );
    if session
        .current()
        .is_null()
    {
        return;
    }
    session.remove_deadline_owner();
    {
        let session = &mut *session_pointer;
        session.assign_current(None);
    }
    sessions_remove(session_pointer);
    if notify != 0 {
        events_fire(Notification::SessionClosed(NotificationData::for_session(&mut *session_pointer)));
    }
    session_group_remove(session_pointer);
    let session = &mut *session_pointer;
    while let Some(&link) = session
        .lastw
        .first()
    {
        let link = winlink_pointer(session.model(), link);
        winlink_stack_remove(&raw mut session.lastw, link);
    }
    while {
        let session = &mut *session_pointer;
        winlinks_empty(&raw mut session.windows) == 0
    } {
        let winlink = {
            let session = &mut *session_pointer;
            winlinks_first(&raw mut session.windows)
        };
        events_fire(Notification::WindowUnlinked(NotificationData::for_winlink(&mut *winlink)));
        let session = &mut *session_pointer;
        winlink_remove(&raw mut session.windows, winlink);
    }
    session_remove_ref(session_pointer, b"session_destroy\0".as_ptr() as *const c_char);
}

pub(crate) unsafe fn session_handle_deadline(session_pointer: *mut Session, due: DueDeadline) {
    let Some(key) = (*session_pointer).key else {
        return;
    };
    if due.owner != DeadlineOwner::Session(key) || due.kind != DeadlineKind::SessionLock {
        return;
    }
    if (*session_pointer).attached == 0 {
        return;
    }
    crate::log_debug!(
        "session {} locked, activity time {}",
        LogBytes(
            (*session_pointer)
                .name
                .as_slice()
        ),
        (*session_pointer)
            .activity_time
            .tv_sec,
    );
    server_lock_session(session_pointer);
    recalculate_sizes();
}

pub unsafe fn session_update_activity(session_pointer: *mut Session, source_time: *mut timeval) {
    (*session_pointer).activity_time = if source_time.is_null() {
        SessionTime::now()
    } else {
        (*source_time).into()
    };
    crate::log_debug!(
        "session ${} {} activity {}.{:06}",
        (*session_pointer)
            .id
            .get(),
        LogBytes(
            (*session_pointer)
                .name
                .as_slice()
        ),
        (*session_pointer)
            .activity_time
            .tv_sec,
        (*session_pointer)
            .activity_time
            .tv_usec,
    );
    let session = &*session_pointer;
    let model = session.model();
    let owner = session.option_owner();
    let lock_after_seconds = option_number(model.state(), owner, b"lock-after-time") as u64;
    (*session_pointer).sync_lock_deadline(lock_after_seconds);
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use tokio::time::Instant;

    use crate::app::server::tests::message::global_options_guard;
    use crate::config::options::OptionStore;
    use crate::mux::session::tests::{RegisteredSession, forget_pointer, insert_session};
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, Deadlines};
    use crate::runtime::slots::GenerationalKey;

    use super::*;

    #[test]
    fn lock_deadline_rearm_reuses_rank_and_one_registration() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let order = unsafe { (*fixture.pointer).lock_deadline_order };

        unsafe {
            (*fixture.pointer).sync_lock_deadline(30);
            assert!(fixture.is_armed());
            (*fixture.pointer).sync_lock_deadline(60);
            assert!(fixture.is_armed());
            assert_eq!((*fixture.pointer).lock_deadline_order, order);
            assert_eq!(
                fixture
                    .handle
                    .remove_deadline_owner(fixture.owner()),
                1
            );
        }
    }

    #[test]
    fn lock_deadline_disarms_when_session_is_detached_or_disabled() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);

        unsafe {
            (*fixture.pointer).sync_lock_deadline(30);
            (*fixture.pointer).attached = 0;
            (*fixture.pointer).sync_lock_deadline(30);
            assert!(!fixture.is_armed());

            (*fixture.pointer).attached = 1;
            (*fixture.pointer).sync_lock_deadline(30);
            (*fixture.pointer).sync_lock_deadline(0);
            assert!(!fixture.is_armed());
        }
    }

    #[test]
    fn session_owner_removal_drops_armed_lock_deadline() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);

        unsafe {
            (*fixture.pointer).sync_lock_deadline(30);
            assert!(fixture.is_armed());
            (*fixture.pointer).remove_deadline_owner();
            assert!(!fixture.is_armed());
        }
    }

    #[test]
    fn stale_session_slot_deadline_does_not_resolve_or_dispatch() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = RegisteredSession::new(1);
        let old_key = fixture.key;
        let old_order = unsafe {
            (*fixture.pointer)
                .lock_deadline_order
                .unwrap()
        };
        let now = Instant::now();
        let mut deadlines = Deadlines::default();
        deadlines
            .try_register(DeadlineOwner::Session(old_key), DeadlineKind::SessionLock, old_order, now)
            .unwrap();
        let cutoff = deadlines.revision_cutoff();
        let due = deadlines
            .pop_due(now, cutoff)
            .unwrap();

        let old_owner = unsafe {
            fixture
                .handle
                .with_registry(|registry| registry.remove_session(old_key))
                .unwrap()
        };
        drop(old_owner);
        let (replacement_key, replacement) = unsafe { insert_session(fixture.handle, 1) };
        assert_eq!(replacement_key.slot(), old_key.slot());
        assert_ne!(replacement_key.generation(), old_key.generation());

        let resolved = unsafe {
            fixture
                .handle
                .with_registry(|registry| {
                    registry
                        .session_mut(old_key)
                        .map(|session| session as *mut Session)
                })
        };
        assert!(resolved.is_none());
        unsafe { session_handle_deadline(replacement, due) };

        unsafe {
            fixture
                .handle
                .with_registry(|registry| registry.remove_session(replacement_key))
                .unwrap();
        }
    }

    #[test]
    fn deferred_free_rechecks_references_before_removing_registry_owner() {
        let _options = global_options_guard();
        let mut fixture = RegisteredSession::new(0);
        unsafe {
            (*fixture.pointer).name = BString::from(b"deferred-test");
            (*fixture.pointer).options =
                Box::new(OptionStore::new(Some(crate::config::options::OptionScope::SESSION)));
            session_add_ref(fixture.pointer, c"test".as_ptr());

            session_free_deferred(fixture.pointer);
            assert!(
                fixture
                    .handle
                    .with_registry(|registry| registry
                        .session(fixture.key)
                        .is_some())
            );

            session_remove_ref(fixture.pointer, c"test".as_ptr());
            session_free_deferred(fixture.pointer);
            assert!(
                fixture
                    .handle
                    .with_registry(|registry| registry
                        .session(fixture.key)
                        .is_none())
            );
        }
        forget_pointer(&mut fixture);
    }
}
