use std::io as std_io;

use core::ffi::{c_int, c_short, c_uint, c_void};

use tokio::runtime::{Builder, Runtime};

pub(crate) mod backend;
pub(crate) mod bootstrap;
pub(crate) mod buffer;
/// Native resource accounting. Ordinary builds compile it out; test builds keep
/// it so the negative controls can run without a probe binary.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) mod census;
/// Bounded owner channels that report their own slots and queued payload.
pub(crate) mod channel;
pub(crate) mod deadline;
pub(crate) mod fd;
pub(crate) mod flow;
pub(crate) mod identity;
pub(crate) mod io;
#[cfg(soma_internal_resource_probe)]
pub(crate) mod probe;
pub(crate) mod reactor;
mod signal;
pub(crate) mod slots;
#[cfg(feature = "usdt-probes")]
pub(crate) mod trace;
pub(crate) mod witness;

pub(crate) use signal::RoleSignalReceivers;

pub(super) type EventCallback = Option<unsafe extern "C" fn(c_int, c_short, *mut c_void)>;

/// Backend-neutral identity stored in C-allocated application objects.
///
/// A copied token is not an owner. Slot zero is permanently invalid so that
/// zeroed C memory is a valid uninitialized value. `generation` identifies a
/// sidecar lifetime; a backend keeps rearm revisions separately.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct EventToken {
    pub slot: u32,
    pub generation: u32,
}

impl EventToken {
    pub const INVALID: Self = Self {
        slot: 0,
        generation: 0,
    };

    pub(crate) const fn is_valid(self) -> bool {
        self.slot != 0 && self.generation != 0
    }
}

#[derive(Copy, Clone, Debug, Default)]
#[repr(C)]
pub struct event {
    pub token: EventToken,
}

impl event {
    pub const ZERO: Self = Self {
        token: EventToken::INVALID,
    };
}

#[derive(Copy, Clone, Debug, Default)]
#[repr(C)]
pub struct evbuffer {
    pub token: EventToken,
}

#[derive(Copy, Clone, Debug, Default)]
#[repr(C)]
pub struct bufferevent {
    pub token: EventToken,
}

pub type bufferevent_data_cb = Option<unsafe extern "C" fn(*mut bufferevent, *mut c_void)>;
pub type bufferevent_event_cb =
    Option<unsafe extern "C" fn(*mut bufferevent, c_short, *mut c_void)>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct evbuffer_eol_style(pub c_uint);

impl evbuffer_eol_style {
    pub const EVBUFFER_EOL_ANY: Self = Self(0);
    pub const EVBUFFER_EOL_CRLF: Self = Self(1);
    pub const EVBUFFER_EOL_CRLF_STRICT: Self = Self(2);
    pub const EVBUFFER_EOL_LF: Self = Self(3);
    pub const EVBUFFER_EOL_NUL: Self = Self(4);
}

pub(crate) fn build_current_thread() -> std_io::Result<Runtime> {
    Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use tokio::io::unix::AsyncFd;
    use tokio::signal::unix::{SignalKind, signal};
    use tokio::time::{sleep, timeout};

    use super::build_current_thread;

    const TEST_TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn current_thread_runtime_supports_io_time_and_signal() -> io::Result<()> {
        let runtime = build_current_thread()?;
        let (reader, mut writer) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        writer.set_nonblocking(true)?;

        // Keep a second owned handle only to drain the first readiness and force
        // AsyncFd::try_io to observe and clear a real WouldBlock result.
        let mut drain_reader = reader.try_clone()?;

        runtime.block_on(async move {
            timeout(TEST_TIMEOUT, async move {
                let async_reader = AsyncFd::new(reader)?;
                let signal_listener = signal(SignalKind::user_defined1())?;
                sleep(Duration::from_millis(5)).await;

                writer.write_all(b"a")?;
                let mut readiness = async_reader.readable().await?;

                let mut drained = [0; 1];
                drain_reader.read_exact(&mut drained)?;
                assert_eq!(drained, [b'a']);

                let mut empty = [0; 1];
                assert!(
                    readiness
                        .try_io(|stream| stream.get_ref().read(&mut empty))
                        .is_err()
                );
                drop(readiness);

                writer.write_all(b"b")?;
                loop {
                    let mut readiness = async_reader.readable().await?;
                    let mut received = [0; 1];
                    match readiness.try_io(|stream| stream.get_ref().read(&mut received)) {
                        Ok(result) => {
                            assert_eq!(result?, 1);
                            assert_eq!(received, [b'b']);
                            break;
                        }
                        Err(_would_block) => continue,
                    }
                }

                drop(signal_listener);
                Ok(())
            })
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
        })
    }
}
