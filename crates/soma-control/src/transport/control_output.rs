//! Descriptor ownership and output primitives for control-client transports.
//!
//! Mirrors the read/write event ownership established by `control_start()` in upstream `control.c`:
//! `-CC` shares one pollable owner, while immediate outputs own a file without reactor admission.

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};

use soma_runtime::fd::FdClass;
use soma_runtime::witness::descriptor::Descriptor;

use super::control_endpoint::ControlEndpoint;

/// One client's output destination: absent, a pollable endpoint, or an owned immediate sink.
/// Mirrors `control_state::write_event`; immediate sinks never enter the pollable endpoint path.
#[derive(Default)]
pub(crate) enum ControlOutput {
    #[default]
    Unavailable,
    Endpoint(ControlEndpoint),
    Immediate(Box<ImmediateControlOutput>),
}

/// Owns a synchronously written file and latches write failure for the transport's next dispatch.
/// Its descriptor witness lives until the sink is dropped; no reactor registration or close barrier is needed.
#[derive(Debug)]
pub(crate) struct ImmediateControlOutput {
    file: Descriptor<File>,
    failed: bool,
}

impl ImmediateControlOutput {
    /// Writes raw bytes synchronously and remembers any failure without changing descriptor ownership.
    /// A failed write may have consumed a prefix; dispatch handles client exit rather than retrying here.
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
    /// Takes ownership of `fd`, choosing synchronous file output only for a recognized immediate class.
    /// Other descriptors, including classification failures, retain the existing pollable admission path.
    /// Counterpart of the write-event setup in `control_start()`; admission runs on the owning turn.
    pub(crate) fn from_descriptor(fd: OwnedFd) -> Self {
        if matches!(FdClass::of(fd.as_fd()), Ok(FdClass::Immediate(_))) {
            let output = Box::new(ImmediateControlOutput {
                file: Descriptor::owned(File::from(fd)),
                failed: false,
            });
            return Self::Immediate(output);
        }
        Self::Endpoint(ControlEndpoint::new(fd, false, true))
    }

    /// Sends already-framed bytes to the endpoint backlog or directly to the immediate file.
    /// Unavailable output drops bytes. Like upstream `bufferevent_write()`, pollable output
    /// admission does not acknowledge a physical write; immediate errors are latched for dispatch.
    pub(crate) fn queue_bytes(&mut self, bytes: &[u8]) {
        match self {
            Self::Unavailable => {}
            Self::Endpoint(endpoint) => endpoint
                .borrow_mut()
                .write(bytes),
            Self::Immediate(output) => output.write(bytes),
        }
    }

    /// Exposes only pollable ownership for endpoint visits and close barriers.
    /// Immediate and unavailable destinations have no endpoint to admit or retire.
    pub(crate) fn endpoint(&self) -> Option<&ControlEndpoint> {
        match self {
            Self::Endpoint(endpoint) => Some(endpoint),
            Self::Unavailable | Self::Immediate(_) => None,
        }
    }

    /// Reports the immediate sink's latched write failure for its parent transport dispatch.
    /// Pollable errors are delivered separately through endpoint events.
    pub(super) fn has_failed(&self) -> bool {
        match self {
            Self::Immediate(output) => output.failed,
            Self::Unavailable | Self::Endpoint(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn immediate_outputs_do_not_enter_the_pollable_endpoint_path() {
        use std::fs::OpenOptions;
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;

        use soma_runtime::witness::ledger::live_counts;

        use super::ControlOutput;

        let null: OwnedFd = OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .expect("failed to open /dev/null")
            .into();
        let baseline = live_counts().descriptors;
        let output = ControlOutput::from_descriptor(null);
        assert!(matches!(output, ControlOutput::Immediate(_)));
        assert_eq!(live_counts().descriptors, baseline + 1);
        drop(output);
        assert_eq!(live_counts().descriptors, baseline);

        let (stream, _peer) = UnixStream::pair().expect("failed to create pollable control output");
        let output = ControlOutput::from_descriptor(stream.into());
        assert!(
            output
                .endpoint()
                .is_some()
        );
        assert!(matches!(output, ControlOutput::Endpoint(_)));
        drop(output);
    }
}
