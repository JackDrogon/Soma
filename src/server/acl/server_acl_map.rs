use super::ServerAclPrincipal;
use rustix::process::{Gid, Uid};
use std::collections::BTreeMap;

/// Server-owned permission table replacing upstream `server_acl_entries`.
/// Missing principals are denied; stored `true` means read-only and `false` means writable.
#[derive(Debug, Clone, Default)]
pub(crate) struct ServerAclMap {
    entries: BTreeMap<ServerAclPrincipal, bool>,
}

impl ServerAclMap {
    /// Borrows the permission table in principal order.
    pub(crate) fn entries(&self) -> &BTreeMap<ServerAclPrincipal, bool> {
        &self.entries
    }

    /// Removes an explicit permission and returns its previous read-only bit.
    pub(crate) fn remove_entries(&mut self, principal: &ServerAclPrincipal) -> Option<bool> {
        self.entries
            .remove(principal)
    }

    /// Replaces the table with writable root and owner entries, deduplicating a root owner.
    /// Port of `server_acl_init()`; does not update already-connected clients.
    pub(super) fn init(&mut self, uid: Uid) {
        self.entries
            .clear();
        if !uid.is_root() {
            self.allow(ServerAclPrincipal::User(Uid::from_raw(0)));
        }
        self.allow(ServerAclPrincipal::User(uid));
    }

    /// Checks explicit user access before primary-group access, as in `server_acl_check()`.
    /// Returns the read-only bit, or `None` if neither supplied identity has an entry.
    pub(super) fn access(&self, uid: Uid, gid: Option<Gid>) -> Option<bool> {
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

    /// Inserts writable access without replacing an existing permission, as in `server_acl_allow()`.
    pub(super) fn allow(&mut self, principal: ServerAclPrincipal) {
        self.entries
            .entry(principal)
            .or_insert(false);
    }

    /// Changes an existing entry's permission without granting access to an absent principal.
    /// Ports the table mutation in `server_acl_allow_write()` and `server_acl_deny_write()`;
    /// returns false when no entry exists, leaving client propagation to the caller.
    pub(super) fn set_read_only(&mut self, principal: ServerAclPrincipal, read_only: bool) -> bool {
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
