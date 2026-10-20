//! Control-client transport lifecycle and endpoint-event routing.
//!
//! Ports `control_start()`, `control_ready()`, `control_stop()` and `control_wait_exit()`
//! from upstream `control.c`; native endpoint admission and close barriers run on the owning turn.

use smallvec::SmallVec;

use crate::client::client_state::ClientState;
use crate::events::monitor::{MonitorRef, monitor_create_client};
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Error, Message};
use crate::kernel::model_key::ClientKey;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::runtime::IoContext;
use crate::runtime::ModelLink;
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::{EndpointEvent, begin_close_set, poll_close_set};

use super::super::control_output_queue::{ControlOutputQueue, borrow_clients};
use super::super::control_replies::ControlReplies;
use super::super::{ControlBorrow, ControlState, ControlStore};
use super::{ControlEndpoint, ControlLifecycle, ControlOutput};

/// Open and close control endpoints from their owning server turn. Clients
/// remain registered after leaving the active list until every endpoint root
/// of theirs is retired.
/// Shared `-CC` endpoints are opened/closed once; endpoint borrows and direction snapshots
/// must be dropped before finalization releases state and notifies the client-close callback.
/// Admission failure requests exit; close failure retains state and reports the error for a later turn.
/// Unlike `control_start()`/`control_stop()`, native admission and closure complete on the owning turn.
///
/// # Panics
/// Panics on conflicting client/endpoint borrows; callers must not hold them across dispatch.
pub fn control_lifecycle_dispatch(core: ControlBorrow<'_>, io: &mut IoContext<'_>) {
    let client_state = core
        .clients()
        .clients();
    // Step 1: include retained clients, since leaving the active list must not bypass endpoint closure.
    let clients: Vec<_> = {
        let clients = borrow_clients(client_state);
        clients
            .client_storage_keys()
            .collect()
    };
    for key in clients {
        // Step 2: snapshot direction owners before dispatch, releasing registry borrows before endpoint service.
        let transport = ControlTransport::new(core, key);
        let (endpoints, lifecycle, read, write, read_ready) = {
            let clients = borrow_clients(client_state);
            let Some(state) = clients
                .client(key)
                .and_then(|_| {
                    core.store()
                        .state(key)
                })
            else {
                continue;
            };
            (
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
                    .read_ready(),
            )
        };
        let shared = match (&read, &write) {
            (Some(read), Some(write)) => read.shares_owner(write),
            _ => false,
        };
        // Step 3: advance admission or close exactly once per owner; finalization drops snapshots before callbacks.
        match lifecycle {
            ControlLifecycle::OpenPending => {
                transport.admit_endpoints(io, &endpoints, read.as_ref(), read_ready, shared);
            }
            ControlLifecycle::Active => {
                if !read_ready || shared {
                    continue;
                }
                let Some(read) = &read else { continue };
                if read
                    .borrow()
                    .source()
                    .is_some()
                {
                    continue;
                }
                let (resources, ready) = io.resources_and_endpoint_ready();
                read.borrow_mut()
                    .open(resources, ready);
                if read
                    .borrow()
                    .terminal()
                    .is_some()
                {
                    transport.report_open_failure();
                }
            }
            ControlLifecycle::CloseRequested | ControlLifecycle::Closing | ControlLifecycle::CloseUnopened => {
                transport.close_endpoints(io, endpoints, lifecycle, read, write);
            }
        }
    }
}

/// Work remaining for the role driver after a control endpoint event.
#[must_use]
pub enum ControlEndpointOutcome {
    ReadReady,
    Handled,
}

/// Route an endpoint event to the control client owning `source`.
/// Unknown or stale sources are ignored. Ports the `control_read_callback()`,
/// `control_write_callback()` and `control_error_callback()` routing from `control.c`:
/// input readiness is returned, write progress encodes pending output, and terminal input defers exit until dispatch.
/// A write-only terminal event requests exit immediately; dead clients are not changed.
pub fn control_endpoint_event(
    core: ControlBorrow<'_>,
    key: ClientKey,
    source: ResourceEpoch,
    event: &EndpointEvent,
) -> ControlEndpointOutcome {
    let Some((is_read, is_write)) = endpoint_directions(core, key, source) else {
        return ControlEndpointOutcome::Handled;
    };
    if !is_read && !is_write {
        return ControlEndpointOutcome::Handled;
    }
    match event {
        EndpointEvent::Output if is_read => return ControlEndpointOutcome::ReadReady,
        EndpointEvent::WriteProgress {
            ..
        } if is_write => {
            ControlOutputQueue::new(
                core.clients()
                    .clients(),
                core.store(),
                core.mux()
                    .mux(),
                core.mux()
                    .process(),
                key,
            )
            .encode_at_low_watermark();
        }
        EndpointEvent::Terminal {
            ..
        } => {
            let clients = core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            let Some(client) = clients.client_mut(key) else {
                return ControlEndpointOutcome::Handled;
            };
            if client
                .flags()
                .contains(ClientFlags::DEAD)
            {
                return ControlEndpointOutcome::Handled;
            }
            if is_read {
                if let Some(mut state) = core
                    .store()
                    .state_mut(key)
                {
                    state
                        .transport_mut()
                        .set_read_eof_pending(true);
                }
            } else {
                client.request_exit();
            }
        }
        EndpointEvent::Output
        | EndpointEvent::WriteProgress {
            ..
        } => {}
    }
    ControlEndpointOutcome::Handled
}

/// Whether `source` is the client's read and/or write endpoint; `None` when the client has no control state.
/// The client borrow ends before any output encoding or exit request.
fn endpoint_directions(core: ControlBorrow<'_>, key: ClientKey, source: ResourceEpoch) -> Option<(bool, bool)> {
    let clients = borrow_clients(
        core.clients()
            .clients(),
    );
    clients.client(key)?;
    let state = core
        .store()
        .state(key)?;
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
}

/// Endpoint lifecycle orchestration borrowing control state and one registered client key.
/// Descriptors remain owned by client control state until the owning turn completes its close barrier.
#[derive(Clone, Copy)]
pub(in crate::control) struct ControlTransport<'a> {
    core: ControlBorrow<'a>,
    client: ClientKey,
}

impl<'a> ControlTransport<'a> {
    /// Borrows transport orchestration without retaining descriptors or the client.
    pub(in crate::control) fn new(core: ControlBorrow<'a>, client: ClientKey) -> Self {
        Self {
            core,
            client,
        }
    }

    /// Admits each startup endpoint once, leaving a separate unreadied input direction unopened.
    /// Native counterpart of `control_start()`/`control_ready()` admission: marks Active before reporting failure.
    /// Registry and endpoint guards never cross each other or the failure callback.
    ///
    /// # Panics
    /// Panics if a caller retains a conflicting client or endpoint borrow across admission.
    fn admit_endpoints(
        &self,
        io: &mut IoContext<'_>,
        endpoints: &[ControlEndpoint],
        read: Option<&ControlEndpoint>,
        read_ready: bool,
        shared: bool,
    ) {
        for endpoint in endpoints {
            if !read_ready && !shared && read.is_some_and(|read| read.shares_owner(endpoint)) {
                continue;
            }
            let (resources, ready) = io.resources_and_endpoint_ready();
            endpoint
                .borrow_mut()
                .open(resources, ready);
        }
        let failed = endpoints
            .iter()
            .any(|endpoint| {
                endpoint
                    .borrow()
                    .terminal()
                    .is_some()
            });
        {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            if clients
                .client_mut(self.client)
                .is_some()
                && let Some(mut state) = self
                    .core
                    .store()
                    .state_mut(self.client)
            {
                state
                    .transport_mut()
                    .set_lifecycle(ControlLifecycle::Active);
            }
        }
        if failed {
            self.report_open_failure();
        }
    }

    /// Advances the native close barrier replacing `control_stop()`'s immediate descriptor release.
    /// Takes all direction snapshots so success can drop read then write before finalization notifies client close.
    /// Failure retains client state and reports once, allowing the owning turn to retry polling.
    ///
    /// # Panics
    /// Panics if the supplied owner list contains duplicates or a conflicting endpoint/client borrow remains open.
    fn close_endpoints(
        &self,
        io: &mut IoContext<'_>,
        endpoints: Vec<ControlEndpoint>,
        lifecycle: ControlLifecycle,
        read: Option<ControlEndpoint>,
        write: Option<ControlEndpoint>,
    ) {
        // Step 1: commit Closing before touching endpoints so later turns poll rather than restart the barrier.
        let close_unopened = lifecycle == ControlLifecycle::CloseUnopened;
        if lifecycle != ControlLifecycle::Closing {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            if let Some(mut state) = clients
                .client_mut(self.client)
                .and_then(|_| {
                    self.core
                        .store()
                        .state_mut(self.client)
                })
            {
                state
                    .transport_mut()
                    .set_lifecycle(ControlLifecycle::Closing);
            }
        }
        // Step 2: close the selected owner set, then release every endpoint borrow before releasing state.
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
            begin_close_set(io.resources_mut(), &mut close_endpoints)
        } else {
            poll_close_set(io.resources_mut(), &mut close_endpoints)
        };
        drop(close_endpoints);
        drop(borrowed);
        // Step 3: release direction snapshots before the close callback, or retain state for a later retry.
        match result {
            Ok(()) => {
                drop(read);
                drop(write);
                self.finalize(endpoints);
            }
            Err(error) => {
                let clients = self
                    .core
                    .clients()
                    .clients();
                let mut clients = clients
                    .registry()
                    .borrow_mut();
                if let Some(mut state) = clients
                    .client_mut(self.client)
                    .and_then(|_| {
                        self.core
                            .store()
                            .state_mut(self.client)
                    })
                {
                    state.report_close_failure(&error);
                }
            }
        }
    }

    /// Commits pending transport work before encoding output or reporting EOF.
    /// Missing client/state is ignored. Immediate write failure requests exit before encoding;
    /// pending EOF requests exit afterwards, matching the deferred `control_error_callback()` path.
    pub(in crate::control) fn dispatch(&self) {
        let (encode_requested, read_eof_pending) = {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            let Some(client) = clients.client_mut(self.client) else {
                return;
            };
            let Some(mut state) = self
                .core
                .store()
                .state_mut(self.client)
            else {
                return;
            };
            let immediate_failed = state
                .output()
                .has_failed();
            let encode_requested = state.take_encode_request();
            let read_eof_pending = state
                .transport_mut()
                .take_read_eof_pending();
            if immediate_failed {
                client.request_exit();
            }
            (encode_requested, read_eof_pending)
        };
        if encode_requested {
            ControlOutputQueue::new(
                self.core
                    .clients()
                    .clients(),
                self.core
                    .store(),
                self.core
                    .mux()
                    .mux(),
                self.core
                    .mux()
                    .process(),
                self.client,
            )
            .encode_at_low_watermark();
        }
        if read_eof_pending {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            if let Some(client) = clients.client_mut(self.client) {
                client.request_exit();
            }
        }
    }

    /// Reports failed endpoint admission and requests exit if the client is still registered.
    /// Counterpart of `control_error_callback()` for the native admission boundary.
    fn report_open_failure(&self) {
        eprintln!("control endpoint open failed");
        let clients = self
            .core
            .clients()
            .clients();
        let mut clients = clients
            .registry()
            .borrow_mut();
        if let Some(client) = clients.client_mut(self.client) {
            client.request_exit();
        }
    }

    /// Takes identified descriptors and installs this client's control endpoints.
    /// Port of `control_start()`; the client must still be registered. `-CC` drops stdout
    /// before installing its shared stdin endpoint and queues the DCS prefix on that owner.
    /// Reads stay gated until `ready`; pollable endpoints are admitted by the owning turn.
    pub(crate) fn start(&self) {
        let (control_control, stdin, mut stdout) = {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            let client = clients
                .client_mut(self.client)
                .expect("control context client is not registered");
            let control_control = client
                .flags()
                .intersects(ClientFlags::CONTROL_CONTROL);
            let identified = client.identified();
            (control_control, identified.take_stdin(), identified.take_stdout())
        };
        if control_control {
            // -CC multiplexes both directions over stdin, so stdout is closed
            // rather than becoming a write target.
            stdout = None;
        }

        let subscription = monitor_create_client(
            self.core
                .monitors()
                .monitors(),
            self.core
                .mux()
                .deadlines(),
            self.client,
        );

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

        let clients = self
            .core
            .clients()
            .clients();
        let mut clients = clients
            .registry()
            .borrow_mut();
        clients
            .client_mut(self.client)
            .expect("control context client is not registered");
        self.core
            .store()
            .install(self.client, state);
    }

    /// Enables reads after the initial control command has completed.
    /// Port of `control_ready()`; the registered client must already have control state.
    pub(crate) fn ready(&self) {
        let clients = self
            .core
            .clients()
            .clients();
        let mut clients = clients
            .registry()
            .borrow_mut();
        clients
            .client_mut(self.client)
            .expect("control context client is not registered");
        let mut state = self
            .core
            .store()
            .state_mut(self.client)
            .expect("control client missing state");
        state
            .transport_mut()
            .set_read_ready(true);
        if let Some(read) = state.read_endpoint() {
            read.borrow_mut()
                .set_read_enabled(true);
        }
    }

    /// Starts the explicit endpoint close barrier without releasing control state early.
    /// Port of the first phase of `control_stop()`: the first request clears encoding,
    /// disables reads and removes the monitor outside registry borrows. Missing or closing state is ignored.
    pub(crate) fn stop(&self) {
        let subscription = {
            let clients = self
                .core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            let Some(mut state) = clients
                .client_mut(self.client)
                .and_then(|_| {
                    self.core
                        .store()
                        .state_mut(self.client)
                })
            else {
                return;
            };
            if !state
                .transport_mut()
                .request_close()
            {
                return;
            }
            let subscription = state.take_monitor();
            state.take_encode_request();
            if let Some(read) = state.read_endpoint() {
                read.borrow_mut()
                    .set_read_enabled(false);
            }
            subscription
        };
        if let Some(subscription) = subscription {
            MonitorRef::new(
                self.core
                    .monitors(),
                subscription,
            )
            .remove();
        }
    }

    /// Completes `control_stop()` after every endpoint close barrier has retired its root.
    /// Removes any remaining monitor outside registry borrows, resets offsets, then drops state
    /// and the last endpoint snapshots before the client-close callback. Missing state is ignored.
    fn finalize(&self, endpoints: Vec<ControlEndpoint>) {
        let core = self.core;
        let client_key = self.client;
        let subscription = {
            let clients = core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            clients
                .client_mut(client_key)
                .and_then(|_| {
                    core.store()
                        .state_mut(client_key)
                })
                .and_then(|mut state| state.take_monitor())
        };
        if let Some(key) = subscription {
            MonitorRef::new(core.monitors(), key).remove();
        }
        let state = {
            let clients = core
                .clients()
                .clients();
            let mut clients = clients
                .registry()
                .borrow_mut();
            clients
                .client_mut(client_key)
                .and_then(|_| {
                    core.store()
                        .take(client_key)
                })
        };
        if let Some(mut state) = state {
            state.reset_offsets();
            drop(state);
            drop(endpoints);
            assert!(
                !core
                    .store()
                    .contains(client_key)
            );
            core.pins()
                .release_closed_control(client_key);
        }
    }
}

/// Writes the parse diagnostic inside the queue owner's matching control guards.
pub fn write_control_parse_error(
    clients: &ClientState,
    store: &ControlStore,
    client_key: ClientKey,
    error: &Error,
) {
    ControlReplies::new(clients, store, client_key).write_fmt(|line| {
        line.bytes(b"parse error: ");
        line.bytes(&error.message());
    });
}

/// Pull one command line from the read endpoint (upstream `control_read_callback`
/// with `evbuffer_readln EOL_LF`), removing an optional CR and truncating at NUL.
/// Probe requests are answered inline; an empty line requests exit and stops reading.
/// Returns `None` for incomplete input or a missing client/endpoint. The caller must
/// parse and queue each returned line before pulling another; no registry or endpoint borrow escapes.
/// The app supplies census assembly; the probe invokes it only after releasing idle ingress.
pub fn next_control_line(
    clients: &ClientState,
    store: &ControlStore,
    client_key: ClientKey,
    #[cfg(soma_internal_resource_probe)]
    mut collect_snapshot: impl FnMut() -> crate::runtime::census::NativeResourceSnapshot,
    #[cfg(not(soma_internal_resource_probe))] mut collect_snapshot: impl FnMut(),
) -> Option<Vec<u8>> {
    let read = {
        let clients = borrow_clients(clients);
        let state = clients
            .client(client_key)
            .and_then(|_| store.state(client_key))?;
        state
            .read_endpoint()
            .cloned()?
    };
    loop {
        // Command parsing and probe census may borrow this endpoint again.
        let mut text = {
            let mut endpoint = read.borrow_mut();
            let ingress = endpoint.ingress();
            let newline = ingress
                .iter()
                .position(|byte| *byte == b'\n')?;
            let text = ingress[..newline].to_vec();
            endpoint.consume_ingress(newline + 1);
            text
        };
        if text.ends_with(b"\r") {
            text.truncate(text.len() - 1);
        }
        text.truncate(c_string_bytes(&text).len());
        let client_name = {
            let mut clients = clients
                .registry()
                .borrow_mut();
            let client = clients.client_mut(client_key)?;
            if text.is_empty() {
                client.request_exit();
            }
            Vec::from(client.name())
        };
        crate::log_debug!("control_read_callback: {}: {}", LogBytes::new(&client_name), LogBytes::new(&text));
        if text.is_empty() {
            return None;
        }
        if let Some(response) = crate::runtime::probe::answer_request(
            &text,
            || {
                read.borrow_mut()
                    .release_empty_ingress();
            },
            &mut collect_snapshot,
        ) {
            let response = response.as_bytes();
            assert!(!response.contains(&0), "internal resource probe response contains NUL");
            ControlReplies::new(clients, store, client_key).write_fmt(|line| line.bytes(response));
            continue;
        }
        return Some(text);
    }
}

#[cfg(test)]
mod tests {
    use super::{ClientFlags, ControlEndpoint, ControlLifecycle};
    use crate::app::core::test_support::test_core;
    use crate::app::driver::RoleDriver;

    mod close_order {
        use super::{ClientFlags, ControlEndpoint, ControlLifecycle, RoleDriver, test_core};
        use crate::client::{ClientView, test_support::create_client_from_fd};
        use crate::runtime::begin_close_set;
        use crate::runtime::witness::Descriptor;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        fn assert_control_close_order(shared: bool) {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let root = test_core();
            let core = root.shared_state();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"extended-keys").unwrap(), None);
            let mut driver = RoleDriver::start(root).unwrap();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = create_client_from_fd(&core, socket.into(), &mut driver.io_context());
            let (stdin, mut stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
            for peer in [&stdin_peer, &stdout_peer] {
                peer.set_nonblocking(true)
                    .unwrap();
            }
            let clients = core.client_borrow();
            let view = ClientView::new(clients, key);
            view.update(|client| {
                let flags = ClientFlags::CONTROL
                    | if shared {
                        ClientFlags::CONTROL_CONTROL
                    } else {
                        ClientFlags::empty()
                    };
                client.apply_flags(flags, ClientFlags::empty());
                client
                    .identified()
                    .replace_stdin(Some(Descriptor::owned(stdin.into())));
                client
                    .identified()
                    .replace_stdout(Some(Descriptor::owned(stdout.into())));
            });
            let controls = core.control_borrow();
            let store = controls.store();
            let transport = super::super::ControlTransport::new(controls, key);
            transport.start();
            transport.ready();
            super::super::control_lifecycle_dispatch(
                controls,
                driver
                    .io_context()
                    .io(),
            );
            let expected_endpoints = if shared { 1 } else { 2 };
            let snapshot = || {
                clients.with_clients(|clients| {
                    clients
                        .client(key)
                        .unwrap();
                    (
                        store.contains(key),
                        store
                            .state(key)
                            .map_or(0, |state| {
                                state
                                    .endpoints()
                                    .count()
                            }),
                        clients
                            .client_pins(key)
                            .unwrap(),
                    )
                })
            };
            let mut log = vec![("before stop", snapshot())];
            assert_eq!(snapshot(), (true, expected_endpoints, 1));
            let (endpoints, monitor) = view.read(|_| {
                let state = store
                    .state(key)
                    .unwrap();
                assert_eq!(
                    state
                        .transport()
                        .lifecycle(),
                    ControlLifecycle::Active
                );
                (
                    state
                        .endpoints()
                        .cloned()
                        .collect::<Vec<_>>(),
                    state
                        .monitor()
                        .unwrap(),
                )
            });
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                ErrorKind::WouldBlock
            );
            if shared {
                assert_eq!(
                    stdout_peer
                        .read(&mut [0])
                        .unwrap(),
                    0,
                    "-CC retained unused stdout"
                );
            } else {
                assert_eq!(
                    stdout_peer
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }

            crate::server::server_client_lost(core.server_borrow(), key);

            assert!(!clients.with_clients(|clients| {
                clients
                    .client_keys()
                    .contains(&key)
            }));
            view.read(|_| {
                let state = store
                    .state(key)
                    .unwrap();
                assert_eq!(
                    state
                        .transport()
                        .lifecycle(),
                    ControlLifecycle::CloseRequested
                );
                assert!(
                    state
                        .monitor()
                        .is_none()
                );
            });
            assert!(crate::app::core::test_support::with_monitors_mut(&core, |monitors| {
                monitors
                    .monitor_mut(monitor)
                    .is_none()
            }));
            assert!(
                endpoints
                    .iter()
                    .all(|endpoint| endpoint
                        .borrow()
                        .source()
                        .is_some())
            );
            log.push(("close requested", snapshot()));
            assert_eq!(core.deferred_free_turn_cutoff(64), 0);

            // Advance the real close-set boundary separately so joined endpoints can be observed
            // before the lifecycle dispatcher invokes finalize in the same synchronous turn.
            let mut borrowed: Vec<_> = endpoints
                .iter()
                .map(ControlEndpoint::borrow_mut)
                .collect();
            let mut close_endpoints: Vec<_> = borrowed
                .iter_mut()
                .map(|endpoint| &mut **endpoint)
                .collect();
            begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut close_endpoints,
            )
            .unwrap();
            drop(close_endpoints);
            drop(borrowed);
            assert!(
                endpoints
                    .iter()
                    .all(|endpoint| endpoint
                        .borrow()
                        .source()
                        .is_none())
            );
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            log.push(("joined before finalize", snapshot()));
            drop(endpoints);

            super::super::control_lifecycle_dispatch(
                controls,
                driver
                    .io_context()
                    .io(),
            );

            log.push(("finalized retained", snapshot()));
            assert_eq!(
                log,
                [
                    ("before stop", (true, expected_endpoints, 1)),
                    ("close requested", (true, expected_endpoints, 1)),
                    ("joined before finalize", (true, expected_endpoints, 1)),
                    ("finalized retained", (false, 0, 0)),
                ]
            );
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(crate::kernel::DeferredFree::Client(key)));
            assert_eq!(core.pop_deferred_free(&mut cutoff), None);
            crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
            assert!(clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_none()
            }));
        }

        /// Separate control directions retain state and the owner pin until both endpoints join.
        #[test]
        fn single_control_keeps_two_endpoints_and_the_owner_pin_until_finalize() {
            assert_control_close_order(false);
        }

        /// Shared control directions close once, while unused stdout closes at admission.
        #[test]
        fn double_control_keeps_one_endpoint_and_the_owner_pin_until_finalize() {
            assert_control_close_order(true);
        }
    }

    mod immediate_output {
        use super::super::{ClientFlags, ControlOutput, ModelLink};
        use crate::app::core::test_support::test_core;
        use crate::client::test_support::register_test_client;
        use crate::control::test_support::queued_client;
        use crate::control::{ControlClients, ControlState};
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
            core.control_borrow()
                .store()
                .install(client, state);

            // When
            ControlClients::new(core.control_borrow()).dispatch();

            // Then
            core.client_borrow()
                .with_clients(|clients| {
                    assert!(
                        clients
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
            let ordinary = register_test_client(&core, b"ordinary");
            let controls = core.control_borrow();
            let store = controls.store();
            {
                let mut state = store
                    .state_mut(client)
                    .unwrap();
                state.request_encode();
                state
                    .transport_mut()
                    .set_read_eof_pending(true);
            }

            // When
            ControlClients::new(controls).dispatch();
            ControlClients::new(controls).dispatch();

            // Then
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let control = clients
                        .client_mut(client)
                        .unwrap();
                    assert!(
                        control
                            .flags()
                            .contains(ClientFlags::EXIT)
                    );
                    let mut state = store
                        .state_mut(client)
                        .unwrap();
                    assert!(!state.take_encode_request());
                    assert!(
                        !state
                            .transport_mut()
                            .take_read_eof_pending()
                    );
                    assert!(
                        !clients
                            .client(ordinary)
                            .unwrap()
                            .flags()
                            .contains(ClientFlags::EXIT)
                    );
                });
        }
    }

    mod read_lines {
        use super::super::next_control_line;
        use crate::app::core::test_support::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::control::test_support::queued_client;
        use crate::control::transport::{ControlEndpoint, ControlOutput};
        use crate::kernel::client_flags::ClientFlags;
        use crate::runtime::ModelLink;
        use crate::runtime::test_support::receive_input;

        /// Given an empty control line and a partial tail, when lines are read, then exit is requested and the tail remains.
        #[test]
        fn read_lines_exit_on_empty_line_and_keep_the_partial_tail() {
            use std::os::unix::net::UnixStream;

            // Given
            run_role(|| async {
                let core = test_core();
                let root = core.shared_state();
                let key = queued_client(&root);
                let (socket, mut peer) = UnixStream::pair().expect("control socket");
                let read = ControlEndpoint::new(socket.into(), ModelLink::Control(key), true, false);
                let mut driver = RoleDriver::start(core).expect("test driver");
                receive_input(&mut driver, |edit| edit(&mut read.borrow_mut()), &mut peer, b"\npartial").await;
                let store = root
                    .control_borrow()
                    .store();
                {
                    store
                        .state_mut(key)
                        .expect("control state")
                        .install_endpoints(Some(read.clone()), ControlOutput::Unavailable);
                }
                // When
                let _ = next_control_line(
                    root.client_borrow()
                        .clients(),
                    store,
                    key,
                    || {
                        // An empty line exits before requesting a diagnostic snapshot.
                        panic!("empty control line requested a resource census")
                    },
                );

                // Then
                root.client_borrow()
                    .with_clients(|clients| {
                        let client = clients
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
    }
}
