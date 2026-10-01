use crate::app::core::CoreState;
pub use crate::app::server_client::Client;
use crate::app::server_client::ClientFlags;
use crate::command::cmd_queue::QueueItemId;
use crate::platform::account;
use crate::process::proc::{PeerId, proc_get_peer_gid, proc_get_peer_uid};
use bstr::BString;
use nix::unistd::{Gid, Uid};
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerAclPrincipal {
    User(Uid),
    Group(Gid),
}

impl ServerAclPrincipal {
    fn order_key(self) -> (bool, u32) {
        match self {
            Self::User(uid) => (false, uid.as_raw()),
            Self::Group(gid) => (true, gid.as_raw()),
        }
    }
}

impl Ord for ServerAclPrincipal {
    fn cmp(&self, other: &Self) -> Ordering {
        Ord::cmp(&self.order_key(), &other.order_key())
    }
}

impl PartialOrd for ServerAclPrincipal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ServerAclMap {
    entries: BTreeMap<ServerAclPrincipal, bool>,
}

impl ServerAclMap {
    fn init(&mut self, uid: Uid) {
        self.entries
            .clear();
        if !uid.is_root() {
            self.allow(ServerAclPrincipal::User(Uid::from_raw(0)));
        }
        self.allow(ServerAclPrincipal::User(uid));
    }

    fn access(&self, uid: Uid, gid: Option<Gid>) -> Option<bool> {
        if let Some(&access) = self
            .entries
            .get(&ServerAclPrincipal::User(uid))
        {
            return Some(access);
        }
        self.entries
            .get(&ServerAclPrincipal::Group(gid?))
            .copied()
    }

    fn allow(&mut self, principal: ServerAclPrincipal) {
        self.entries
            .entry(principal)
            .or_insert(false);
    }

    fn set_read_only(&mut self, principal: ServerAclPrincipal, read_only: bool) -> bool {
        let Some(current) = self
            .entries
            .get_mut(&principal)
        else {
            return false;
        };
        *current = read_only;
        true
    }
}

fn server_acl_principal_name(principal: ServerAclPrincipal) -> BString {
    let name = match principal {
        ServerAclPrincipal::User(uid) => account::user_name(uid),
        ServerAclPrincipal::Group(gid) => account::group_name(gid),
    };
    match name {
        Some(name) => name,
        None => BString::from(b"unknown"),
    }
}

/// ACL decisions and updates over one server root, with borrows ending before client updates.
#[derive(Clone, Copy)]
pub(crate) struct ServerAcl<'a> {
    core: &'a CoreState,
}

impl<'a> ServerAcl<'a> {
    /// Borrows the server's ACL for this call chain.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    fn with_acl_entries<R>(&self, use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
        self.core
            .with_server_state(|state| state.with_acl_entries(use_entries))
    }

    /// Resets access to root and the server owner.
    pub(crate) fn init(&self) {
        self.with_acl_entries(|acl| acl.init(Uid::current()));
    }

    fn access(&self, peer: Option<PeerId>) -> Option<bool> {
        let peer = peer?;
        let (uid, gid) = self
            .core
            .server_state()
            .with_process(|process| (proc_get_peer_uid(process, peer), proc_get_peer_gid(process, peer)));
        if uid == u32::MAX {
            return None;
        }
        let gid = (gid != u32::MAX).then(|| Gid::from_raw(gid));
        self.with_acl_entries(|acl| acl.access(Uid::from_raw(uid), gid))
    }

    fn update_clients(&self) {
        let clients = self
            .core
            .with_registry(|registry| {
                let keys = registry.client_keys();
                let mut clients = Vec::with_capacity(keys.len());
                for key in keys {
                    let client = registry
                        .client(key)
                        .expect("active client disappeared");
                    clients.push((key, client.peer_id()));
                }
                clients
            });
        for (key, peer) in clients {
            let access = self.access(peer);
            self.core
                .with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("checked client disappeared");
                    match access {
                        None => {
                            client.exit_message = Some(BString::from(b"access not allowed"));
                            client
                                .flags
                                .insert(ClientFlags::EXIT);
                        }
                        Some(read_only) => client
                            .flags
                            .set(ClientFlags::READ_ONLY, read_only),
                    }
                });
        }
    }

    /// Checks a new client's credentials and applies read-only access when required.
    pub(crate) fn join(&self, client: &mut Client) -> bool {
        let Some(read_only) = self.access(client.peer_id()) else {
            return false;
        };
        if read_only {
            client
                .flags
                .insert(ClientFlags::READ_ONLY);
        }
        true
    }

    /// Prints access entries in user-then-group order, excluding root.
    pub(crate) fn display(&self, item: QueueItemId) {
        let entries: Vec<_> = self.with_acl_entries(|acl| {
            acl.entries
                .iter()
                .map(|(&principal, &read_only)| (principal, read_only))
                .collect()
        });
        for (principal, read_only) in entries {
            let kind = match principal {
                ServerAclPrincipal::User(uid) => {
                    if uid.is_root() {
                        continue;
                    }
                    b'U'
                }
                ServerAclPrincipal::Group(_) => b'G',
            };
            let name = server_acl_principal_name(principal);
            let access = if read_only { b"R" } else { b"W" };
            self.core
                .command_queues()
                .item(item)
                .print_fmt(|message| {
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
    pub(crate) fn allow(&self, principal: ServerAclPrincipal) {
        self.with_acl_entries(|acl| acl.allow(principal));
    }

    /// Whether the access table contains an explicit user or group entry.
    pub(crate) fn contains(&self, principal: ServerAclPrincipal) -> bool {
        self.with_acl_entries(|acl| {
            acl.entries
                .contains_key(&principal)
        })
    }

    /// Removes the entry before recomputing active clients' access.
    pub(crate) fn deny(&self, principal: ServerAclPrincipal) {
        if self.with_acl_entries(|acl| {
            acl.entries
                .remove(&principal)
                .is_some()
        }) {
            self.update_clients();
        }
    }

    /// Updates existing access before recomputing client flags, outside the ACL borrow.
    pub(crate) fn set_read_only(&self, principal: ServerAclPrincipal, read_only: bool) {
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
            // Given
            for (database, principal) in [
                ("passwd", ServerAclPrincipal::User(Uid::from_raw(0))),
                ("group", ServerAclPrincipal::Group(Gid::from_raw(0))),
            ] {
                let output = std::process::Command::new("/usr/bin/timeout")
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
                assert_eq!(server_acl_principal_name(principal), expected, "{principal:?}");
            }
            for principal in [
                ServerAclPrincipal::User(Uid::from_raw(u32::MAX)),
                ServerAclPrincipal::Group(Gid::from_raw(u32::MAX)),
            ] {
                assert_eq!(server_acl_principal_name(principal), b"unknown", "{principal:?}");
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
            let uid = Uid::from_raw(1000);
            // When
            acl.init(uid);
            // Then
            assert_eq!(acl.access(uid, None), Some(false));
            assert_eq!(acl.access(Uid::from_raw(0), None), Some(false));
            acl.init(Uid::from_raw(0));
            assert_eq!(
                acl.entries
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
            let uid = Uid::from_raw(1234);
            let gid = Gid::from_raw(1234);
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
                acl.entries
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                [user, group]
            );
            acl.entries
                .remove(&user);
            assert_eq!(acl.access(uid, Some(gid)), Some(false));
        }

        /// Given an unknown uid, when an unrelated uid is allowed, then the unknown uid remains denied.
        #[test]
        fn allowing_one_uid_does_not_allow_another() {
            // Given
            let mut acl = ServerAclMap::default();
            let allowed = Uid::from_raw(1234);
            let denied = Uid::from_raw(5678);
            // When
            acl.allow(ServerAclPrincipal::User(allowed));
            // Then
            assert_eq!(acl.access(allowed, None), Some(false), "allowed uid {allowed}");
            assert_eq!(acl.access(denied, None), None, "denied uid {denied}");
        }
    }

    mod clients {
        use super::*;

        /// Given a client without credentials, when ACL access is checked, then it is rejected with the fixed message.
        #[test]
        fn clients_without_peer_credentials_are_rejected_and_flagged_for_exit() {
            // Given
            let core = crate::app::core::test_core();
            let acl = ServerAcl::new(&core);
            acl.init();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("client fixture"))
            });
            // When
            acl.update_clients();
            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                assert!(
                    client
                        .flags
                        .contains(ClientFlags::EXIT)
                );
                assert_eq!(
                    client
                        .exit_message
                        .as_ref()
                        .map(|message| message.as_slice()),
                    Some(b"access not allowed".as_slice())
                );
            });
            assert!(!acl.join(&mut Client::empty()));
        }
    }
}
