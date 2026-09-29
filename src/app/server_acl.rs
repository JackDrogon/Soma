use crate::app::core::CoreState;
use crate::app::server::{server_clients, server_proc};
pub use crate::app::server_client::Client;
use crate::app::server_client::ClientFlags;
use crate::app::tmux::c_bytes;
use crate::command::cmd_queue::QueueItemId;
use crate::platform::libc_bindings::{getgrgid, getpwuid};
use crate::process::proc::{proc_get_peer_gid, proc_get_peer_uid};
use bstr::BString;
use nix::unistd::{Gid, Uid};
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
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

pub(crate) type ServerAclMap = BTreeMap<ServerAclPrincipal, bool>;

fn with_acl_entries<R>(use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
    let core = crate::app::core::current_core();
    // SAFETY: the current role root owns the ACL map for this server thread.
    unsafe {
        core.state()
            .with_server_state(|state| state.with_acl_entries(use_entries))
    }
}

fn server_acl_entry_find(principal: ServerAclPrincipal) -> Option<bool> {
    with_acl_entries(|entries| {
        entries
            .get(&principal)
            .copied()
    })
}

fn server_acl_check(client: &Client) -> Option<bool> {
    let peer_id = client.peer_id()?;
    // SAFETY: the server process remains live while active clients are checked.
    let process = unsafe { &*server_proc() };
    let uid = proc_get_peer_uid(process, peer_id);
    if uid == u32::MAX {
        return None;
    }
    if let Some(entry) = server_acl_entry_find(ServerAclPrincipal::User(Uid::from_raw(uid))) {
        return Some(entry);
    }
    let gid = proc_get_peer_gid(process, peer_id);
    if gid == u32::MAX {
        return None;
    }
    server_acl_entry_find(ServerAclPrincipal::Group(Gid::from_raw(gid)))
}

fn server_acl_update() {
    // SAFETY: the current server root remains bound for this synchronous update.
    for client_pointer in unsafe { server_clients!(snapshot) } {
        // SAFETY: the client snapshot rechecks that each pointer is still active.
        let client = unsafe { &mut *client_pointer };
        match server_acl_check(client) {
            None => {
                client.exit_message = Some(BString::from(b"access not allowed"));
                client.flags |= ClientFlags::EXIT;
            }
            Some(true) => client.flags |= ClientFlags::READ_ONLY,
            Some(false) => client.flags &= !ClientFlags::READ_ONLY,
        }
    }
}
pub fn server_acl_init() {
    with_acl_entries(BTreeMap::clear);
    let uid = Uid::current();
    if !uid.is_root() {
        server_acl_allow(ServerAclPrincipal::User(Uid::from_raw(0)));
    }
    server_acl_allow(ServerAclPrincipal::User(uid));
}

pub fn server_acl_find(principal: ServerAclPrincipal) -> bool {
    server_acl_entry_find(principal).is_some()
}

unsafe fn server_acl_principal_name(principal: ServerAclPrincipal) -> BString {
    let name = match principal {
        ServerAclPrincipal::User(uid) => getpwuid(uid.as_raw())
            .as_ref()
            .map(|user| user.pw_name),
        ServerAclPrincipal::Group(gid) => getgrgid(gid.as_raw())
            .as_ref()
            .map(|group| group.gr_name),
    };
    match name {
        Some(name) => BString::from(c_bytes!(name)),
        None => BString::from(b"unknown"),
    }
}

impl CoreState {
    pub(crate) unsafe fn display_acl(&self, item: QueueItemId) {
        let entries = with_acl_entries(|entries| entries.clone());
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
            self.queue_item(item)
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
}

pub fn server_acl_allow(principal: ServerAclPrincipal) {
    with_acl_entries(|entries| {
        entries
            .entry(principal)
            .or_insert(false);
    });
}

pub fn server_acl_deny(principal: ServerAclPrincipal) {
    if with_acl_entries(|entries| {
        entries
            .remove(&principal)
            .is_some()
    }) {
        server_acl_update();
    }
}

fn server_acl_set_read_only(principal: ServerAclPrincipal, read_only: bool) {
    let found = with_acl_entries(|entries| {
        let Some(current) = entries.get_mut(&principal) else {
            return false;
        };
        *current = read_only;
        true
    });
    if found {
        server_acl_update();
    }
}

pub fn server_acl_allow_write(principal: ServerAclPrincipal) {
    server_acl_set_read_only(principal, false);
}
pub fn server_acl_deny_write(principal: ServerAclPrincipal) {
    server_acl_set_read_only(principal, true);
}

pub fn server_acl_join(client: &mut Client) -> bool {
    let Some(read_only) = server_acl_check(client) else {
        return false;
    };
    if read_only {
        client.flags |= ClientFlags::READ_ONLY;
    }
    true
}
