use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::cmdq_print_fmt;
pub use crate::process::proc::tmuxpeer;

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn proc_get_peer_uid(_: *mut tmuxpeer) -> uid_t;
    unsafe fn proc_get_peer_gid(_: *mut tmuxpeer) -> gid_t;
}
pub use crate::platform::libc_bindings::{__uid_t, gid_t, group, id_t, passwd, uid_t, uint64_t};
use crate::platform::libc_bindings::{getgrgid, getpwuid, getuid};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct server_acl_entry {
    pub id: id_t,
    pub flags: ::core::ffi::c_int,
}
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const SERVER_ACL_READONLY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SERVER_ACL_IS_GROUP: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ServerAclKey {
    is_group: bool,
    id: id_t,
}

fn server_acl_key(id: id_t, flags: ::core::ffi::c_int) -> ServerAclKey {
    ServerAclKey {
        is_group: flags & SERVER_ACL_IS_GROUP != 0,
        id,
    }
}

type ServerAclMap = BTreeMap<ServerAclKey, Arc<Mutex<server_acl_entry>>>;

static SERVER_ACL_ENTRIES: Mutex<ServerAclMap> = Mutex::new(BTreeMap::new());

fn server_acl_map() -> MutexGuard<'static, ServerAclMap> {
    SERVER_ACL_ENTRIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn server_acl_lock_entry(entry: &Mutex<server_acl_entry>) -> MutexGuard<'_, server_acl_entry> {
    entry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn server_acl_entry_find(
    id: id_t,
    flags: ::core::ffi::c_int,
) -> Option<Arc<Mutex<server_acl_entry>>> {
    server_acl_map().get(&server_acl_key(id, flags)).cloned()
}
unsafe fn server_acl_check(c: *mut client) -> Option<Arc<Mutex<server_acl_entry>>> {
    let uid = proc_get_peer_uid((*c).peer);
    if uid == -1 as ::core::ffi::c_int as uid_t {
        return None;
    }
    if let Some(entry) = server_acl_entry_find(uid, 0 as ::core::ffi::c_int) {
        return Some(entry);
    }
    let gid = proc_get_peer_gid((*c).peer);
    if gid == -1 as ::core::ffi::c_int as gid_t {
        return None;
    }
    server_acl_entry_find(gid, SERVER_ACL_IS_GROUP)
}
unsafe fn server_acl_update() {
    let mut c = server_clients.tqh_first;
    while !c.is_null() {
        match server_acl_check(c) {
            None => {
                (*c).exit_message =
                    xstrdup(b"access not allowed\0".as_ptr() as *const ::core::ffi::c_char);
                (*c).flags |= CLIENT_EXIT as uint64_t;
            }
            Some(entry) => {
                if server_acl_lock_entry(&entry).flags & SERVER_ACL_READONLY != 0 {
                    (*c).flags |= CLIENT_READONLY as uint64_t;
                } else {
                    (*c).flags &= !CLIENT_READONLY as uint64_t;
                }
            }
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_init() {
    if getuid() != 0 as __uid_t {
        server_acl_allow(0 as id_t, 0 as ::core::ffi::c_int);
    }
    server_acl_allow(getuid(), 0 as ::core::ffi::c_int);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_find(
    mut id: id_t,
    mut flags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    return server_acl_entry_find(id, flags).is_some() as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_display(mut item: *mut cmdq_item) {
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    let mut gr: *mut group = ::core::ptr::null_mut::<group>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut r#type: ::core::ffi::c_char = 0;
    let entries: Vec<Arc<Mutex<server_acl_entry>>> = server_acl_map().values().cloned().collect();
    for entry in entries {
        let r#loop = server_acl_lock_entry(&entry);
        's_14: {
            if !r#loop.flags & SERVER_ACL_IS_GROUP != 0 {
                if r#loop.id == 0 as id_t {
                    break 's_14;
                } else {
                    pw = getpwuid(r#loop.id);
                    if !pw.is_null() {
                        name = (*pw).pw_name;
                    } else {
                        name = b"unknown\0".as_ptr() as *const ::core::ffi::c_char;
                    }
                    r#type = 'U' as ::core::ffi::c_char;
                }
            } else {
                gr = getgrgid(r#loop.id);
                if !gr.is_null() {
                    name = (*gr).gr_name;
                } else {
                    name = b"unknown\0".as_ptr() as *const ::core::ffi::c_char;
                }
                r#type = 'G' as ::core::ffi::c_char;
            }
            let access = if r#loop.flags & SERVER_ACL_READONLY != 0 {
                b"R"
            } else {
                b"W"
            };
            cmdq_print_fmt(item, |message| {
                message.c_str(name);
                message.bytes(b" (");
                message.narrow_char(r#type as ::core::ffi::c_int);
                message.bytes(b",");
                message.bytes(access);
                message.bytes(b")");
            });
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_allow(mut id: id_t, mut flags: ::core::ffi::c_int) {
    let key = server_acl_key(id, flags);
    let _ = server_acl_map().entry(key).or_insert_with(|| {
        Arc::new(Mutex::new(server_acl_entry {
            id,
            flags: flags & SERVER_ACL_IS_GROUP,
        }))
    });
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_deny(mut id: id_t, mut flags: ::core::ffi::c_int) {
    if server_acl_map()
        .remove(&server_acl_key(id, flags))
        .is_some()
    {
        server_acl_update();
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_allow_write(mut id: id_t, mut flags: ::core::ffi::c_int) {
    let Some(entry) = server_acl_entry_find(id, flags) else {
        return;
    };
    server_acl_lock_entry(&entry).flags &= !SERVER_ACL_READONLY;
    server_acl_update();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_deny_write(mut id: id_t, mut flags: ::core::ffi::c_int) {
    let Some(entry) = server_acl_entry_find(id, flags) else {
        return;
    };
    server_acl_lock_entry(&entry).flags |= SERVER_ACL_READONLY;
    server_acl_update();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_acl_join(mut c: *mut client) -> ::core::ffi::c_int {
    let Some(entry) = server_acl_check(c) else {
        return 0 as ::core::ffi::c_int;
    };
    if server_acl_lock_entry(&entry).flags & SERVER_ACL_READONLY != 0 {
        (*c).flags |= CLIENT_READONLY as uint64_t;
    }
    return 1 as ::core::ffi::c_int;
}
