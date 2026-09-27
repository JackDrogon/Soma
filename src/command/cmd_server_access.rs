pub use crate::app::server_client::client;
use crate::platform::libc_bindings::{free, getgrnam, getpwnam, getuid};
use std::ptr;

use crate::app::server_acl::{
    server_acl_allow, server_acl_allow_write, server_acl_deny, server_acl_deny_write, server_acl_display,
    server_acl_find,
};
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_has, args_string};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::format::format_single;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::{group, id_t, passwd};
pub const SERVER_ACL_IS_GROUP: i32 = 0x2 as i32;
pub static cmd_server_access_entry: cmd_entry = cmd_entry {
    name: c"server-access",
    alias: None,
    args: args_parse {
        template: c"adglrw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-adglrw] [-t target-pane] [user|group]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::CLIENT_CAN_FAIL,
    exec: cmd_server_access_exec,
};
unsafe fn cmd_server_access_deny(
    mut item: *mut cmdq_item,
    mut id: id_t,
    mut flags: i32,
    mut r#type: *const ::core::ffi::c_char,
    mut name: *const ::core::ffi::c_char,
) -> CmdResult {
    if server_acl_find(id, flags) == 0 {
        cmdq_error_fmt(item, |message| {
            message.c_str(r#type);
            message.bytes(b" ");
            message.c_str(name);
            message.bytes(b" not found");
        });
        return Err(CmdError);
    }
    server_acl_deny(id, flags);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_server_access_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut c: *mut client = cmdq_get_target_client(item);
    let mut arg: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut r#type: *const ::core::ffi::c_char = ptr::null();
    let mut pw: *mut passwd = ptr::null_mut();
    let mut gr: *mut group = ptr::null_mut();
    let mut id: id_t = 0;
    let mut flags: i32 = 0 as i32;
    if args_has(args, 'l' as u8) != 0 {
        server_acl_display(item);
        return Ok(CmdFlow::Normal);
    }
    if args_count(args) == 0 as u32 {
        cmdq_error_fmt(item, |message| message.bytes(b"missing user or group argument"));
        return Err(CmdError);
    }
    arg = format_single(
        io.core_handle(),
        item,
        args_string(args, 0 as u32),
        c,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    );
    if args_has(args, 'g' as u8) != 0 {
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
        return Err(CmdError);
    }
    free(arg as *mut ::core::ffi::c_void);
    if !flags & SERVER_ACL_IS_GROUP != 0 && (id == 0 as id_t || id == getuid()) {
        cmdq_error_fmt(item, |message| {
            message.c_str(name);
            message.bytes(b" owns the server, can't change access");
        });
        return Err(CmdError);
    }
    if args_has(args, b'a') != 0 && args_has(args, b'd') != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"-a and -d cannot be used together"));
        return Err(CmdError);
    }
    if args_has(args, 'w' as u8) != 0 && args_has(args, 'r' as u8) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"-r and -w cannot be used together"));
        return Err(CmdError);
    }
    if args_has(args, b'd') != 0 {
        return cmd_server_access_deny(item, id, flags, r#type, name);
    }
    if args_has(args, b'a') != 0 {
        if server_acl_find(id, flags) != 0 {
            cmdq_error_fmt(item, |message| {
                message.c_str(r#type);
                message.bytes(b" ");
                message.c_str(name);
                message.bytes(b" is already added");
            });
            return Err(CmdError);
        }
        server_acl_allow(id, flags);
    } else if args_has(args, 'r' as u8) != 0 || args_has(args, 'w' as u8) != 0 {
        if server_acl_find(id, flags) == 0 {
            server_acl_allow(id, flags);
        }
    }
    if args_has(args, 'w' as u8) != 0 {
        if server_acl_find(id, flags) == 0 {
            cmdq_error_fmt(item, |message| {
                message.c_str(r#type);
                message.bytes(b" ");
                message.c_str(name);
                message.bytes(b" not found");
            });
            return Err(CmdError);
        }
        server_acl_allow_write(id, flags);
        return Ok(CmdFlow::Normal);
    }
    if args_has(args, 'r' as u8) != 0 {
        if server_acl_find(id, flags) == 0 {
            cmdq_error_fmt(item, |message| {
                message.c_str(r#type);
                message.bytes(b" ");
                message.c_str(name);
                message.bytes(b" not found");
            });
            return Err(CmdError);
        }
        server_acl_deny_write(id, flags);
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Normal)
}
