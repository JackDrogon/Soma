//! The control layer's fixture for this crate's tests and other crates' tests.

use crate::client::ClientBorrow;
use crate::events::test_support::EventsFixture;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::model_key::{ClientKey, SessionKey};

use super::{ControlBorrow, ControlState, ControlStore};

/// The events fixture's stores plus the control protocol store: the two parts of the control bundle.
pub struct ControlFixture {
    events: EventsFixture,
    store: ControlStore,
}

impl ControlFixture {
    /// Fresh stores without option defaults, as an empty role root starts them.
    pub fn new() -> Self {
        Self {
            events: EventsFixture::new(),
            store: ControlStore::new(),
        }
    }

    /// The control bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> ControlBorrow<'_> {
        ControlBorrow::new(
            self.events
                .borrow(),
            &self.store,
        )
    }

    /// The events fixture below, for its format, client and mux steps.
    pub fn events(&self) -> &EventsFixture {
        &self.events
    }

    /// Installs every non-command option default, as the root's option initialization does.
    pub fn install_option_defaults(&self) {
        self.events
            .formats()
            .mux_fixture()
            .install_option_defaults();
    }

    /// Inserts a named client with no flags and no session.
    pub fn client(&self, name: &[u8]) -> ClientKey {
        self.client_with(name, ClientFlags::empty(), None)
    }

    /// Inserts a named client with `flags`, attached to `session` without attachment side effects.
    pub fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        crate::client::test_support::insert_client(
            self.borrow()
                .clients(),
            name,
            flags,
            session,
        )
    }

    /// A client whose output waits behind one pane block, so its replies stay observable.
    pub fn queued_client(&self) -> ClientKey {
        let key = self.client(b"control-ordering");
        install_queued(self.borrow(), key);
        key
    }

    /// Reply bytes still owned by the client, in public protocol production order.
    pub fn replies(&self, client: ClientKey) -> Vec<Vec<u8>> {
        reply_lines(
            self.borrow()
                .clients(),
            &self.store,
            client,
        )
    }
}

/// Gives a registered client a control state whose output waits behind one pane block, so replies and notifications
/// queue in the state instead of being written.
pub fn install_queued(control: ControlBorrow<'_>, key: ClientKey) {
    let mut state = ControlState::new();
    control_state::block_output(&mut state);
    control
        .store()
        .install(key, state);
}

/// Named forwarder to the store's crate-private installation step.
pub mod control_store {
    use crate::control::{ControlState, ControlStore};
    use crate::kernel::model_key::ClientKey;

    pub fn install(store: &ControlStore, client: ClientKey, state: ControlState) {
        store.install(client, state);
    }
}

/// Named forwarders to the control state's module-private steps.
pub mod control_state {
    use std::os::fd::OwnedFd;

    use super::transport::{ControlEndpoint, ControlLifecycle};
    use crate::control::ControlState;
    use crate::control::control_state::ControlBlockKind;
    use crate::control::transport::ControlOutput;
    use crate::kernel::model_key::MonitorKey;

    /// Appends one pending pane-output block, so later replies queue behind it.
    pub fn block_output(state: &mut ControlState) {
        state.append_block(ControlBlockKind::Output {
            remaining: 1,
        });
    }

    pub fn install_monitor(state: &mut ControlState, monitor: MonitorKey) {
        state.install_monitor(monitor);
    }

    pub fn monitor(state: &ControlState) -> Option<MonitorKey> {
        state.monitor()
    }

    /// Installs no read endpoint and `fd` as the output, classified as the transport's start classifies it.
    pub fn install_output(state: &mut ControlState, fd: OwnedFd) {
        state.install_endpoints(None, ControlOutput::from_descriptor(fd));
    }

    /// Installs `read` and a pollable `write` endpoint, which may be the same shared endpoint.
    pub fn install_endpoints(state: &mut ControlState, read: Option<ControlEndpoint>, write: ControlEndpoint) {
        let read = read.map(ControlEndpoint::into_inner);
        state.install_endpoints(read, ControlOutput::Endpoint(write.into_inner()));
    }

    /// Handles to the distinct endpoints the state owns, in admission order.
    pub fn endpoints(state: &ControlState) -> Vec<ControlEndpoint> {
        state
            .endpoints()
            .cloned()
            .map(ControlEndpoint::wrap)
            .collect()
    }

    pub fn lifecycle(state: &ControlState) -> ControlLifecycle {
        ControlLifecycle::from(
            state
                .transport()
                .lifecycle(),
        )
    }
}

/// The transport names a control state's tests step through, for layers above that cannot see the transport.
pub mod transport {
    use std::cell::{Ref, RefMut};
    use std::os::fd::OwnedFd;

    use crate::runtime::NativeEndpoint;

    /// A handle to a control endpoint, the transport's shared endpoint owner under the same name.
    #[derive(Clone)]
    pub struct ControlEndpoint(crate::control::transport::ControlEndpoint);

    impl ControlEndpoint {
        pub fn new(fd: OwnedFd, read: bool, write: bool) -> Self {
            Self(crate::control::transport::ControlEndpoint::new(fd, read, write))
        }

        pub(super) fn wrap(endpoint: crate::control::transport::ControlEndpoint) -> Self {
            Self(endpoint)
        }

        pub(super) fn into_inner(self) -> crate::control::transport::ControlEndpoint {
            self.0
        }

        pub fn borrow(&self) -> Ref<'_, NativeEndpoint> {
            self.0
                .borrow()
        }

        pub fn borrow_mut(&self) -> RefMut<'_, NativeEndpoint> {
            self.0
                .borrow_mut()
        }
    }

    /// The transport's lifecycle phases under the same names, for comparing a state's phase.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ControlLifecycle {
        OpenPending,
        Active,
        CloseRequested,
        Closing,
        CloseUnopened,
    }

    impl From<crate::control::transport::ControlLifecycle> for ControlLifecycle {
        fn from(lifecycle: crate::control::transport::ControlLifecycle) -> Self {
            use crate::control::transport::ControlLifecycle as Phase;
            match lifecycle {
                Phase::OpenPending => Self::OpenPending,
                Phase::Active => Self::Active,
                Phase::CloseRequested => Self::CloseRequested,
                Phase::Closing => Self::Closing,
                Phase::CloseUnopened => Self::CloseUnopened,
            }
        }
    }
}

/// Reads queued replies from the same client/control stores available during synchronous dispatch.
pub fn reply_lines(inputs: ClientBorrow<'_>, controls: &ControlStore, client: ClientKey) -> Vec<Vec<u8>> {
    inputs.with_clients(|clients| {
        let state = clients
            .client(client)
            .and_then(|_| controls.state(client))
            .expect("control fixture state");
        let replies = state
            .reply_blocks()
            .flatten();
        replies
            .map(|line| {
                line.as_bytes()
                    .to_vec()
            })
            .collect()
    })
}
