use std::cell::RefCell;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;

use bstr::BString;
use soma_mux::mux_state::MuxState;
use soma_text::c_string::c_string_bytes;

use crate::server_sessions::ServerSessions;
use crate::server_state::ServerState;

/// Updates socket execute permissions to reflect attached server sessions; the listener itself is created by the
/// transport (`crate::tmux_transport::create_listener`).
#[derive(Clone, Copy)]
pub struct ServerSocket<'a> {
    server: &'a ServerState,
    mux: &'a MuxState,
    socket_path: &'a RefCell<BString>,
}

impl<'a> ServerSocket<'a> {
    /// Lends socket state and live model/path cells without sampling them at construction.
    pub fn new(server: &'a ServerState, mux: &'a MuxState, socket_path: &'a RefCell<BString>) -> Self {
        Self {
            server,
            mux,
            socket_path,
        }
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
        let Ok(metadata) = fs::metadata(socket_path) else {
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
        let _ = fs::set_permissions(socket_path, fs::Permissions::from_mode(mode));
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::test_fixtures as S;

    mod permissions {
        use super::*;

        /// C server.c:345–367 sets execute bits from read bits on first attach and clears them only at last detach.
        #[test]
        fn permissions_follow_live_sessions_until_the_last_attachment_disappears() {
            use std::fs;

            use soma_test_harness::child_run;
            let root = child_run::new_run_root("socket-attachments");
            let fixture = S::ServerFixture::new();
            let first = S::session(fixture.borrow(), b"first");
            let second = S::session(fixture.borrow(), b"second");
            let path = root.join("socket");
            let listener = UnixListener::bind(&path).unwrap();
            *fixture
                .borrow()
                .socket_path()
                .borrow_mut() = path
                .as_os_str()
                .as_bytes()
                .into();
            let server = fixture.borrow();
            let mux = server.mux();
            let socket = ServerSocket::new(server.state(), mux.mux(), server.socket_path());

            for (initial, attached) in [(0o640, 0o750), (0o604, 0o705), (0o044, 0o055), (0o220, 0o220)] {
                fs::set_permissions(&path, fs::Permissions::from_mode(initial)).unwrap();
                socket.update();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(first)
                        .unwrap()
                        .note_attached_client()
                });
                socket.update();
                assert_eq!(
                    fs::metadata(&path)
                        .unwrap()
                        .mode()
                        & 0o777,
                    attached
                );

                // Another attach, or a nonfinal detach, must not reapply permissions.
                fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
                mux.with_registry_mut(|registry| {
                    registry
                        .session_mut(second)
                        .unwrap()
                        .note_attached_client()
                });
                socket.update();
                assert_eq!(
                    fs::metadata(&path)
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
                    fs::metadata(&path)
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
                    fs::metadata(&path)
                        .unwrap()
                        .mode()
                        & 0o777,
                    0o666
                );
            }
            drop(listener);
            fs::remove_dir_all(root).unwrap();
        }

        /// C server.c:352–356 commits last before stat failure, retrying permissions only on a later transition.
        #[test]
        fn failed_attach_stat_is_not_retried_until_detach_and_reattach() {
            use std::fs;

            use soma_test_harness::child_run;
            let root = child_run::new_run_root("socket-attach-stat");
            let fixture = S::ServerFixture::new();
            let session = S::session(fixture.borrow(), b"attached");
            let path = root.join("socket");
            *fixture
                .borrow()
                .socket_path()
                .borrow_mut() = path
                .as_os_str()
                .as_bytes()
                .into();
            let server = fixture.borrow();
            let mux = server.mux();
            let socket = ServerSocket::new(server.state(), mux.mux(), server.socket_path());
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .note_attached_client()
            });
            socket.update();
            let listener = UnixListener::bind(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

            socket.update();
            assert_eq!(
                fs::metadata(&path)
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
            fs::set_permissions(&path, fs::Permissions::from_mode(0o751)).unwrap();
            socket.update();
            assert_eq!(
                fs::metadata(&path)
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
                fs::metadata(&path)
                    .unwrap()
                    .mode()
                    & 0o777,
                0o750
            );

            drop(listener);
            fs::remove_dir_all(root).unwrap();
        }

        /// Given a retained view, each update reads the current path, but unchanged attachment skips it.
        #[test]
        fn socket_paths_are_sampled_at_operations_and_skipped_for_unchanged_attachment() {
            use std::fs;

            use soma_test_harness::child_run;
            let root = child_run::new_run_root("socket-path-sampling");
            let server = ServerState::new();
            let mux = MuxState::new();
            let socket_path = RefCell::new(BString::from(
                root.join("constructed")
                    .as_os_str()
                    .as_bytes(),
            ));
            let socket = ServerSocket::new(&server, &mux, &socket_path);
            let updated_path = root.join("updated");
            fs::File::create(&updated_path).unwrap();
            fs::set_permissions(&updated_path, fs::Permissions::from_mode(0o777)).unwrap();
            *socket_path.borrow_mut() = updated_path
                .as_os_str()
                .as_bytes()
                .into();
            socket.update();
            let mode = fs::metadata(&updated_path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o666);

            let path_borrow = socket_path.borrow_mut();
            socket.update();
            drop(path_borrow);
            fs::remove_dir_all(root).unwrap();
        }

        /// Given a missing path, attachment is committed before metadata fails and is not retried unchanged.
        #[test]
        fn missing_paths_still_commit_the_attachment_cache() {
            use std::fs;

            use soma_test_harness::child_run;
            let root = child_run::new_run_root("socket-missing-path");
            let server = ServerState::new();
            let mux = MuxState::new();
            let path = root.join("socket");
            let socket_path = RefCell::new(BString::from(
                path.as_os_str()
                    .as_bytes(),
            ));
            let socket = ServerSocket::new(&server, &mux, &socket_path);

            socket.update();
            fs::File::create(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
            socket.update();
            let mode = fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o777, "unchanged attachment retried a failed metadata lookup");
            fs::remove_dir_all(root).unwrap();
        }

        /// Given an unattached socket path, when attachment changes once, then execute bits are cleared only once.
        #[test]
        fn unattached_permissions_are_updated_only_when_attachment_changes() {
            use std::fs;

            use soma_test_harness::child_run;
            // Given
            let fixture = S::ServerFixture::new();
            let root = child_run::new_run_root("server-socket");
            let path = root.join("socket");
            fs::File::create(&path).expect("socket fixture creation failed");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
            *fixture
                .borrow()
                .socket_path()
                .borrow_mut() = path
                .as_os_str()
                .as_encoded_bytes()
                .into();
            let server = fixture.borrow();
            let socket = ServerSocket::new(
                server.state(),
                server
                    .mux()
                    .mux(),
                server.socket_path(),
            );
            // When
            socket.update();
            // Then
            let mode = fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o666, "execute bits retained");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
            socket.update();
            let mode = fs::metadata(&path)
                .unwrap()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o777, "unchanged attachment wrote permissions");
            fs::remove_file(path).unwrap();
        }
    }
}
