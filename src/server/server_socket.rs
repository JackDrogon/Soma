use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Result, ServerError};
use crate::mux::mux_state::MuxState;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::set_blocking;
use crate::server::ServerSessions;
use crate::server::server_state::ServerState;
use bstr::BString;
use rustix::fs::Mode;
use rustix::process::umask;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;

/// Updates socket execute permissions to reflect attached server sessions.
#[derive(Clone, Copy)]
pub struct ServerSocket<'a> {
    server: &'a ServerState,
    mux: &'a MuxState,
    socket_path: &'a RefCell<BString>,
}

impl<'a> ServerSocket<'a> {
    /// Linux sockaddr_un reserves this many pathname bytes, including the terminating NUL.
    pub const PATH_CAPACITY: usize = 108;

    /// Lends socket state and live model/path cells without sampling them at construction.
    pub fn new(server: &'a ServerState, mux: &'a MuxState, socket_path: &'a RefCell<BString>) -> Self {
        Self {
            server,
            mux,
            socket_path,
        }
    }

    /// Creates the listener with tmux's mode mask, backlog and descriptor inheritance flags.
    pub fn create_listener(&self, flags: ClientFlags) -> Result<UnixListener> {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};

        let path = self
            .socket_path
            .borrow()
            .clone();
        if path.len() >= Self::PATH_CAPACITY {
            return Err(ServerError::SocketCreate {
                path,
                source: rustix::io::Errno::NAMETOOLONG.into(),
            }
            .into());
        }
        let path_c = build_c_string(|value| value.bytes(&path));
        let address = SocketAddrUnix::new(path_c.as_c_str()).map_err(|error| ServerError::SocketCreate {
            path: path.clone(),
            source: error.into(),
        })?;
        let _ = rustix::fs::unlink(path_c.as_c_str());
        let descriptor =
            rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).map_err(|error| {
                ServerError::SocketCreate {
                    path: path.clone(),
                    source: error.into(),
                }
            })?;

        let mask = if flags.contains(ClientFlags::DEFAULT_SOCKET) {
            0o117
        } else {
            0o177
        };
        let original_mask = umask(Mode::from_bits_retain(mask));
        let bound = rustix::net::bind(&descriptor, &address);
        umask(original_mask);
        bound.map_err(|error| ServerError::SocketCreate {
            path: path.clone(),
            source: error.into(),
        })?;
        rustix::net::listen(&descriptor, 128).map_err(|error| ServerError::SocketCreate {
            path,
            source: error.into(),
        })?;
        set_blocking(descriptor.as_fd(), false);
        Ok(UnixListener::from(descriptor))
    }

    /// Applies the fixed tmux read-to-execute permission rule only when attachment changes.
    pub fn update(&self) {
        let attached = {
            self.mux
                .assert_registry_unborrowed();
            let registry = self
                .mux
                .registry()
                .borrow();
            let sessions = ServerSessions::new(&registry).keys();
            sessions
                .into_iter()
                .any(|key| {
                    registry
                        .session(key)
                        .expect("indexed session disappeared")
                        .attached()
                        != 0
                })
        };
        let changed = self
            .server
            .socket_attachment_changed(attached);
        if !changed {
            return;
        }
        let socket_path = self
            .socket_path
            .borrow()
            .clone();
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

    mod listener_flags {
        use super::*;

        /// Given a private socket path, when listening, then the descriptor is nonblocking and inheritable.
        #[test]
        fn listener_keeps_nonblocking_and_inheritance_flags() {
            // Given
            let root = crate::app::test_support::new_run_root("listener-flags");
            let core = crate::app::core::test_support::test_core();
            let path = root.join("socket");
            core.set_socket_path(
                path.as_os_str()
                    .as_encoded_bytes()
                    .into(),
            );
            // When
            let server = core.server_borrow();
            let listener = ServerSocket::new(
                server.state(),
                core.mux_borrow()
                    .mux(),
                server.socket_path(),
            )
            .create_listener(ClientFlags::empty())
            .unwrap();
            // Then
            let flags = rustix::fs::fcntl_getfl(&listener).unwrap();
            assert!(flags.contains(rustix::fs::OFlags::NONBLOCK), "listener is blocking");
            assert_eq!(
                rustix::io::fcntl_getfd(&listener),
                Ok(rustix::io::FdFlags::empty()),
                "listener inheritance"
            );
            drop(listener);
            std::fs::remove_dir_all(root).unwrap();
        }

        /// Given either socket policy, listener success and bind failure both restore the incoming umask.
        #[test]
        fn listener_modes_and_umask_restoration_follow_the_socket_policy() {
            let root = crate::app::test_support::new_run_root("listener-umask");
            let server = ServerState::new();
            let mux = MuxState::new();
            let path = root.join("socket");
            let path_bytes = BString::from(
                path.as_os_str()
                    .as_bytes(),
            );
            let socket_path = RefCell::new(path_bytes);
            let socket = ServerSocket::new(&server, &mux, &socket_path);
            let original_mask = umask(Mode::empty());
            umask(original_mask);

            for (flags, expected_mode) in [(ClientFlags::DEFAULT_SOCKET, 0o660), (ClientFlags::empty(), 0o600)] {
                let listener = socket
                    .create_listener(flags)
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
            *socket_path.borrow_mut() = missing_parent
                .as_os_str()
                .as_bytes()
                .into();
            let result = socket.create_listener(ClientFlags::empty());
            let restored_mask = umask(original_mask);
            assert!(result.is_err(), "bind with a missing parent succeeded");
            assert_eq!(restored_mask, original_mask);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    mod permissions {
        use super::*;

        /// C server.c:345–367 sets execute bits from read bits on first attach and clears them only at last detach.
        #[test]
        fn permissions_follow_live_sessions_until_the_last_attachment_disappears() {
            let root = crate::app::test_support::new_run_root("socket-attachments");
            let core = crate::app::core::test_support::test_core();
            let first = crate::client::test_support::session(&core, b"first");
            let second = crate::client::test_support::session(&core, b"second");
            let path = root.join("socket");
            let listener = UnixListener::bind(&path).unwrap();
            core.set_socket_path(
                path.as_os_str()
                    .as_bytes()
                    .into(),
            );
            let server = core.server_borrow();
            let mux = core.mux_borrow();
            let socket = ServerSocket::new(server.state(), mux.mux(), server.socket_path());

            for (initial, attached) in [(0o640, 0o750), (0o604, 0o705), (0o044, 0o055), (0o220, 0o220)] {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(initial)).unwrap();
                socket.update();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(first)
                        .unwrap()
                        .note_attached_client()
                });
                socket.update();
                assert_eq!(
                    std::fs::metadata(&path)
                        .unwrap()
                        .mode()
                        & 0o777,
                    attached
                );

                // Another attach, or a nonfinal detach, must not reapply permissions.
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(second)
                        .unwrap()
                        .note_attached_client()
                });
                socket.update();
                assert_eq!(
                    std::fs::metadata(&path)
                        .unwrap()
                        .mode()
                        & 0o777,
                    0o777
                );
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(first)
                        .unwrap()
                        .reset_attached()
                });
                socket.update();
                assert_eq!(
                    std::fs::metadata(&path)
                        .unwrap()
                        .mode()
                        & 0o777,
                    0o777
                );

                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(second)
                        .unwrap()
                        .reset_attached()
                });
                socket.update();
                assert_eq!(
                    std::fs::metadata(&path)
                        .unwrap()
                        .mode()
                        & 0o777,
                    0o666
                );
            }
            drop(listener);
            std::fs::remove_dir_all(root).unwrap();
        }

        /// C server.c:352–356 commits last before stat failure, retrying permissions only on a later transition.
        #[test]
        fn failed_attach_stat_is_not_retried_until_detach_and_reattach() {
            let root = crate::app::test_support::new_run_root("socket-attach-stat");
            let core = crate::app::core::test_support::test_core();
            let session = crate::client::test_support::session(&core, b"attached");
            let path = root.join("socket");
            core.set_socket_path(
                path.as_os_str()
                    .as_bytes()
                    .into(),
            );
            let server = core.server_borrow();
            let mux = core.mux_borrow();
            let socket = ServerSocket::new(server.state(), mux.mux(), server.socket_path());
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .note_attached_client()
            });
            socket.update();
            let listener = UnixListener::bind(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();

            socket.update();
            assert_eq!(
                std::fs::metadata(&path)
                    .unwrap()
                    .mode()
                    & 0o777,
                0o640
            );
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .reset_attached()
            });
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o751)).unwrap();
            socket.update();
            assert_eq!(
                std::fs::metadata(&path)
                    .unwrap()
                    .mode()
                    & 0o777,
                0o640
            );
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .note_attached_client()
            });
            socket.update();
            assert_eq!(
                std::fs::metadata(&path)
                    .unwrap()
                    .mode()
                    & 0o777,
                0o750
            );

            drop(listener);
            std::fs::remove_dir_all(root).unwrap();
        }

        /// Given a retained view, each operation reads the current path, but unchanged attachment skips it.
        #[test]
        fn socket_paths_are_sampled_at_operations_and_skipped_for_unchanged_attachment() {
            let root = crate::app::test_support::new_run_root("socket-path-sampling");
            let server = ServerState::new();
            let mux = MuxState::new();
            let socket_path = RefCell::new(BString::from(vec![b'x'; ServerSocket::PATH_CAPACITY]));
            let socket = ServerSocket::new(&server, &mux, &socket_path);
            let listener_path = root.join("listener");
            *socket_path.borrow_mut() = listener_path
                .as_os_str()
                .as_bytes()
                .into();

            let listener = socket
                .create_listener(ClientFlags::empty())
                .unwrap();
            assert_eq!(
                listener
                    .local_addr()
                    .unwrap()
                    .as_pathname(),
                Some(listener_path.as_path())
            );
            let updated_path = root.join("updated");
            std::fs::File::create(&updated_path).unwrap();
            std::fs::set_permissions(&updated_path, std::fs::Permissions::from_mode(0o777)).unwrap();
            *socket_path.borrow_mut() = updated_path
                .as_os_str()
                .as_bytes()
                .into();
            socket.update();
            let mode = std::fs::metadata(&updated_path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o666);

            let path_borrow = socket_path.borrow_mut();
            socket.update();
            drop(path_borrow);
            drop(listener);
            std::fs::remove_dir_all(root).unwrap();
        }

        /// Given a missing path, attachment is committed before metadata fails and is not retried unchanged.
        #[test]
        fn missing_paths_still_commit_the_attachment_cache() {
            let root = crate::app::test_support::new_run_root("socket-missing-path");
            let server = ServerState::new();
            let mux = MuxState::new();
            let path = root.join("socket");
            let socket_path = RefCell::new(BString::from(
                path.as_os_str()
                    .as_bytes(),
            ));
            let socket = ServerSocket::new(&server, &mux, &socket_path);

            socket.update();
            std::fs::File::create(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
            socket.update();
            let mode = std::fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o777, "unchanged attachment retried a failed metadata lookup");
            std::fs::remove_dir_all(root).unwrap();
        }

        /// Given an unattached socket path, when attachment changes once, then execute bits are cleared only once.
        #[test]
        fn unattached_permissions_are_updated_only_when_attachment_changes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let root = crate::app::test_support::new_run_root("server-socket");
            let path = root.join("socket");
            std::fs::File::create(&path).expect("socket fixture creation failed");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).unwrap();
            core.set_socket_path(
                path.as_os_str()
                    .as_encoded_bytes()
                    .into(),
            );
            let server = core.server_borrow();
            let socket = ServerSocket::new(
                server.state(),
                core.mux_borrow()
                    .mux(),
                server.socket_path(),
            );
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
