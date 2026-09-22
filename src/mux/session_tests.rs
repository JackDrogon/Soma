use crate::app::core::CoreState;
use crate::app::server::server_message_tests::global_options_guard;
use crate::config::options::options_create;
use crate::environment::environ_create;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, Deadlines};
use crate::runtime::slots::GenerationalKey;

use super::*;

struct RegisteredSession {
    _core: Box<CoreState>,
    handle: CoreHandle,
    key: SessionKey,
    pointer: *mut session,
}

impl RegisteredSession {
    fn new(attached: u_int) -> Self {
        let core = Box::new(CoreState::new());
        let handle = core.handle();
        let (key, pointer) = unsafe { insert_session(handle, attached) };
        Self {
            _core: core,
            handle,
            key,
            pointer,
        }
    }

    fn owner(&self) -> DeadlineOwner {
        DeadlineOwner::Session(self.key)
    }

    fn is_armed(&self) -> bool {
        unsafe {
            self.handle
                .is_armed(self.owner(), DeadlineKind::SessionLock)
        }
    }
}

impl Drop for RegisteredSession {
    fn drop(&mut self) {
        unsafe {
            self.handle.remove_deadline_owner(self.owner());
            let _ = self
                .handle
                .with_registry(|registry| registry.remove_session(self.key));
        }
    }
}

unsafe fn insert_session(handle: CoreHandle, attached: u_int) -> (SessionKey, *mut session) {
    let mut owner = Box::new(zeroed_session());
    owner.model = Some(handle);
    owner.attached = attached;
    owner.lock_deadline_order = Some(handle.allocate_deadline_order().unwrap());
    let pointer = owner.as_mut() as *mut session;
    let key = handle.with_registry(|registry| {
        let key = registry
            .try_insert_session(owner)
            .unwrap_or_else(|_| panic!("test session registry is full"));
        registry.session_mut(key).unwrap().key = Some(key);
        key
    });
    (key, pointer)
}

#[test]
fn lock_deadline_rearm_reuses_rank_and_one_registration() {
    let runtime = crate::runtime::build_current_thread().unwrap();
    let _entered = runtime.enter();
    let fixture = RegisteredSession::new(1);
    let order = unsafe { (*fixture.pointer).lock_deadline_order };

    unsafe {
        session_sync_lock_deadline(fixture.pointer, 30);
        assert!(fixture.is_armed());
        session_sync_lock_deadline(fixture.pointer, 60);
        assert!(fixture.is_armed());
        assert_eq!((*fixture.pointer).lock_deadline_order, order);
        assert_eq!(fixture.handle.remove_deadline_owner(fixture.owner()), 1);
    }
}

#[test]
fn lock_deadline_disarms_when_session_is_detached_or_disabled() {
    let runtime = crate::runtime::build_current_thread().unwrap();
    let _entered = runtime.enter();
    let fixture = RegisteredSession::new(1);

    unsafe {
        session_sync_lock_deadline(fixture.pointer, 30);
        (*fixture.pointer).attached = 0;
        session_sync_lock_deadline(fixture.pointer, 30);
        assert!(!fixture.is_armed());

        (*fixture.pointer).attached = 1;
        session_sync_lock_deadline(fixture.pointer, 30);
        session_sync_lock_deadline(fixture.pointer, 0);
        assert!(!fixture.is_armed());
    }
}

#[test]
fn session_owner_removal_drops_armed_lock_deadline() {
    let runtime = crate::runtime::build_current_thread().unwrap();
    let _entered = runtime.enter();
    let fixture = RegisteredSession::new(1);

    unsafe {
        session_sync_lock_deadline(fixture.pointer, 30);
        assert!(fixture.is_armed());
        session_remove_deadline_owner(fixture.pointer);
        assert!(!fixture.is_armed());
    }
}

#[test]
fn stale_session_slot_deadline_does_not_resolve_or_dispatch() {
    let runtime = crate::runtime::build_current_thread().unwrap();
    let _entered = runtime.enter();
    let fixture = RegisteredSession::new(1);
    let old_key = fixture.key;
    let old_order = unsafe { (*fixture.pointer).lock_deadline_order.unwrap() };
    let now = Instant::now();
    let mut deadlines = Deadlines::default();
    deadlines
        .try_register(
            DeadlineOwner::Session(old_key),
            DeadlineKind::SessionLock,
            old_order,
            now,
        )
        .unwrap();
    let cutoff = deadlines.revision_cutoff();
    let due = deadlines.pop_due(now, cutoff).unwrap();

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
        fixture.handle.with_registry(|registry| {
            registry
                .session_mut(old_key)
                .map(|session| session as *mut session)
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
        (*fixture.pointer).name = xstrdup(b"deferred-test\0".as_ptr().cast());
        (*fixture.pointer).environ = environ_create();
        (*fixture.pointer).options = options_create(std::ptr::null_mut());
        (*fixture.pointer).references = 1;

        session_free_deferred(fixture.pointer);
        assert!(
            fixture
                .handle
                .with_registry(|registry| registry.session(fixture.key).is_some())
        );

        (*fixture.pointer).references = 0;
        session_free_deferred(fixture.pointer);
        assert!(
            fixture
                .handle
                .with_registry(|registry| registry.session(fixture.key).is_none())
        );
    }
    fixture.pointer = std::ptr::null_mut();
}
