use crate::app::core::CoreState;
use crate::app::server::server_socket_error;
use crate::app::server_client::ClientFlags;
use crate::app::server_sessions::ServerSessions;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use bstr::BString;
use nix::errno::Errno;
use nix::sys::stat::{Mode, umask};
use std::ffi::OsStr;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;

/// Updates socket execute permissions to reflect attached server sessions.
#[derive(Clone, Copy)]
pub(crate) struct ServerSocket<'a> {
    core: &'a CoreState,
}

impl<'a> ServerSocket<'a> {
    /// Linux sockaddr_un reserves this many pathname bytes, including the terminating NUL.
    pub(crate) const PATH_CAPACITY: usize = 108;

    /// Borrows the role root and its socket attachment cache.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Creates the listener with tmux's mode mask, backlog and descriptor inheritance flags.
    pub(crate) fn create_listener(&self, flags: ClientFlags) -> Result<UnixListener, BString> {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};

        let path = self
            .core
            .socket_path();
        if path.len() >= Self::PATH_CAPACITY {
            return Err(server_socket_error(&path, Errno::ENAMETOOLONG));
        }
        let path_c = build_c_string_or_fatal(|value| value.bytes(&path));
        let address = SocketAddrUnix::new(path_c.as_c_str())
            .map_err(|error| server_socket_error(&path, Errno::from_raw(error.raw_os_error())))?;
        let _ = nix::unistd::unlink(path_c.as_c_str());
        let descriptor = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None)
            .map_err(|error| server_socket_error(&path, Errno::from_raw(error.raw_os_error())))?;

        let mask = if flags.contains(ClientFlags::DEFAULT_SOCKET) {
            0o117
        } else {
            0o177
        };
        let original_mask = umask(Mode::from_bits_retain(mask));
        let bound = rustix::net::bind(&descriptor, &address);
        umask(original_mask);
        bound.map_err(|error| server_socket_error(&path, Errno::from_raw(error.raw_os_error())))?;
        rustix::net::listen(&descriptor, 128)
            .map_err(|error| server_socket_error(&path, Errno::from_raw(error.raw_os_error())))?;
        crate::app::tmux::setblocking(descriptor.as_raw_fd(), 0);
        Ok(UnixListener::from(descriptor))
    }

    /// Applies the fixed tmux read-to-execute permission rule only when attachment changes.
    pub(crate) fn update(&self) {
        let attached = self
            .core
            .with_registry(|registry| {
                ServerSessions::new(registry)
                    .keys()
                    .into_iter()
                    .any(|key| {
                        registry
                            .session(key)
                            .expect("indexed session disappeared")
                            .attached
                            != 0
                    })
            });
        let changed = self
            .core
            .with_server_state(|state| state.socket_attachment_changed(attached));
        if !changed {
            return;
        }
        let socket_path = self
            .core
            .socket_path();
        let socket_path = OsStr::from_bytes(c_string_bytes(&socket_path));
        let Ok(metadata) = std::fs::metadata(socket_path) else {
            return;
        };
        let mut mode = metadata
            .permissions()
            .mode()
            & 0o777;
        if attached {
            for (read, execute) in [(0o400, 0o100), (0o040, 0o010), (0o004, 0o001)] {
                if mode & read != 0 {
                    mode |= execute;
                }
            }
        } else {
            mode &= !0o111;
        }
        // Upstream treats a missing socket or a refused chmod as a best-effort update.
        let _ = std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    mod permissions {
        use super::*;

        /// Given an unattached socket path, when attachment changes once, then execute bits are cleared only once.
        #[test]
        fn unattached_permissions_are_updated_only_when_attachment_changes() {
            // Given
            let core = crate::app::core::test_core();
            let root = crate::platform::alloc_failure_harness::new_run_root("server-socket");
            let path = root.join("socket");
            std::fs::File::create(&path).expect("socket fixture creation failed");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
            core.set_socket_path(
                path.as_os_str()
                    .as_encoded_bytes()
                    .into(),
            );
            let socket = ServerSocket::new(&core);
            // When
            socket.update();
            // Then
            let mode = std::fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o666, "execute bits retained");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
            socket.update();
            let mode = std::fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o777, "unchanged attachment wrote permissions");
            std::fs::remove_file(path).unwrap();
        }
    }
}
