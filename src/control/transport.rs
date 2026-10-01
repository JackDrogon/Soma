use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::unistd::read;
use smallvec::SmallVec;
use std::cell::{Ref, RefCell, RefMut};
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;

use crate::app::core::CoreState;
use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{EndpointEvent, NativeEndpoint, begin_close_set, poll_close_set};
use crate::app::server_client::{ClientFlags, server_client_control_closed};
use crate::events::monitor::{monitor_create_client, monitor_destroy};
use crate::mux::model::ClientKey;
use crate::runtime::BufferLineEnding;
use crate::runtime::buffer::Buffer;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::witness::Descriptor;

use super::input::control_read_lines;
use super::output::ControlOutputQueue;
use super::state::{ControlState, ImmediateControlOutput};
use super::subscription::control_sub_change;

pub(super) enum ControlOutput {
    Unavailable,
    Endpoint(ControlEndpoint),
    Immediate(Box<ImmediateControlOutput>),
}

impl ControlOutput {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlLifecycle {
    OpenPending,
    Active,
    CloseRequested,
    Closing,
    CloseUnopened,
}

pub(super) fn control_create_write_target(fd: OwnedFd, model: ModelLink) -> ControlOutput {
    if matches!(classify(fd.as_fd()), Ok(FdClass::Immediate(_))) {
        let output = Box::new(ImmediateControlOutput {
            file: Descriptor::owned(File::from(fd)),
            failed: false,
        });
        return ControlOutput::Immediate(output);
    }
    ControlOutput::Endpoint(ControlEndpoint::new(fd, model, false, true))
}

pub(crate) fn control_dispatch(core: &CoreState) {
    let clients = core.with_registry(|registry| registry.client_keys());
    for key in clients {
        let pending = core.with_registry_mut(|registry| {
            let client = registry.client_mut(key)?;
            let state = client.control_state_mut()?;
            let immediate_failed = match &state.output {
                ControlOutput::Immediate(output) => output.failed,
                ControlOutput::Unavailable | ControlOutput::Endpoint(_) => false,
            };
            let encode_requested = state.encode_requested;
            state.encode_requested = false;
            let read_eof_pending = state.read_eof_pending;
            state.read_eof_pending = false;
            if immediate_failed {
                client
                    .flags
                    .insert(ClientFlags::EXIT);
            }
            Some((encode_requested, read_eof_pending))
        });
        let Some((encode_requested, read_eof_pending)) = pending else {
            continue;
        };
        if encode_requested {
            ControlOutputQueue::new(core, key).encode_at_low_watermark();
        }
        if read_eof_pending {
            core.with_registry_mut(|registry| {
                if let Some(client) = registry.client_mut(key) {
                    client
                        .flags
                        .insert(ClientFlags::EXIT);
                }
            });
        }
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
                state.lifecycle,
                state
                    .read_endpoint
                    .clone(),
                state
                    .output
                    .endpoint()
                    .cloned(),
                state.read_ready,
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
                            .terminal
                            .is_some()
                    });
                core.with_registry_mut(|registry| {
                    if let Some(client) = registry.client_mut(key)
                        && let Some(state) = client.control_state_mut()
                    {
                        state.lifecycle = ControlLifecycle::Active;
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
                        .terminal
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
                            state.lifecycle = ControlLifecycle::Closing;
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
                        control_finalize(core, key, endpoints);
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
            .read_endpoint
            .as_ref()
            .is_some_and(|read| {
                read.borrow()
                    .is_source(source)
            });
        let is_write = state
            .output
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
                .flags
                .contains(ClientFlags::DEAD)
            {
                return;
            }
            if is_read {
                if let Some(state) = client.control_state_mut() {
                    state.read_eof_pending = true;
                }
            } else {
                client
                    .flags
                    .insert(ClientFlags::EXIT);
            }
        }),
        EndpointEvent::Output
        | EndpointEvent::WriteProgress {
            ..
        } => {}
    }
}

fn control_wait_exit_line(buffer: &mut Buffer) -> Result<bool, std::collections::TryReserveError> {
    while let Some(line) = buffer.take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF)? {
        if line.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn control_wait_exit(fd: BorrowedFd<'_>) {
    let mut descriptors = [PollFd::new(fd, PollFlags::POLLIN)];
    let mut buffer = Buffer::new();
    let mut bytes = [0; 8192];
    loop {
        match control_wait_exit_line(&mut buffer) {
            Ok(true) => break,
            Err(_) => crate::fatalx!("out of memory"),
            Ok(false) => {}
        }

        match poll(&mut descriptors, PollTimeout::NONE) {
            Err(Errno::EINTR) => continue,
            Err(_) => break,
            Ok(_) => {}
        }

        match read(fd, &mut bytes) {
            Ok(0) => break,
            Ok(n) => {
                if buffer
                    .append(&bytes[..n])
                    .is_err()
                {
                    crate::fatalx!("out of memory");
                }
            }
            Err(Errno::EAGAIN | Errno::EINTR) => continue,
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

    fn report_open_failure(&self) {
        eprintln!("control endpoint open failed");
        self.core
            .with_registry_mut(|registry| {
                if let Some(client) = registry.client_mut(self.client) {
                    client
                        .flags
                        .insert(ClientFlags::EXIT);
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
                    .flags
                    .intersects(ClientFlags::CONTROL_CONTROL);
                let identified = client.identified();
                (
                    control_control,
                    identified
                        .stdin
                        .take(),
                    identified
                        .stdout
                        .take(),
                )
            });
        if control_control {
            // -CC multiplexes both directions over stdin, so stdout is closed
            // rather than becoming a write target.
            stdout = None;
        }

        let subscription = monitor_create_client(self.core, self.client, control_sub_change);

        let mut state = ControlState::new();
        state.subs = Some(subscription);
        // Reading is enabled by `ready`. The owner pump opens and closes the
        // endpoints that exist; an unidentified direction simply has none.
        state.read_endpoint = stdin.map(|stdin| {
            ControlEndpoint::new(stdin.release_ownership(), ModelLink::Control(self.client), false, true)
        });
        if control_control {
            if let Some(read) = &state.read_endpoint {
                state.output = ControlOutput::Endpoint(read.clone());
            }
        } else if let Some(stdout) = stdout {
            state.output =
                control_create_write_target(stdout.release_ownership(), ModelLink::Control(self.client));
        }
        if control_control {
            state.queue_bytes(b"\x1BP1000p");
        }
        state.lifecycle = ControlLifecycle::OpenPending;

        self.core
            .with_registry_mut(|registry| {
                registry
                    .client_mut(self.client)
                    .expect("control context client is not registered")
                    .control_state = Some(state);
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
                state.read_ready = true;
                if let Some(read) = &state.read_endpoint {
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
                if matches!(
                    state.lifecycle,
                    ControlLifecycle::CloseRequested
                        | ControlLifecycle::Closing
                        | ControlLifecycle::CloseUnopened
                ) {
                    return None;
                }
                let subscription = state
                    .subs
                    .take();
                state.encode_requested = false;
                if let Some(read) = &state.read_endpoint {
                    read.borrow_mut()
                        .set_read_enabled(false);
                }
                state.lifecycle = if state.lifecycle == ControlLifecycle::OpenPending {
                    ControlLifecycle::CloseUnopened
                } else {
                    ControlLifecycle::CloseRequested
                };
                subscription
            });
        if let Some(subscription) = subscription {
            monitor_destroy(self.core, subscription);
        }
    }
}

fn control_finalize(
    core: &CoreState,
    client_key: crate::mux::model::ClientKey,
    endpoints: Vec<ControlEndpoint>,
) {
    let subscription = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)?
            .control_state_mut()?
            .subs
            .take()
    });
    if let Some(key) = subscription {
        monitor_destroy(core, key);
    }
    let state = core.with_registry_mut(|registry| {
        let state = registry
            .client_mut(client_key)?
            .control_state
            .take()?;
        Some(state)
    });
    if let Some(mut state) = state {
        state.reset_offsets();
        drop(state);
        drop(endpoints);
        server_client_control_closed(core, client_key);
    }
}

#[cfg(test)]
mod tests {
    use super::control_wait_exit_line;
    use crate::runtime::buffer::Buffer;

    /// Given shared or separate control directions, when owners are visited, then each endpoint is visited once.
    #[test]
    fn shared_endpoint_is_visited_once() {
        use super::{ControlEndpoint, ControlOutput, ModelLink};
        use crate::app::endpoint::EndpointOwner;
        use std::os::unix::net::UnixStream;

        crate::app::driver::run_role(|| async {
            let core = crate::app::core::test_core();
            let root = core.shared_state();
            let key = crate::control::test_support::queued_client(&root);
            let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
            for shared in [true, false] {
                // Given
                let (read_socket, _read_peer) = UnixStream::pair().expect("control read socket");
                let (write_socket, _write_peer) = UnixStream::pair().expect("control write socket");
                let read = ControlEndpoint::new(read_socket.into(), ModelLink::Control(key), true, shared);
                let write = if shared {
                    read.clone()
                } else {
                    ControlEndpoint::new(write_socket.into(), ModelLink::Control(key), false, true)
                };
                read.borrow_mut()
                    .ingress
                    .extend_from_slice(b"read");
                if !shared {
                    write
                        .borrow_mut()
                        .ingress
                        .extend_from_slice(b"write");
                }
                root.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("control client");
                    let state = client
                        .control_state_mut()
                        .expect("control state");
                    state.read_endpoint = Some(read);
                    state.output = ControlOutput::Endpoint(write);
                });
                // When
                let mut visited = Vec::new();
                driver
                    .io_context()
                    .visit_owned_endpoints(|owner, endpoint| {
                        assert_eq!(owner, EndpointOwner::Control(key));
                        visited.push(
                            endpoint
                                .ingress
                                .clone(),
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
            let core = crate::app::core::test_core();
            let root = core.shared_state();
            let key = crate::control::test_support::queued_client(&root);
            let (socket, _peer) = UnixStream::pair().expect("control socket");
            let read = ControlEndpoint::new(socket.into(), ModelLink::Control(key), true, false);
            read.borrow_mut()
                .ingress
                .extend_from_slice(b"\npartial");
            root.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .expect("control client");
                client
                    .control_state_mut()
                    .expect("control state")
                    .read_endpoint = Some(read.clone());
            });
            let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");

            // When
            control_read_lines(&mut driver.io_context(), key);

            // Then
            root.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .expect("control client");
                assert!(
                    client
                        .flags
                        .contains(ClientFlags::EXIT),
                    "empty line did not request exit"
                );
            });
            assert_eq!(
                read.borrow()
                    .ingress,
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
            assert!(nix::fcntl::fcntl(&input, nix::fcntl::FcntlArg::F_GETFD).is_ok());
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
        buffer
            .append(b"\xffsplit")
            .unwrap();
        assert!(!control_wait_exit_line(&mut buffer).unwrap());
        assert_eq!(buffer.as_bytes(), b"\xffsplit");
        buffer
            .append(b"\nnext\n")
            .unwrap();
        assert!(!control_wait_exit_line(&mut buffer).unwrap());
        assert_eq!(buffer.len(), 0);
        buffer
            .append(b"\nremaining")
            .unwrap();
        assert!(control_wait_exit_line(&mut buffer).unwrap());
        assert_eq!(buffer.as_bytes(), b"remaining");
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn immediate_outputs_do_not_enter_the_pollable_endpoint_path() {
        use std::fs::OpenOptions;
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;

        use super::{ControlOutput, control_create_write_target};
        use crate::runtime::io::ModelLink;
        use crate::runtime::witness::live_counts;

        let null: OwnedFd = OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .expect("failed to open /dev/null")
            .into();
        let baseline = live_counts().descriptors;
        let output = control_create_write_target(null, ModelLink::Role);
        assert!(matches!(output, ControlOutput::Immediate(_)));
        assert_eq!(live_counts().descriptors, baseline + 1);
        drop(output);
        assert_eq!(live_counts().descriptors, baseline);

        let (stream, _peer) = UnixStream::pair().expect("failed to create pollable control output");
        let output = control_create_write_target(stream.into(), ModelLink::Role);
        assert!(
            output
                .endpoint()
                .is_some()
        );
        assert!(matches!(output, ControlOutput::Endpoint(_)));
        drop(output);
    }
}
