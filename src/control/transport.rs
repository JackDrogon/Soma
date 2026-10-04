use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::read;
use smallvec::SmallVec;
use std::cell::{Ref, RefCell, RefMut};
use std::fs::File;
use std::io::{self, Write};
use std::mem;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;

use crate::app::core::CoreState;
use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{EndpointEvent, NativeEndpoint, begin_close_set, poll_close_set};
use crate::app::server_client::{ClientFlags, ClientView};
use crate::events::monitor::{MonitorRef, monitor_create_client};
use crate::mux::model::ClientKey;
use crate::runtime::BufferLineEnding;
use crate::runtime::buffer::Buffer;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::witness::Descriptor;

use super::input::control_read_lines;
use super::output::ControlOutputQueue;
use super::state::ControlState;
use super::subscription::control_sub_change;

#[derive(Default)]
pub(super) enum ControlOutput {
    #[default]
    Unavailable,
    Endpoint(ControlEndpoint),
    Immediate(Box<ImmediateControlOutput>),
}

#[derive(Debug)]
pub(super) struct ImmediateControlOutput {
    file: Descriptor<File>,
    failed: bool,
}

impl ImmediateControlOutput {
    fn write(&mut self, bytes: &[u8]) {
        let mut sink: &File = &self.file;
        if sink
            .write_all(bytes)
            .is_err()
        {
            self.failed = true;
        }
    }
}

impl ControlOutput {
    /// Chooses immediate or pollable output from the descriptor's actual capabilities.
    pub(super) fn from_descriptor(fd: OwnedFd, model: ModelLink) -> Self {
        if matches!(classify(fd.as_fd()), Ok(FdClass::Immediate(_))) {
            let output = Box::new(ImmediateControlOutput {
                file: Descriptor::owned(File::from(fd)),
                failed: false,
            });
            return Self::Immediate(output);
        }
        Self::Endpoint(ControlEndpoint::new(fd, model, false, true))
    }

    pub(super) fn queue_bytes(&mut self, bytes: &[u8]) {
        match self {
            Self::Unavailable => {}
            Self::Endpoint(endpoint) => endpoint
                .borrow_mut()
                .write(bytes),
            Self::Immediate(output) => output.write(bytes),
        }
    }
    pub(super) fn endpoint(&self) -> Option<&ControlEndpoint> {
        match self {
            Self::Endpoint(endpoint) => Some(endpoint),
            Self::Unavailable | Self::Immediate(_) => None,
        }
    }
}

/// Owns a stable endpoint through its close barrier; `-CC` shares one owner between both directions.
#[derive(Clone)]
pub(super) struct ControlEndpoint {
    endpoint: Rc<RefCell<NativeEndpoint>>,
}

impl ControlEndpoint {
    fn new(fd: OwnedFd, model: ModelLink, read: bool, write: bool) -> Self {
        let endpoint = NativeEndpoint::create(fd, model, read, write);
        Self {
            endpoint: Rc::new(RefCell::new(endpoint)),
        }
    }

    pub(super) fn borrow(&self) -> Ref<'_, NativeEndpoint> {
        self.endpoint
            .borrow()
    }

    pub(super) fn borrow_mut(&self) -> RefMut<'_, NativeEndpoint> {
        self.endpoint
            .borrow_mut()
    }

    pub(super) fn shares_owner(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.endpoint, &other.endpoint)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ControlLifecycle {
    #[default]
    OpenPending,
    Active,
    CloseRequested,
    Closing,
    CloseUnopened,
}

/// Lifecycle state advanced only by the control transport's owning turn.
#[derive(Default)]
pub(super) struct ControlTransportState {
    read_ready: bool,
    read_eof_pending: bool,
    lifecycle: ControlLifecycle,
}

impl ControlTransportState {
    pub(super) fn lifecycle(&self) -> ControlLifecycle {
        self.lifecycle
    }
    fn request_close(&mut self) -> bool {
        if matches!(
            self.lifecycle,
            ControlLifecycle::CloseRequested | ControlLifecycle::Closing | ControlLifecycle::CloseUnopened
        ) {
            return false;
        }
        self.lifecycle = if self.lifecycle == ControlLifecycle::OpenPending {
            ControlLifecycle::CloseUnopened
        } else {
            ControlLifecycle::CloseRequested
        };
        true
    }
}

/// Open and close control endpoints from their owning server turn. Clients
/// remain registered after leaving the active list until every endpoint root
/// of theirs is retired.
pub(crate) fn control_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let core = io.core();
    let clients: Vec<_> = core.with_registry(|registry| {
        registry
            .client_storage_keys()
            .collect()
    });
    for key in clients {
        let transport = ControlTransport::new(core, key);
        let snapshot = core.with_registry(|registry| {
            let state = registry
                .client(key)?
                .control_state()?;
            Some((
                state
                    .endpoints()
                    .cloned()
                    .collect::<Vec<_>>(),
                state
                    .transport()
                    .lifecycle(),
                state
                    .read_endpoint()
                    .cloned(),
                state
                    .output()
                    .endpoint()
                    .cloned(),
                state
                    .transport()
                    .read_ready,
            ))
        });
        let Some((endpoints, lifecycle, read, write, read_ready)) = snapshot else {
            continue;
        };
        let shared = match (&read, &write) {
            (Some(read), Some(write)) => read.shares_owner(write),
            _ => false,
        };
        match lifecycle {
            ControlLifecycle::OpenPending => {
                for endpoint in &endpoints {
                    if !read_ready
                        && !shared
                        && read
                            .as_ref()
                            .is_some_and(|read| read.shares_owner(endpoint))
                    {
                        continue;
                    }
                    endpoint
                        .borrow_mut()
                        .open(io);
                }
                let failed = endpoints
                    .iter()
                    .any(|endpoint| {
                        endpoint
                            .borrow()
                            .terminal()
                            .is_some()
                    });
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(key)
                        && let Some(state) = client.control_state_mut()
                    {
                        state
                            .transport_mut()
                            .lifecycle = ControlLifecycle::Active;
                    }
                });
                if failed {
                    transport.report_open_failure();
                }
            }
            ControlLifecycle::Active => {
                if read_ready
                    && !shared
                    && let Some(read) = &read
                    && read
                        .borrow()
                        .source()
                        .is_none()
                {
                    read.borrow_mut()
                        .open(io);
                    if read
                        .borrow()
                        .terminal()
                        .is_some()
                    {
                        transport.report_open_failure();
                    }
                }
            }
            ControlLifecycle::CloseRequested | ControlLifecycle::Closing | ControlLifecycle::CloseUnopened => {
                let close_unopened = lifecycle == ControlLifecycle::CloseUnopened;
                if lifecycle != ControlLifecycle::Closing {
                    core.with_registry_mut(|registry| {
                        if let Some(state) = registry
                            .client_mut(key)
                            .and_then(|client| client.control_state_mut())
                        {
                            state
                                .transport_mut()
                                .lifecycle = ControlLifecycle::Closing;
                        }
                    });
                }
                let mut borrowed: SmallVec<[_; 2]> = endpoints
                    .iter()
                    .filter(|endpoint| {
                        close_unopened
                            || endpoint
                                .borrow()
                                .source()
                                .is_some()
                    })
                    .map(ControlEndpoint::borrow_mut)
                    .collect();
                let mut close_endpoints: SmallVec<[_; 2]> = borrowed
                    .iter_mut()
                    .map(|endpoint| &mut **endpoint)
                    .collect();
                let result = if lifecycle != ControlLifecycle::Closing {
                    begin_close_set(io, &mut close_endpoints)
                } else {
                    poll_close_set(io, &mut close_endpoints)
                };
                drop(close_endpoints);
                drop(borrowed);
                match result {
                    Ok(CoreStep::Complete) => {
                        drop(read);
                        drop(write);
                        transport.finalize(endpoints);
                    }
                    Err(error) => core.with_registry_mut(|registry| {
                        if let Some(state) = registry
                            .client_mut(key)
                            .and_then(|client| client.control_state_mut())
                        {
                            state.report_close_failure(&error);
                        }
                    }),
                }
            }
        }
    }
}

/// Route an endpoint event to the control client owning `source`.
pub(crate) fn control_endpoint_event(
    io: &mut IoContext<'_>,
    key: ClientKey,
    source: ResourceEpoch,
    event: &EndpointEvent,
) {
    let core = io.core();
    let directions = core.with_registry(|registry| {
        let state = registry
            .client(key)?
            .control_state()?;
        let is_read = state
            .read_endpoint()
            .is_some_and(|read| {
                read.borrow()
                    .is_source(source)
            });
        let is_write = state
            .output()
            .endpoint()
            .is_some_and(|write| {
                write
                    .borrow()
                    .is_source(source)
            });
        Some((is_read, is_write))
    });
    let Some((is_read, is_write)) = directions else { return };
    if !is_read && !is_write {
        return;
    }
    match event {
        EndpointEvent::Output if is_read => control_read_lines(io, key),
        EndpointEvent::WriteProgress {
            ..
        } if is_write => {
            ControlOutputQueue::new(core, key).encode_at_low_watermark();
        }
        EndpointEvent::Terminal {
            ..
        } => core.with_registry_mut(|registry| {
            let Some(client) = registry.client_mut(key) else { return };
            if client
                .flags()
                .contains(ClientFlags::DEAD)
            {
                return;
            }
            if is_read {
                if let Some(state) = client.control_state_mut() {
                    state
                        .transport_mut()
                        .read_eof_pending = true;
                }
            } else {
                client.request_exit();
            }
        }),
        EndpointEvent::Output
        | EndpointEvent::WriteProgress {
            ..
        } => {}
    }
}

// Keep the protocol terminator scan separate from descriptor polling.
fn received_exit_line(buffer: &mut Buffer) -> bool {
    while let Some(line) = buffer.take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF) {
        if line.is_empty() {
            return true;
        }
    }
    false
}

pub fn control_wait_exit(fd: BorrowedFd<'_>) {
    let mut descriptors = [PollFd::new(&fd, PollFlags::IN)];
    let mut buffer = Buffer::new();
    let mut bytes = [0; 8192];
    loop {
        if received_exit_line(&mut buffer) {
            break;
        }

        match poll(&mut descriptors, None).map_err(io::Error::from) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
            Ok(_) => {}
        }

        match read(fd, &mut bytes).map_err(io::Error::from) {
            Ok(0) => break,
            Ok(n) => buffer.append(&bytes[..n]),
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                continue;
            }
            Err(_) => break,
        }
    }
}

/// Endpoint lifecycle orchestration for one registered control client.
#[derive(Clone, Copy)]
pub(super) struct ControlTransport<'a> {
    core: &'a CoreState,
    client: ClientKey,
}

impl<'a> ControlTransport<'a> {
    /// Borrows transport orchestration without retaining descriptors or the client.
    pub(super) fn new(core: &'a CoreState, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Commits pending transport work before encoding output or reporting EOF.
    pub(super) fn dispatch(&self) {
        let pending = self
            .core
            .with_registry_mut(|registry| {
                let client = registry.client_mut(self.client)?;
                let state = client.control_state_mut()?;
                let immediate_failed = match state.output() {
                    ControlOutput::Immediate(output) => output.failed,
                    ControlOutput::Unavailable | ControlOutput::Endpoint(_) => false,
                };
                let encode_requested = state.take_encode_request();
                let read_eof_pending = mem::take(
                    &mut state
                        .transport_mut()
                        .read_eof_pending,
                );
                if immediate_failed {
                    client.request_exit();
                }
                Some((encode_requested, read_eof_pending))
            });
        let Some((encode_requested, read_eof_pending)) = pending else {
            return;
        };
        if encode_requested {
            ControlOutputQueue::new(self.core, self.client).encode_at_low_watermark();
        }
        if read_eof_pending {
            self.core
                .with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(self.client) {
                        client.request_exit();
                    }
                });
        }
    }

    fn report_open_failure(&self) {
        eprintln!("control endpoint open failed");
        self.core
            .with_registry_mut(|registry| {
                if let Some(client) = registry.client_mut(self.client) {
                    client.request_exit();
                }
            });
    }

    /// Takes identified descriptors and installs this client's control endpoints.
    pub(crate) fn start(&self) {
        let (control_control, stdin, mut stdout) = self
            .core
            .with_registry_mut(|registry| {
                let client = registry
                    .client_mut(self.client)
                    .expect("control context client is not registered");
                let control_control = client
                    .flags()
                    .intersects(ClientFlags::CONTROL_CONTROL);
                let identified = client.identified();
                (control_control, identified.take_stdin(), identified.take_stdout())
            });
        if control_control {
            // -CC multiplexes both directions over stdin, so stdout is closed
            // rather than becoming a write target.
            stdout = None;
        }

        let subscription = monitor_create_client(self.core, self.client, control_sub_change);

        let mut state = ControlState::new();
        state.install_monitor(subscription);
        // Reading is enabled by `ready`. The owner pump opens and closes the
        // endpoints that exist; an unidentified direction simply has none.
        let read_endpoint = stdin.map(|stdin| {
            ControlEndpoint::new(stdin.release_ownership(), ModelLink::Control(self.client), false, true)
        });
        let output = if control_control {
            read_endpoint
                .as_ref()
                .map_or(ControlOutput::Unavailable, |read| ControlOutput::Endpoint(read.clone()))
        } else if let Some(stdout) = stdout {
            ControlOutput::from_descriptor(stdout.release_ownership(), ModelLink::Control(self.client))
        } else {
            ControlOutput::Unavailable
        };
        state.install_endpoints(read_endpoint, output);
        if control_control {
            state.queue_bytes(b"\x1BP1000p");
        }

        self.core
            .with_registry_mut(|registry| {
                registry
                    .client_mut(self.client)
                    .expect("control context client is not registered")
                    .install_control_state(state);
            });
    }

    /// Enables reads after the initial control command has completed.
    pub(crate) fn ready(&self) {
        self.core
            .with_registry_mut(|registry| {
                let state = registry
                    .client_mut(self.client)
                    .expect("control context client is not registered")
                    .control_state_mut()
                    .expect("control client missing state");
                state
                    .transport_mut()
                    .read_ready = true;
                if let Some(read) = state.read_endpoint() {
                    read.borrow_mut()
                        .set_read_enabled(true);
                }
            });
    }

    /// Starts the explicit endpoint close barrier without releasing control state early.
    pub(crate) fn stop(&self) {
        let subscription = self
            .core
            .with_registry_mut(|registry| {
                let state = registry
                    .client_mut(self.client)?
                    .control_state_mut()?;
                if !state
                    .transport_mut()
                    .request_close()
                {
                    return None;
                }
                let subscription = state.take_monitor();
                state.take_encode_request();
                if let Some(read) = state.read_endpoint() {
                    read.borrow_mut()
                        .set_read_enabled(false);
                }
                subscription
            });
        if let Some(subscription) = subscription {
            MonitorRef::new(self.core, subscription).remove();
        }
    }

    // Endpoint owners outlive the close barrier, but not the client-close callback.
    fn finalize(&self, endpoints: Vec<ControlEndpoint>) {
        let core = self.core;
        let client_key = self.client;
        let subscription = core.with_registry_mut(|registry| {
            registry
                .client_mut(client_key)?
                .control_state_mut()?
                .take_monitor()
        });
        if let Some(key) = subscription {
            MonitorRef::new(core, key).remove();
        }
        let state = core.with_registry_mut(|registry| {
            let state = registry
                .client_mut(client_key)?
                .take_control_state()?;
            Some(state)
        });
        if let Some(mut state) = state {
            state.reset_offsets();
            drop(state);
            drop(endpoints);
            ClientView::new(core, client_key).control_closed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::buffer::Buffer;

    mod immediate_output {
        use super::*;
        use crate::app::core::test_support::test_core;
        use crate::control::state::ControlState;
        use crate::control::test_support::queued_client;
        use std::fs::OpenOptions;

        /// Given an immediate sink that rejects writes, when dispatch runs, then the client exits without a pollable endpoint.
        #[test]
        fn failed_immediate_writes_request_exit_on_dispatch() {
            // Given
            let core = test_core();
            let client = queued_client(&core);
            let sink = OpenOptions::new()
                .write(true)
                .open("/dev/full")
                .expect("full sink");
            let mut state = ControlState::new();
            state.install_endpoints(
                None,
                ControlOutput::from_descriptor(sink.into(), ModelLink::Control(client)),
            );
            assert!(
                state
                    .endpoints()
                    .next()
                    .is_none()
            );
            state.queue_bytes(b"rejected\xff\n");
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .install_control_state(state);
            });

            // When
            core.control_clients()
                .dispatch();

            // Then
            core.with_registry(|registry| {
                assert!(
                    registry
                        .client(client)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::EXIT)
                );
            });
        }

        /// Given pending encoding and EOF beside a client without control state, when dispatched, then requests are consumed and only the EOF client exits.
        #[test]
        fn dispatch_consumes_pending_requests_and_skips_clients_without_state() {
            // Given
            let core = test_core();
            let client = queued_client(&core);
            let ordinary = crate::app::server_client::test_support::register_test_client(&core, b"ordinary");
            core.with_registry_mut(|registry| {
                let state = registry
                    .client_mut(client)
                    .unwrap()
                    .control_state_mut()
                    .unwrap();
                state.request_encode();
                state
                    .transport_mut()
                    .read_eof_pending = true;
            });

            // When
            core.control_clients()
                .dispatch();
            core.control_clients()
                .dispatch();

            // Then
            core.with_registry_mut(|registry| {
                let control = registry
                    .client_mut(client)
                    .unwrap();
                assert!(
                    control
                        .flags()
                        .contains(ClientFlags::EXIT)
                );
                let state = control
                    .control_state_mut()
                    .unwrap();
                assert!(!state.take_encode_request());
                assert!(
                    !state
                        .transport()
                        .read_eof_pending
                );
                assert!(
                    !registry
                        .client(ordinary)
                        .unwrap()
                        .flags()
                        .contains(ClientFlags::EXIT)
                );
            });
        }
    }

    /// Given shared or separate control directions, when owners are visited, then each endpoint is visited once.
    #[test]
    fn shared_endpoint_is_visited_once() {
        use super::{ControlEndpoint, ControlOutput, ModelLink};
        use crate::app::endpoint::EndpointOwner;
        use std::os::unix::net::UnixStream;

        crate::app::driver::run_role(|| async {
            let core = crate::app::core::test_support::test_core();
            let root = core.shared_state();
            let key = crate::control::test_support::queued_client(&root);
            let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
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
                crate::app::endpoint::test_support::receive_input(
                    &mut driver,
                    |edit| edit(&mut read.borrow_mut()),
                    &mut read_peer,
                    b"read",
                )
                .await;
                if !shared {
                    crate::app::endpoint::test_support::receive_input(
                        &mut driver,
                        |edit| edit(&mut write.borrow_mut()),
                        &mut write_peer,
                        b"write",
                    )
                    .await;
                    write
                        .borrow_mut()
                        .set_read_enabled(false);
                }
                root.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("control client");
                    let state = client
                        .control_state_mut()
                        .expect("control state");
                    state.install_endpoints(Some(read), ControlOutput::Endpoint(write));
                });
                // When
                let mut visited = Vec::new();
                driver
                    .io_context()
                    .visit_owned_endpoints(|owner, endpoint| {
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
                driver
                    .io_context()
                    .visit_owned_endpoints(|_, _| {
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

    /// Given an empty control line and a partial tail, when lines are read, then exit is requested and the tail remains.
    #[test]
    fn read_lines_exit_on_empty_line_and_keep_the_partial_tail() {
        use super::{ClientFlags, ControlEndpoint, ModelLink, control_read_lines};
        use std::os::unix::net::UnixStream;

        // Given
        crate::app::driver::run_role(|| async {
            let core = crate::app::core::test_support::test_core();
            let root = core.shared_state();
            let key = crate::control::test_support::queued_client(&root);
            let (socket, mut peer) = UnixStream::pair().expect("control socket");
            let read = ControlEndpoint::new(socket.into(), ModelLink::Control(key), true, false);
            let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
            crate::app::endpoint::test_support::receive_input(
                &mut driver,
                |edit| edit(&mut read.borrow_mut()),
                &mut peer,
                b"\npartial",
            )
            .await;
            root.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .expect("control client");
                client
                    .control_state_mut()
                    .expect("control state")
                    .install_endpoints(Some(read.clone()), super::ControlOutput::Unavailable);
            });
            // When
            control_read_lines(&mut driver.io_context(), key);

            // Then
            root.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("control client");
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::EXIT),
                    "empty line did not request exit"
                );
            });
            assert_eq!(
                read.borrow()
                    .ingress(),
                b"partial"
            );
            driver
                .shutdown()
                .await
                .expect("test shutdown");
        })
        .expect("test runtime");
    }

    mod exit_wait {
        use std::io::Write;
        use std::os::fd::AsFd;
        use std::os::unix::net::UnixStream;

        /// Given a partial raw line and peer EOF, when waiting exits, then the descriptor stays owned by its caller.
        #[test]
        fn eof_after_a_partial_non_utf8_line_returns_without_closing_the_descriptor() {
            // Given
            let (input, mut peer) = UnixStream::pair().unwrap();
            peer.write_all(b"partial-\xff")
                .unwrap();
            peer.shutdown(std::net::Shutdown::Write)
                .unwrap();
            // When
            super::super::control_wait_exit(input.as_fd());
            // Then
            assert!(rustix::io::fcntl_getfd(&input).is_ok());
        }

        /// Given a completed exit line, when waiting finishes, then the borrowed descriptor remains open.
        #[test]
        fn empty_line_keeps_the_callers_descriptor_open() {
            // Given
            let (mut input, mut peer) = UnixStream::pair().unwrap();
            input
                .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            peer.write_all(b"ignored-\xff\n\n")
                .unwrap();
            // When
            super::super::control_wait_exit(input.as_fd());
            // Then
            input
                .write_all(b"alive")
                .unwrap();
            let mut received = [0; 5];
            std::io::Read::read_exact(&mut peer, &mut received).unwrap();
            assert_eq!(&received, b"alive");
        }
    }

    #[test]
    fn wait_exit_lines_preserve_split_non_utf8_and_stop_on_empty_line() {
        let mut buffer = Buffer::new();
        buffer.append(b"\xffsplit");
        assert!(!received_exit_line(&mut buffer));
        assert_eq!(buffer.as_bytes(), b"\xffsplit");
        buffer.append(b"\nnext\n");
        assert!(!received_exit_line(&mut buffer));
        assert_eq!(buffer.len(), 0);
        buffer.append(b"\nremaining");
        assert!(received_exit_line(&mut buffer));
        assert_eq!(buffer.as_bytes(), b"remaining");
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn immediate_outputs_do_not_enter_the_pollable_endpoint_path() {
        use std::fs::OpenOptions;
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;

        use super::ControlOutput;
        use crate::runtime::io::ModelLink;
        use crate::runtime::witness::live_counts;

        let null: OwnedFd = OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .expect("failed to open /dev/null")
            .into();
        let baseline = live_counts().descriptors;
        let output = ControlOutput::from_descriptor(null, ModelLink::Role);
        assert!(matches!(output, ControlOutput::Immediate(_)));
        assert_eq!(live_counts().descriptors, baseline + 1);
        drop(output);
        assert_eq!(live_counts().descriptors, baseline);

        let (stream, _peer) = UnixStream::pair().expect("failed to create pollable control output");
        let output = ControlOutput::from_descriptor(stream.into(), ModelLink::Role);
        assert!(
            output
                .endpoint()
                .is_some()
        );
        assert!(matches!(output, ControlOutput::Endpoint(_)));
        drop(output);
    }
}
