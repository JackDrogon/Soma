use rustix::process::getuid;
use soma_client::client::Client;
use soma_client::client_state::ClientState;
use soma_kernel::error::bytes::ByteWriter;
use soma_kernel::error::{Error, Message, ServerError};

use super::server_acl_map::ServerAclMap;
use super::server_acl_principal::ServerAclPrincipal;
use crate::server_state::ServerState;

/// ACL decisions and updates over one server root, with borrows ending before client updates.
/// Borrows, but does not own, the permission table and client registry used by upstream `server-acl.c`.
#[derive(Clone, Copy)]
pub struct ServerAcl<'a> {
    server: &'a ServerState,
    clients: &'a ClientState,
}

impl<'a> ServerAcl<'a> {
    /// Borrows the server's ACL for this call chain.
    pub fn new(server: &'a ServerState, clients: &'a ClientState) -> Self {
        Self {
            server,
            clients,
        }
    }

    /// Exclusively borrows this root's table for a synchronous operation.
    /// The callback must not re-enter ACL access; its borrow ends before this method returns.
    fn with_acl_entries<R>(&self, use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
        self.server
            .with_acl_entries(use_entries)
    }

    /// Resets access to root and the server owner.
    /// Port of `server_acl_init()`; initialization does not recompute existing client flags.
    pub fn init(&self) {
        self.with_acl_entries(|acl| acl.init(getuid().as_raw()));
    }

    /// Applies `server_acl_check()` to peer credentials, where `u32::MAX` means unavailable.
    /// An unavailable UID is denied; an unavailable GID still permits an explicit user entry.
    /// Returns the read-only bit, or `None` when access is denied.
    fn access(&self, uid: u32, gid: u32) -> Option<bool> {
        if uid == u32::MAX {
            return None;
        }
        let gid = (gid != u32::MAX).then_some(gid);
        self.with_acl_entries(|acl| acl.access(uid, gid))
    }

    /// Rechecks accepted clients after an ACL mutation, snapshotting credentials before updates.
    /// Port of `server_acl_update()`; denied clients receive the fixed exit message, while
    /// permitted clients have their read-only flag set or cleared outside the ACL borrow.
    fn update_clients(&self) {
        let clients = {
            self.clients
                .assert_registry_unborrowed();
            let clients = self
                .clients
                .registry()
                .borrow();
            let keys = clients.client_keys();
            let mut snapshot = Vec::with_capacity(keys.len());
            for key in keys {
                let client = clients
                    .client(key)
                    .expect("active client disappeared");
                snapshot.push((key, client.peer_uid(), client.peer_gid()));
            }
            snapshot
        };
        for (key, uid, gid) in clients {
            let access = self.access(uid, gid);
            let mut clients = self
                .clients
                .registry()
                .borrow_mut();
            let client = clients
                .client_mut(key)
                .expect("checked client disappeared");
            match access {
                None => {
                    let error = Error::from(ServerError::AclAccessDenied);
                    client.exit_with_message(
                        error
                            .message()
                            .into(),
                    );
                }
                Some(read_only) => client.set_read_only(read_only),
            }
        }
    }

    /// Checks a new client's credentials and applies read-only access when required.
    /// Port of `server_acl_join()`; returns false on denial without requesting exit.
    /// Writable access leaves an existing read-only flag unchanged.
    pub fn join(&self, client: &mut Client) -> bool {
        let Some(read_only) = self.access(client.peer_uid(), client.peer_gid()) else {
            return false;
        };
        if read_only {
            client.set_read_only(true);
        }
        true
    }

    /// Prints access entries in user-then-group order, excluding root.
    /// Port of `server_acl_display()`; snapshots entries before NSS lookup, then calls `print`
    /// synchronously for each resolved name before looking up the next. The line builder preserves
    /// raw account-name bytes and the `U`/`G`, `R`/`W` labels, without borrowing ACL or client cells.
    pub fn display(&self, mut print: impl FnMut(&dyn Fn(&mut ByteWriter))) {
        let entries: Vec<_> = self.with_acl_entries(|acl| {
            acl.entries()
                .iter()
                .map(|(&principal, &read_only)| (principal, read_only))
                .collect()
        });
        for (principal, read_only) in entries {
            let kind = match principal {
                ServerAclPrincipal::User(uid) => {
                    if uid == 0 {
                        continue;
                    }
                    b'U'
                }
                ServerAclPrincipal::Group(_) => b'G',
            };
            let name = principal.display_name();
            let access = if read_only { b"R" } else { b"W" };
            print(&|message| {
                message.bytes(&name);
                message.bytes(b" (");
                message.narrow_char(i32::from(kind));
                message.bytes(b",");
                message.bytes(access);
                message.bytes(b")");
            });
        }
    }
    /// Adds a principal without changing an existing read-only entry.
    /// Port of `server_acl_allow()`; does not recompute connected clients' flags.
    pub fn allow(&self, principal: ServerAclPrincipal) {
        self.with_acl_entries(|acl| acl.allow(principal));
    }

    /// Whether the access table contains an explicit user or group entry.
    /// Port of `server_acl_find()`; checks only this principal, not user/group precedence.
    pub fn contains(&self, principal: ServerAclPrincipal) -> bool {
        self.with_acl_entries(|acl| {
            acl.entries()
                .contains_key(&principal)
        })
    }

    /// Removes the entry before recomputing active clients' access.
    /// Port of `server_acl_deny()`; an absent principal has no effect or client propagation.
    pub fn deny(&self, principal: ServerAclPrincipal) {
        if self.with_acl_entries(|acl| {
            acl.remove_entries(&principal)
                .is_some()
        }) {
            self.update_clients();
        }
    }

    /// Updates existing access before recomputing client flags, outside the ACL borrow.
    /// Port of `server_acl_allow_write()` and `server_acl_deny_write()`; an absent entry is
    /// unchanged, while an existing entry always triggers client propagation.
    pub fn set_read_only(&self, principal: ServerAclPrincipal, read_only: bool) {
        if self.with_acl_entries(|acl| acl.set_read_only(principal, read_only)) {
            self.update_clients();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod account_names {
        use super::*;

        /// Given account principals, when listed, then names match raw NSS bytes and missing ids say unknown.
        #[test]
        fn principal_names_match_the_account_database() {
            use std::process;
            // Given
            for (database, principal) in
                [("passwd", ServerAclPrincipal::User(0)), ("group", ServerAclPrincipal::Group(0))]
            {
                let output = process::Command::new("/usr/bin/timeout")
                    .args(["2", "/usr/bin/getent", database, "0"])
                    .output()
                    .expect("account database oracle starts");
                assert!(
                    output
                        .status
                        .success(),
                    "{output:?}"
                );
                let expected = output
                    .stdout
                    .split(|byte| *byte == b':')
                    .next()
                    .unwrap();
                // When / Then
                assert_eq!(principal.display_name(), expected, "{principal:?}");
            }
            for principal in [ServerAclPrincipal::User(u32::MAX), ServerAclPrincipal::Group(u32::MAX)] {
                assert_eq!(principal.display_name(), b"unknown", "{principal:?}");
            }
        }
    }

    mod access {
        use super::*;

        /// Given an owner and stale entries, when initialized, then only root and owner retain write access.
        #[test]
        fn initialization_allows_root_and_owner_and_clears_old_entries() {
            // Given
            let mut acl = ServerAclMap::default();
            let uid = 1000;
            // When
            acl.init(uid);
            // Then
            assert_eq!(acl.access(uid, None), Some(false));
            assert_eq!(acl.access(0, None), Some(false));
            acl.init(0);
            assert_eq!(
                acl.entries()
                    .len(),
                1
            );
            assert_eq!(acl.access(uid, None), None);
        }

        /// Given group access, when a user is read-only, then user access wins and allowing again preserves it.
        #[test]
        fn user_entries_override_groups_and_allow_preserves_read_only_access() {
            // Given
            let mut acl = ServerAclMap::default();
            let uid = 1234;
            let gid = 1234;
            let user = ServerAclPrincipal::User(uid);
            let group = ServerAclPrincipal::Group(gid);
            assert!(!acl.set_read_only(user, true));
            assert_eq!(acl.access(uid, Some(gid)), None);
            acl.allow(group);
            assert_eq!(acl.access(uid, Some(gid)), Some(false));
            acl.allow(user);
            assert!(acl.set_read_only(user, true));
            acl.allow(user);
            assert_eq!(acl.access(uid, Some(gid)), Some(true));
            assert_eq!(acl.access(uid, None), Some(true));
            assert_eq!(
                acl.entries()
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                [user, group]
            );
            acl.remove_entries(&user);
            assert_eq!(acl.access(uid, Some(gid)), Some(false));
        }

        /// Given an unknown uid, when an unrelated uid is allowed, then the unknown uid remains denied.
        #[test]
        fn allowing_one_uid_does_not_allow_another() {
            // Given
            let mut acl = ServerAclMap::default();
            let allowed = 1234;
            let denied = 5678;
            // When
            acl.allow(ServerAclPrincipal::User(allowed));
            // Then
            assert_eq!(acl.access(allowed, None), Some(false), "allowed uid {allowed}");
            assert_eq!(acl.access(denied, None), None, "denied uid {denied}");
        }
    }

    mod clients {
        use super::*;

        /// Unavailable credentials are denied; denied live clients receive the fixed exit message.
        #[test]
        fn clients_without_peer_credentials_are_rejected_and_flagged_for_exit() {
            use soma_client::exit_reply::ExitReply;
            use soma_kernel::client_flags::ClientFlags;

            use crate::test_fixtures as S;
            // Given
            let fixture = S::ServerFixture::new();
            let clients = fixture
                .borrow()
                .clients();
            let acl = ServerAcl::new(
                fixture
                    .borrow()
                    .state(),
                clients.clients(),
            );
            acl.init();
            assert_eq!(acl.access(u32::MAX, u32::MAX), None);
            let key = fixture
                .ui()
                .client(b"denied");
            let uid = clients.with_clients(|clients| {
                clients
                    .client(key)
                    .unwrap()
                    .peer_uid()
            });
            acl.deny(ServerAclPrincipal::User(uid));
            // When
            acl.update_clients();
            // Then
            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::EXIT)
                );
                assert!(matches!(
                    client.exit_reply(),
                    ExitReply::Exit { message: Some(message), .. } if message == b"access not allowed"
                ));
            });
            clients.with_clients_mut(|clients| {
                assert!(
                    !acl.join(
                        clients
                            .client_mut(key)
                            .unwrap()
                    )
                )
            });
        }

        /// Given a shared registry borrow, when clients are checked, then debug builds reject nested reads.
        #[test]
        fn updates_reject_nested_shared_client_access() {
            use std::panic;
            if !cfg!(debug_assertions) {
                return;
            }
            let server = ServerState::new();
            let clients = ClientState::new();
            let _borrow = clients
                .registry()
                .borrow();
            let acl = ServerAcl::new(&server, &clients);
            let panic = panic::catch_unwind(panic::AssertUnwindSafe(|| acl.update_clients()));
            assert!(panic.is_err());
        }
    }

    mod display {
        use soma_kernel::error::bytes::build_bytes;

        use super::*;

        /// Given mixed entries, when printing re-enters the cells, then the original ordered snapshot is used.
        #[test]
        fn display_snapshots_before_print_callbacks_and_preserves_entry_order() {
            let server = ServerState::new();
            let clients = ClientState::new();
            let acl = ServerAcl::new(&server, &clients);
            let user = ServerAclPrincipal::User(u32::MAX);
            let root_group = ServerAclPrincipal::Group(0);
            let unknown_group = ServerAclPrincipal::Group(u32::MAX);
            server.with_acl_entries(|entries| {
                entries.allow(unknown_group);
                assert!(entries.set_read_only(unknown_group, true));
                entries.allow(root_group);
                entries.allow(user);
                assert!(entries.set_read_only(user, true));
                entries.allow(ServerAclPrincipal::User(0));
            });
            let expected = [
                b"unknown (U,R)".to_vec(),
                [
                    root_group
                        .display_name()
                        .as_slice(),
                    b" (G,W)",
                ]
                .concat(),
                b"unknown (G,R)".to_vec(),
            ];
            let mut lines = Vec::new();

            // A listing neither borrows clients nor keeps ACL storage borrowed during output.
            let _clients = clients
                .registry()
                .borrow_mut();
            acl.display(|build| {
                server.with_acl_entries(|entries| {
                    *entries = ServerAclMap::default();
                });
                lines.push(build_bytes(build));
            });

            assert_eq!(lines, expected);
            assert!(!acl.contains(user));
        }
    }
}
