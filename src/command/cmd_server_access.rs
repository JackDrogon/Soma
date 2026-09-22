pub use crate::app::server_client::client;
use crate::platform::libc_bindings::{free, getgrnam, getpwnam, getuid};

use crate::app::server_acl::{
    server_acl_allow, server_acl_allow_write, server_acl_deny, server_acl_deny_write,
    server_acl_display, server_acl_find,
};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_count, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::format::format_single;
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{group, id_t, passwd, u_char, u_int};
pub const CMD_CLIENT_CANFAIL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const SERVER_ACL_IS_GROUP: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_server_access_entry: cmd_entry = cmd_entry {
    name: b"server-access\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"adglrw\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-adglrw] [-t target-pane] [user|group]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_CLIENT_CANFAIL,
    exec: Some(
        cmd_server_access_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_server_access_deny(
    mut item: *mut cmdq_item,
    mut id: id_t,
    mut flags: ::core::ffi::c_int,
    mut r#type: *const ::core::ffi::c_char,
    mut name: *const ::core::ffi::c_char,
) -> cmd_retval {
    if server_acl_find(id, flags) == 0 {
        cmdq_error_fmt(item, |message| {
            message.c_str(r#type);
            message.bytes(b" ");
            message.c_str(name);
            message.bytes(b" not found");
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    server_acl_deny(id, flags);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_server_access_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut c: *mut client = cmdq_get_target_client(item);
    let mut arg: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut r#type: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    let mut gr: *mut group = ::core::ptr::null_mut::<group>();
    let mut id: id_t = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if args_has(args, 'l' as u_char) != 0 {
        server_acl_display(item);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_count(args) == 0 as u_int {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"missing user or group argument")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    arg = format_single(
        io.core_handle(),
        item,
        args_string(args, 0 as u_int),
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    if args_has(args, 'g' as u_char) != 0 {
        r#type = b"group\0".as_ptr() as *const ::core::ffi::c_char;
        gr = getgrnam(arg);
        if !gr.is_null() {
            id = (*gr).gr_gid as id_t;
            name = (*gr).gr_name;
            flags |= SERVER_ACL_IS_GROUP;
        }
    } else {
        r#type = b"user\0".as_ptr() as *const ::core::ffi::c_char;
        pw = getpwnam(arg);
        if !pw.is_null() {
            id = (*pw).pw_uid as id_t;
            name = (*pw).pw_name;
        }
    }
    if name.is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"unknown ");
            message.c_str(r#type);
            message.bytes(b": ");
            message.c_str(arg);
        });
        free(arg as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    free(arg as *mut ::core::ffi::c_void);
    if !flags & SERVER_ACL_IS_GROUP != 0 && (id == 0 as id_t || id == getuid()) {
        cmdq_error_fmt(item, |message| {
            message.c_str(name);
            message.bytes(b" owns the server, can't change access");
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'a' as u_char) != 0 && args_has(args, 'd' as u_char) != 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"-a and -d cannot be used together")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'w' as u_char) != 0 && args_has(args, 'r' as u_char) != 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"-r and -w cannot be used together")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'd' as u_char) != 0 {
        return cmd_server_access_deny(item, id, flags, r#type, name);
    }
    if args_has(args, 'a' as u_char) != 0 {
        if server_acl_find(id, flags) != 0 {
            cmdq_error_fmt(item, |message| {
                message.c_str(r#type);
                message.bytes(b" ");
                message.c_str(name);
                message.bytes(b" is already added");
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_allow(id, flags);
    } else if args_has(args, 'r' as u_char) != 0 || args_has(args, 'w' as u_char) != 0 {
        if server_acl_find(id, flags) == 0 {
            server_acl_allow(id, flags);
        }
    }
    if args_has(args, 'w' as u_char) != 0 {
        if server_acl_find(id, flags) == 0 {
            cmdq_error_fmt(item, |message| {
                message.c_str(r#type);
                message.bytes(b" ");
                message.c_str(name);
                message.bytes(b" not found");
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_allow_write(id, flags);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'r' as u_char) != 0 {
        if server_acl_find(id, flags) == 0 {
            cmdq_error_fmt(item, |message| {
                message.c_str(r#type);
                message.bytes(b" ");
                message.c_str(name);
                message.bytes(b" not found");
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_deny_write(id, flags);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
