//! The server's listening socket (C `server_create_socket`): the IPC instance that `run_listener` accepts on.

use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Result, ServerError};
use crate::platform::bytes::build_c_string;
use crate::platform::set_blocking;
use rustix::fs::Mode;
use rustix::process::umask;
use std::os::fd::AsFd;
use std::os::unix::net::UnixListener;

/// Linux sockaddr_un reserves this many pathname bytes, including the terminating NUL.
pub const SOCKET_PATH_CAPACITY: usize = 108;

/// Creates the listener at `path` with tmux's mode mask, backlog and descriptor inheritance flags.
pub fn create_listener(path: &[u8], flags: ClientFlags) -> Result<UnixListener> {
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};

    // Every failure reports the raw path bytes, as C prints them.
    let failed = |source: std::io::Error| ServerError::SocketCreate {
        path: path
            .to_vec()
            .into(),
        source,
    };
    if path.len() >= SOCKET_PATH_CAPACITY {
        return Err(failed(rustix::io::Errno::NAMETOOLONG.into()).into());
    }
    let path_c = build_c_string(|value| value.bytes(path));
    let address = SocketAddrUnix::new(path_c.as_c_str()).map_err(|error| failed(error.into()))?;
    let _ = rustix::fs::unlink(path_c.as_c_str());
    let descriptor = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None)
        .map_err(|error| failed(error.into()))?;

    let mask = if flags.contains(ClientFlags::DEFAULT_SOCKET) {
        0o117
    } else {
        0o177
    };
    let original_mask = umask(Mode::from_bits_retain(mask));
    let bound = rustix::net::bind(&descriptor, &address);
    umask(original_mask);
    bound.map_err(|error| failed(error.into()))?;
    rustix::net::listen(&descriptor, 128).map_err(|error| failed(error.into()))?;
    set_blocking(descriptor.as_fd(), false);
    Ok(UnixListener::from(descriptor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    /// Given a private socket path, when listening, then the descriptor is nonblocking and inheritable.
    #[test]
    fn listener_keeps_nonblocking_and_inheritance_flags() {
        // Given
        let root = crate::app::test_support::new_run_root("listener-flags");
        let path = root.join("socket");
        // When
        let listener = create_listener(
            path.as_os_str()
                .as_bytes(),
            ClientFlags::empty(),
        )
        .unwrap();
        // Then
        let flags = rustix::fs::fcntl_getfl(&listener).unwrap();
        assert!(flags.contains(rustix::fs::OFlags::NONBLOCK), "listener is blocking");
        assert_eq!(rustix::io::fcntl_getfd(&listener), Ok(rustix::io::FdFlags::empty()), "listener inheritance");
        drop(listener);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Given either socket policy, listener success and bind failure both restore the incoming umask.
    #[test]
    fn listener_modes_and_umask_restoration_follow_the_socket_policy() {
        let root = crate::app::test_support::new_run_root("listener-umask");
        let path = root.join("socket");
        let original_mask = umask(Mode::empty());
        umask(original_mask);

        for (flags, expected_mode) in [(ClientFlags::DEFAULT_SOCKET, 0o660), (ClientFlags::empty(), 0o600)] {
            let listener = create_listener(
                path.as_os_str()
                    .as_bytes(),
                flags,
            )
            .unwrap();
            let restored_mask = umask(original_mask);
            assert_eq!(restored_mask, original_mask);
            let mode = std::fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, expected_mode);
            drop(listener);
        }

        let missing_parent = root.join("missing/socket");
        let result = create_listener(
            missing_parent
                .as_os_str()
                .as_bytes(),
            ClientFlags::empty(),
        );
        let restored_mask = umask(original_mask);
        assert!(result.is_err(), "bind with a missing parent succeeded");
        assert_eq!(restored_mask, original_mask);
        std::fs::remove_dir_all(root).unwrap();
    }
}
