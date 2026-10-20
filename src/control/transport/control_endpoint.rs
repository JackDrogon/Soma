use std::cell::{Ref, RefCell, RefMut};
use std::os::fd::OwnedFd;
use std::rc::Rc;

use crate::runtime::ModelLink;
use crate::runtime::NativeEndpoint;

/// Owns a stable endpoint through its close barrier; `-CC` shares one owner between both directions.
/// Mirrors the aliased `control_state::read_event`/`write_event` in `control_start()` and `control_stop()`.
#[derive(Clone)]
pub(in crate::control) struct ControlEndpoint {
    endpoint: Rc<RefCell<NativeEndpoint>>,
}

impl ControlEndpoint {
    /// Takes `fd` into a pending native endpoint with explicit initial read/write gates.
    /// Corresponds to event creation in `control_start()`; the owning turn admits it later.
    pub(in crate::control) fn new(fd: OwnedFd, model: ModelLink, read: bool, write: bool) -> Self {
        let endpoint = NativeEndpoint::create(fd, model, read, write);
        Self {
            endpoint: Rc::new(RefCell::new(endpoint)),
        }
    }

    /// Borrows the shared endpoint until the returned guard drops; do not retain it across callbacks.
    ///
    /// # Panics
    /// Panics if any alias currently holds an exclusive endpoint borrow.
    pub(in crate::control) fn borrow(&self) -> Ref<'_, NativeEndpoint> {
        self.endpoint
            .borrow()
    }

    /// Exclusively borrows the endpoint; release the guard before re-entering control or finalizing its owner.
    ///
    /// # Panics
    /// Panics if any alias currently holds an endpoint borrow.
    pub(in crate::control) fn borrow_mut(&self) -> RefMut<'_, NativeEndpoint> {
        self.endpoint
            .borrow_mut()
    }

    /// Whether both directions share one endpoint allocation, so admission and close must run only once.
    pub(in crate::control) fn shares_owner(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.endpoint, &other.endpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::{ControlEndpoint, ModelLink};
    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::control::test_support::queued_client;
    use crate::control::transport::ControlOutput;
    use crate::runtime::EndpointOwner;
    use crate::runtime::test_support::receive_input;
    use std::os::unix::net::UnixStream;

    /// Given shared or separate control directions, when owners are visited, then each endpoint is visited once.
    #[test]
    fn shared_endpoint_is_visited_once() {
        run_role(|| async {
            let core = test_core();
            let root = core.shared_state();
            let key = queued_client(&root);
            let mut driver = RoleDriver::start(core).expect("test driver");
            for shared in [true, false] {
                // Given
                let (read_socket, mut read_peer) = UnixStream::pair().expect("control read socket");
                let (write_socket, mut write_peer) = UnixStream::pair().expect("control write socket");
                let read = ControlEndpoint::new(read_socket.into(), ModelLink::Control(key), true, shared);
                let write = if shared {
                    read.clone()
                } else {
                    ControlEndpoint::new(write_socket.into(), ModelLink::Control(key), true, true)
                };
                receive_input(&mut driver, |edit| edit(&mut read.borrow_mut()), &mut read_peer, b"read").await;
                if !shared {
                    receive_input(&mut driver, |edit| edit(&mut write.borrow_mut()), &mut write_peer, b"write")
                        .await;
                    write
                        .borrow_mut()
                        .set_read_enabled(false);
                }
                let store = root
                    .control_borrow()
                    .store();
                store
                    .state_mut(key)
                    .expect("control state")
                    .install_endpoints(Some(read), ControlOutput::Endpoint(write));
                // When
                let mut visited = Vec::new();
                crate::app::resource_census::visit_owned_endpoints(&root, |owner, endpoint| {
                    assert_eq!(owner, EndpointOwner::Control(key));
                    visited.push(
                        endpoint
                            .ingress()
                            .to_vec(),
                    );
                    false
                });

                // Then
                let expected: Vec<Vec<u8>> = if shared {
                    vec![b"read".to_vec()]
                } else {
                    vec![b"read".to_vec(), b"write".to_vec()]
                };
                assert_eq!(visited, expected, "shared={shared}");
                let mut stopped = 0;
                crate::app::resource_census::visit_owned_endpoints(&root, |_, _| {
                    stopped += 1;
                    true
                });
                assert_eq!(stopped, 1, "visitor ignored its stop result");
            }
            driver
                .shutdown()
                .await
                .expect("test shutdown");
        })
        .expect("test runtime");
    }
}
