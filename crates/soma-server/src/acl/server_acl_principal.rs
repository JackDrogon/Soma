use std::cmp::Ordering;

use bstr::BString;
use soma_platform::account;

/// User or primary-group identity in the server ACL, with users ordered before groups.
/// Represents the ID and `SERVER_ACL_IS_GROUP` flag of upstream `struct server_acl_entry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerAclPrincipal {
    /// Matches an individual connecting user by operating-system UID.
    User(u32),
    /// Matches a connecting user's primary group by operating-system GID.
    Group(u32),
}

impl ServerAclPrincipal {
    /// Preserves `server_acl_cmp()` ordering: principal kind first, then numeric ID.
    fn order_key(self) -> (bool, u32) {
        match self {
            Self::User(uid) => (false, uid),
            Self::Group(gid) => (true, gid),
        }
    }

    /// Resolves the raw NSS name for listing, using `unknown` for missing records or lookup errors.
    /// Port of the account-name selection in `server_acl_display()`; owns the returned bytes.
    pub(super) fn display_name(self) -> BString {
        let name = match self {
            Self::User(uid) => account::user_name(uid),
            Self::Group(gid) => account::group_name(gid),
        };
        match name {
            Some(name) => name,
            None => BString::from(b"unknown"),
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
