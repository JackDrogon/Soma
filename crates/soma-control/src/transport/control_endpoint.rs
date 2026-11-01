use std::cell::{Ref, RefCell, RefMut};
use std::os::fd::OwnedFd;
use std::rc::Rc;

use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;

/// Owns a stable endpoint through its close barrier; `-CC` shares one owner between both directions.
/// Mirrors the aliased `control_state::read_event`/`write_event` in `control_start()` and `control_stop()`.
#[derive(Clone)]
pub(crate) struct ControlEndpoint {
    endpoint: Rc<RefCell<NativeEndpoint>>,
}

impl ControlEndpoint {
    /// Takes `fd` into a pending native endpoint with explicit initial read/write gates.
    /// Corresponds to event creation in `control_start()`; the owning turn admits it later.
    pub(crate) fn new(fd: OwnedFd, read: bool, write: bool) -> Self {
        let endpoint = NativeEndpoint::create(fd, read, write);
        Self {
            endpoint: Rc::new(RefCell::new(endpoint)),
        }
    }

    /// Borrows the shared endpoint until the returned guard drops; do not retain it across callbacks.
    ///
    /// # Panics
    /// Panics if any alias currently holds an exclusive endpoint borrow.
    pub(crate) fn borrow(&self) -> Ref<'_, NativeEndpoint> {
        self.endpoint
            .borrow()
    }

    /// Exclusively borrows the endpoint; release the guard before re-entering control or finalizing its owner.
    ///
    /// # Panics
    /// Panics if any alias currently holds an endpoint borrow.
    pub(crate) fn borrow_mut(&self) -> RefMut<'_, NativeEndpoint> {
        self.endpoint
            .borrow_mut()
    }

    /// Whether both directions share one endpoint allocation, so admission and close must run only once.
    pub(crate) fn shares_owner(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.endpoint, &other.endpoint)
    }
}
