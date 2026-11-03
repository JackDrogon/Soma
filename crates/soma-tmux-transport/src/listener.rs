//! The server's listening socket (C `server_create_socket`): the IPC instance that `ListenerSession` accepts on.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;
use std::{fs, io};

use rustix::fs::Mode;
use rustix::process::umask;
use rustix::{io as rustix_io, net};

/// Linux sockaddr_un reserves this many pathname bytes, including the terminating NUL.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::listener::{SOCKET_PATH_CAPACITY, SocketAccess, create_listener};
///
/// let path = vec![b'x'; SOCKET_PATH_CAPACITY];
/// let error = create_listener(&path, SocketAccess::Owner).unwrap_err();
/// assert_eq!(error.raw_os_error(), Some(rustix::io::Errno::NAMETOOLONG.raw_os_error()));
/// ```
pub const SOCKET_PATH_CAPACITY: usize = 108;

/// Who besides the owner may connect to a new socket (upstream `server_create_socket()`'s two umasks).
///
/// # Examples
///
/// ```
/// use std::os::unix::ffi::OsStrExt;
/// use std::os::unix::fs::PermissionsExt;
///
/// use soma_tmux_transport::listener::{SocketAccess, create_listener};
///
/// let path = std::env::temp_dir().join(format!("soma-socket-access-{}.sock", std::process::id()));
/// for (access, mode) in [(SocketAccess::Owner, 0o600), (SocketAccess::OwnerAndGroup, 0o660)] {
///     let listener = create_listener(
///         path.as_os_str()
///             .as_bytes(),
///         access,
///     )
///     .unwrap();
///     assert_eq!(
///         std::fs::metadata(&path)
///             .unwrap()
///             .permissions()
///             .mode()
///             & 0o777,
///         mode
///     );
///     drop(listener);
///     std::fs::remove_file(&path).unwrap();
/// }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SocketAccess {
    /// Only the owner may connect.
    Owner,
    /// The owner's group may connect too.
    OwnerAndGroup,
}

impl SocketAccess {
    /// The umask the socket is bound under; execute bits and every bit for others are always masked.
    fn umask(self) -> Mode {
        let bits = match self {
            Self::Owner => 0o177,
            Self::OwnerAndGroup => 0o117,
        };
        Mode::from_bits_retain(bits)
    }
}

/// Creates the listener at `path` with tmux's mode mask, backlog and descriptor inheritance flags.
/// The incoming umask is restored whether or not binding succeeds.
///
/// # Errors
/// The path does not fit a Unix socket address, or creating, binding, listening on or configuring the socket fails.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::listener::SocketAccess;
/// use soma_tmux_transport::listener::create_listener;
/// use std::os::unix::{ffi::OsStrExt, net::UnixStream};
///
/// let path = std::env::temp_dir().join(format!("soma-create-listener-{}.sock", std::process::id()));
/// let listener = create_listener(path.as_os_str().as_bytes(), SocketAccess::Owner).unwrap();
/// assert!(matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock));
/// let _other = UnixStream::connect(&path).unwrap();
/// let (accepted, _) = listener.accept().unwrap();
/// drop((accepted, listener));
/// std::fs::remove_file(path).unwrap();
/// ```
pub fn create_listener(path: &[u8], access: SocketAccess) -> io::Result<UnixListener> {
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};

    if path.len() >= SOCKET_PATH_CAPACITY {
        return Err(rustix_io::Errno::NAMETOOLONG.into());
    }
    let address = SocketAddrUnix::new(path)?;
    let _ = fs::remove_file(OsStr::from_bytes(path));
    let descriptor = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;

    let original_mask = umask(access.umask());
    let bound = net::bind(&descriptor, &address);
    umask(original_mask);
    bound?;
    net::listen(&descriptor, 128)?;
    let listener = UnixListener::from(descriptor);
    listener.set_nonblocking(true)?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;
    use std::{env, fs};

    use soma_test_harness::child_test::run_isolated_child;

    use super::*;

    /// `create_listener` changes the process-wide umask for the length of a bind. Run beside other tests
    /// in one process, that mask leaks into them: into their umask reads, the modes of files and
    /// directories they create, and the umask of children they fork. So every test that binds runs
    /// alone in its own sandboxed process, and only there with this variable set.
    const CHILD_ENV: &str = "SOMA_LISTENER_UMASK_CHILD";

    /// Runs `test` in its own process unless this already is that process.
    fn in_own_process(test: &str) -> bool {
        if env::var_os(CHILD_ENV).is_some() {
            return true;
        }
        run_isolated_child(CHILD_ENV, &format!("listener::tests::{test}"));
        false
    }

    /// A run directory in the sandbox's private `/tmp`, gone with the sandbox.
    fn new_run_root(case: &str) -> PathBuf {
        let root = env::temp_dir().join(case);
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// Given a private socket path, when listening, then the descriptor is nonblocking and inheritable.
    #[test]
    fn listener_keeps_nonblocking_and_inheritance_flags() {
        use rustix::{fs, io};
        if !in_own_process("listener_keeps_nonblocking_and_inheritance_flags") {
            return;
        }
        // Given
        let root = new_run_root("listener-flags");
        let path = root.join("socket");
        // When
        let listener = create_listener(
            path.as_os_str()
                .as_bytes(),
            SocketAccess::Owner,
        )
        .unwrap();
        // Then
        let flags = fs::fcntl_getfl(&listener).unwrap();
        assert!(flags.contains(fs::OFlags::NONBLOCK), "listener is blocking");
        assert_eq!(io::fcntl_getfd(&listener), Ok(io::FdFlags::empty()), "listener inheritance");
        drop(listener);
    }

    /// Given either socket policy, listener success and bind failure both restore the incoming umask.
    #[test]
    fn listener_modes_and_umask_restoration_follow_the_socket_policy() {
        use std::fs;
        if !in_own_process("listener_modes_and_umask_restoration_follow_the_socket_policy") {
            return;
        }
        let root = new_run_root("listener-umask");
        let path = root.join("socket");
        let original_mask = umask(Mode::empty());
        umask(original_mask);

        for (access, expected_mode) in [(SocketAccess::OwnerAndGroup, 0o660), (SocketAccess::Owner, 0o600)] {
            let listener = create_listener(
                path.as_os_str()
                    .as_bytes(),
                access,
            )
            .unwrap();
            let restored_mask = umask(original_mask);
            assert_eq!(restored_mask, original_mask);
            let mode = fs::metadata(&path)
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
            SocketAccess::Owner,
        );
        let restored_mask = umask(original_mask);
        assert!(result.is_err(), "bind with a missing parent succeeded");
        assert_eq!(restored_mask, original_mask);
    }
}
