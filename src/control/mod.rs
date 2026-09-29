mod input;
mod notification;
mod output;
mod reply;
mod state;
mod subscription;
mod transport;

pub mod notify;

use crate::app::core::CoreState;
use crate::mux::model::ClientKey;

/// Borrowed orchestration context for one control client.
#[derive(Clone, Copy)]
pub(crate) struct ControlCtx<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl CoreState {
    /// Borrows control orchestration for one registered client.
    pub(crate) fn control(&self, client: ClientKey) -> ControlCtx<'_> {
        ControlCtx {
            core: self,
            client,
        }
    }
}

pub use output::control_write_output;
pub(crate) use reply::ControlGuard;
pub(crate) use state::ControlWindowSize;
pub use state::{ControlState, control_reset_pane};
pub use transport::control_wait_exit;
pub(crate) use transport::{control_dispatch, control_endpoint_event, control_lifecycle_dispatch};

#[cfg(test)]
pub(super) mod tests {
    use std::mem::{ManuallyDrop, MaybeUninit};
    use std::ptr;

    use crate::app::server_client::Client;
    use crate::platform::libc_bindings::setenv;

    use super::reply::ControlLine;
    use super::state::{ControlBlockKind, ControlState};

    pub(super) struct OwnedControlState(pub(super) *mut ControlState);

    impl OwnedControlState {
        pub(super) fn new() -> Self {
            Self(Box::into_raw(ControlState::new()))
        }

        pub(super) unsafe fn push_reply(&self, line: Vec<u8>) -> u64 {
            let line = ControlLine::new(|writer| writer.bytes(&line));
            self.push_control_line(line)
        }

        pub(super) unsafe fn push_control_line(&self, line: ControlLine) -> u64 {
            let state = self.0;
            let charge = line.charge();
            let sequence = (&mut *state).append_block(ControlBlockKind::Reply(line));
            (*state).queued_reply_bytes += charge;
            sequence
        }
    }

    impl Drop for OwnedControlState {
        fn drop(&mut self) {
            unsafe {
                drop(Box::from_raw(self.0));
            }
        }
    }

    pub(super) fn control_client(state: *mut ControlState) -> *mut Client {
        let mut storage = Box::new(MaybeUninit::<Client>::uninit());
        let client = storage
            .as_mut_ptr()
            .cast::<Client>();
        unsafe {
            ptr::write(&raw mut (*client).name, Some(bstr::BString::from(b"control-alloc")));
            ptr::write(&raw mut (*client).control_state, Some(Box::from_raw(state)));
        }
        let _ = ManuallyDrop::new(storage);
        client
    }

    pub(super) unsafe fn release_control_client(client: *mut Client) {
        let state = (*client)
            .control_state
            .take()
            .expect("control test client lost its state");
        let _ = Box::into_raw(state);
        (*client).name = None;
    }

    pub(super) fn arm_deferred_reserve_fault() {
        if std::env::var("SOMA_CONTROL_ALLOC_SITE").as_deref() != Ok("reserve") {
            return;
        }
        unsafe {
            setenv(
                b"SOMA_CONTROL_ALLOC_ARMED\0"
                    .as_ptr()
                    .cast(),
                b"1\0"
                    .as_ptr()
                    .cast(),
                1,
            );
        }
    }
}
