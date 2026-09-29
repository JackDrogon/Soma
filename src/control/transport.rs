use std::fs::File;
use std::io::Read;
use std::mem::ManuallyDrop;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::ptr;

use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{EndpointEvent, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set};
use crate::app::server::server_clients;
use crate::app::server_client::{Client, ClientFlags, server_client_control_closed};
use crate::events::monitor::{monitor_create_client, monitor_destroy};
use crate::platform::libc_bindings::{__errno_location, EAGAIN, EINTR, INFTIM, POLLIN, nfds_t, poll, pollfd};
use crate::runtime::BufferLineEnding;
use crate::runtime::buffer::Buffer;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::witness::Descriptor;

use super::ControlCtx;
use super::input::control_read_lines;
use super::output::control_encode_at_low_watermark;
use super::state::{ControlState, ImmediateControlOutput, control_core};
use super::subscription::control_sub_change;

pub(super) enum ControlOutput {
    Unavailable,
    Endpoint(EndpointHandle),
    Immediate(Box<ImmediateControlOutput>),
}

impl ControlOutput {
    pub(super) fn endpoint(&self) -> EndpointHandle {
        match self {
            Self::Endpoint(endpoint) => *endpoint,
            Self::Unavailable | Self::Immediate(_) => EndpointHandle::NULL,
        }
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
    ControlOutput::Endpoint(EndpointHandle::new(NativeEndpoint::create(fd, model, false, true)))
}

pub(crate) unsafe fn control_dispatch() {
    for client in server_clients!(snapshot) {
        let Some(state) = (*client).control_state_mut() else {
            continue;
        };
        let immediate_failed = match &state.output {
            ControlOutput::Immediate(output) => output.failed,
            ControlOutput::Unavailable | ControlOutput::Endpoint(_) => false,
        };
        let encode_requested = state.encode_requested;
        state.encode_requested = false;
        let read_eof_pending = state.read_eof_pending;
        state.read_eof_pending = false;
        if immediate_failed {
            (*client)
                .flags
                .insert(ClientFlags::EXIT);
        }
        if encode_requested {
            control_encode_at_low_watermark(client);
        }
        if read_eof_pending {
            (*client)
                .flags
                .insert(ClientFlags::EXIT);
        }
    }
}

/// Open and close control endpoints from their owning server turn. Clients
/// remain registered after leaving the active list until every endpoint root
/// of theirs is retired.
pub(crate) unsafe fn control_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for client in client_pointers {
        let Some(state) = (*client).control_state() else {
            continue;
        };
        let endpoints = state.unique_endpoints();
        let lifecycle = state.lifecycle;
        let read = state
            .read_endpoint
            .get();
        let write = state
            .output
            .endpoint()
            .get();
        let read_ready = state.read_ready;
        match lifecycle {
            ControlLifecycle::OpenPending => {
                for &endpoint in &endpoints {
                    if endpoint == read && read != write && !read_ready {
                        continue;
                    }
                    (*endpoint).open(io);
                }
                if let Some(state) = (*client).control_state_mut() {
                    state.lifecycle = ControlLifecycle::Active;
                }
                if endpoints
                    .iter()
                    .any(|endpoint| {
                        (**endpoint)
                            .terminal
                            .is_some()
                    })
                {
                    eprintln!("control endpoint open failed");
                    (*client)
                        .flags
                        .insert(ClientFlags::EXIT);
                }
            }
            ControlLifecycle::Active => {
                if read_ready
                    && !read.is_null()
                    && read != write
                    && (*read)
                        .source()
                        .is_none()
                {
                    (*read).open(io);
                    if (*read)
                        .terminal
                        .is_some()
                    {
                        eprintln!("control endpoint open failed");
                        (*client)
                            .flags
                            .insert(ClientFlags::EXIT);
                    }
                }
            }
            ControlLifecycle::CloseRequested | ControlLifecycle::Closing | ControlLifecycle::CloseUnopened => {
                let close_unopened = lifecycle == ControlLifecycle::CloseUnopened;
                let close_endpoints: Vec<_> = endpoints
                    .iter()
                    .copied()
                    .filter(|endpoint| {
                        close_unopened
                            || (**endpoint)
                                .source()
                                .is_some()
                    })
                    .collect();
                let result = if lifecycle != ControlLifecycle::Closing {
                    if let Some(state) = (*client).control_state_mut() {
                        state.lifecycle = ControlLifecycle::Closing;
                    }
                    begin_close_set(io, &close_endpoints)
                } else {
                    poll_close_set(io, &close_endpoints)
                };
                match result {
                    Ok(CoreStep::Complete) => control_finalize(client, endpoints),
                    Ok(CoreStep::Pending(_)) => {}
                    Err(error) => {
                        if let Some(state) = (*client).control_state_mut() {
                            state.report_close_failure(&error);
                        }
                    }
                }
            }
        }
    }
}

/// Route an endpoint event to the control client owning `source`.
pub(crate) unsafe fn control_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &EndpointEvent,
) -> bool {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for client in client_pointers {
        if let Some(state) = (*client).control_state() {
            let read = state
                .read_endpoint
                .get();
            let write = state
                .output
                .endpoint()
                .get();
            let is_read = !read.is_null() && (*read).is_source(source);
            let is_write = !write.is_null() && (*write).is_source(source);
            if is_read || is_write {
                let client_key = (*client)
                    .model_key
                    .expect("control client missing model key");
                match event {
                    EndpointEvent::Output if is_read => control_read_lines(io, client_key),
                    EndpointEvent::Output => {}
                    EndpointEvent::WriteProgress {
                        ..
                    } if is_write => {
                        control_encode_at_low_watermark(client);
                    }
                    EndpointEvent::WriteProgress {
                        ..
                    } => {}
                    EndpointEvent::Terminal {
                        ..
                    } if is_read => {
                        if !(*client)
                            .flags
                            .intersects(ClientFlags::DEAD)
                        {
                            if let Some(state) = (*client).control_state_mut() {
                                state.read_eof_pending = true;
                            }
                        }
                    }
                    EndpointEvent::Terminal {
                        ..
                    } => {
                        if !(*client)
                            .flags
                            .intersects(ClientFlags::DEAD)
                        {
                            (*client)
                                .flags
                                .insert(ClientFlags::EXIT);
                        }
                    }
                }
                return true;
            }
        }
    }
    false
}

fn control_wait_exit_line(buffer: &mut Buffer) -> Result<bool, std::collections::TryReserveError> {
    while let Some(line) = buffer.take_line_bytes(BufferLineEnding::EVBUFFER_EOL_LF)? {
        if line.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

pub unsafe fn control_wait_exit(fd: i32) {
    let mut pfd: pollfd = pollfd {
        fd: 0,
        events: 0,
        revents: 0,
    };
    let mut input = ManuallyDrop::new(File::from_raw_fd(fd));
    let mut buffer = Buffer::new();
    let mut bytes = [0; 8192];
    loop {
        match control_wait_exit_line(&mut buffer) {
            Ok(true) => break,
            Err(_) => crate::fatalx!("out of memory"),
            Ok(false) => {}
        }

        pfd.fd = fd;
        pfd.events = POLLIN as ::core::ffi::c_short;
        pfd.revents = 0;
        if poll(&raw mut pfd, 1 as nfds_t, INFTIM) == -1 as ::core::ffi::c_int {
            if *__errno_location() != EINTR {
                break;
            }
            continue;
        }

        match input.read(&mut bytes) {
            Ok(0) => break,
            Ok(n) => {
                if buffer
                    .append(&bytes[..n])
                    .is_err()
                {
                    crate::fatalx!("out of memory");
                }
            }
            Err(error) if matches!(error.raw_os_error(), Some(errno) if errno == EAGAIN || errno == EINTR) => {
                continue;
            }
            Err(_) => break,
        }
    }
}

impl ControlCtx<'_> {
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

        let client = self
            .core
            .with_registry_mut(|registry| {
                let client = registry
                    .client_mut(self.client)
                    .expect("control context client is not registered");
                ptr::from_mut(client)
            });
        // SAFETY: the boxed registry owner keeps this client stable; the bridge reads its typed
        // identity immediately and does not retain the pointer.
        let subscription =
            unsafe { monitor_create_client(client, |core, change| control_sub_change(core, change)) };

        let mut state = ControlState::new();
        state.subs = Some(subscription);
        // Reading is enabled by `ready`. The owner pump opens and closes the
        // endpoints that exist; an unidentified direction simply has none.
        state.read_endpoint = match stdin {
            Some(stdin) => EndpointHandle::new(NativeEndpoint::create(
                stdin.release_ownership(),
                ModelLink::Control(self.client),
                false,
                true,
            )),
            None => EndpointHandle::NULL,
        };
        if control_control {
            state.output = ControlOutput::Endpoint(state.read_endpoint);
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
                let read = state
                    .read_endpoint
                    .get();
                if !read.is_null() {
                    // SAFETY: the control state owns the read endpoint until the close barrier completes.
                    unsafe { (*read).set_read_enabled(true) };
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
                let read = state
                    .read_endpoint
                    .get();
                if !read.is_null() {
                    // SAFETY: the control state owns the read endpoint until the close barrier completes.
                    unsafe { (*read).set_read_enabled(false) };
                }
                state.lifecycle = if state.lifecycle == ControlLifecycle::OpenPending {
                    ControlLifecycle::CloseUnopened
                } else {
                    ControlLifecycle::CloseRequested
                };
                subscription
            });
        if let Some(subscription) = subscription {
            // SAFETY: the subscription was taken from this live control client and is destroyed once.
            unsafe {
                monitor_destroy(
                    self.core
                        .handle(),
                    subscription,
                )
            };
        }
    }
}

unsafe fn control_finalize(client: *mut Client, endpoints: Vec<*mut NativeEndpoint>) {
    let Some(state) = (*client).control_state_mut() else {
        return;
    };
    let subscription = state
        .subs
        .take();
    if let Some(key) = subscription {
        monitor_destroy(control_core(client), key);
    }
    let state = (*client)
        .control_state_mut()
        .expect("control state disappeared during finalize");
    state.read_endpoint = EndpointHandle::NULL;
    state.output = ControlOutput::Unavailable;
    state.reset_offsets();
    let state = (*client)
        .control_state
        .take()
        .expect("control state disappeared during finalize");
    drop(state);
    for endpoint in endpoints {
        drop(Box::from_raw(endpoint));
    }
    server_client_control_closed(client);
}

#[cfg(test)]
mod tests {
    use super::control_wait_exit_line;
    use crate::runtime::buffer::Buffer;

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
        let endpoint = output.endpoint();
        assert!(!endpoint.is_null());
        assert!(matches!(output, ControlOutput::Endpoint(_)));
        unsafe {
            drop(Box::from_raw(endpoint.get()));
        }
    }
}
