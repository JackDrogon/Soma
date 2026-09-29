mod group;
mod lifecycle;
mod panes;
mod selection;
mod session;
mod sync;

pub use group::*;
pub use lifecycle::*;
pub use panes::*;
pub use selection::*;
pub use session::*;
pub use sync::*;

#[cfg(test)]
pub(super) mod tests {
    use std::ptr;

    use crate::app::core::{CoreHandle, CoreState};
    use crate::mux::model::SessionKey;
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

    use super::{Session, new_session};

    pub(super) struct RegisteredSession {
        pub(super) _core: Box<CoreState>,
        pub(super) handle: CoreHandle,
        pub(super) key: SessionKey,
        pub(super) pointer: *mut Session,
    }

    impl RegisteredSession {
        pub(super) fn new(attached: u32) -> Self {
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

        pub(super) fn owner(&self) -> DeadlineOwner {
            DeadlineOwner::Session(self.key)
        }

        pub(super) fn is_armed(&self) -> bool {
            unsafe {
                self.handle
                    .is_armed(self.owner(), DeadlineKind::SessionLock)
            }
        }
    }

    impl Drop for RegisteredSession {
        fn drop(&mut self) {
            if self
                .pointer
                .is_null()
            {
                return;
            }
            unsafe {
                self.handle
                    .remove_deadline_owner(self.owner());
                let _ = self
                    .handle
                    .with_registry(|registry| {
                        while let Some(pins) = registry.session_pins(self.key) {
                            if pins == 0 {
                                break;
                            }
                            registry
                                .unpin_session(self.key)
                                .expect("failed to release test session pin");
                        }
                        registry.remove_session(self.key)
                    });
            }
        }
    }

    pub(super) unsafe fn insert_session(handle: CoreHandle, attached: u32) -> (SessionKey, *mut Session) {
        let mut owner = Box::new(new_session(Box::default()));
        owner.model = Some(handle);
        owner.attached = attached;
        owner.lock_deadline_order = Some(
            handle
                .allocate_deadline_order()
                .unwrap(),
        );
        let pointer = owner.as_mut() as *mut Session;
        let key = handle.with_registry(|registry| {
            let key = registry
                .try_insert_session(owner)
                .unwrap_or_else(|_| panic!("test session registry is full"));
            registry
                .session_mut(key)
                .unwrap()
                .key = Some(key);
            registry
                .unpin_session(key)
                .expect("failed to release initial test session pin");
            key
        });
        (key, pointer)
    }

    pub(super) fn forget_pointer(fixture: &mut RegisteredSession) {
        fixture.pointer = ptr::null_mut();
    }
}
