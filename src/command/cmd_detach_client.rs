use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_detach, server_client_exec, server_client_suspend};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_source, cmdq_get_target_client,
};
pub use crate::mux::session::session;
pub use crate::process::proc::msgtype;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{u_char, uint64_t};
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_READONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const CMD_TARGET_CLIENT_USAGE: [::core::ffi::c_char; 19] = unsafe {
    ::core::mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"[-t target-client]\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_detach_client_entry: cmd_entry = cmd_entry {
    name: b"detach-client\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"detach\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aE:s:t:P\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-aP] [-E shell-command] [-s target-session] [-t target-client]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_SESSION,
        flags: CMD_FIND_CANFAIL,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_READONLY | CMD_CLIENT_TFLAG,
    exec: Some(
        cmd_detach_client_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_suspend_client_entry: cmd_entry = cmd_entry {
    name: b"suspend-client\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"suspendc\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_TARGET_CLIENT_USAGE.as_ptr(),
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
    flags: CMD_CLIENT_TFLAG,
    exec: Some(
        cmd_detach_client_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_detach_client_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut msgtype_0: msgtype = msgtype(0);
    let mut cmd: *const ::core::ffi::c_char = args_get(args, 'E' as u_char);
    if cmd_get_entry(self_0) == &raw const cmd_suspend_client_entry {
        server_client_suspend(tc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if (*c).flags & CLIENT_READONLY as uint64_t != 0 {
        if args_has(args, 's' as u_char) != 0 || args_has(args, 'a' as u_char) != 0 || c != tc {
            cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if args_has(args, 'P' as u_char) != 0 {
        msgtype_0 = msgtype::MSG_DETACHKILL;
    } else {
        msgtype_0 = msgtype::MSG_DETACH;
    }
    if args_has(args, 's' as u_char) != 0 {
        s = (*source).s;
        if s.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if (*r#loop).session == s {
                if !cmd.is_null() {
                    server_client_exec(r#loop, cmd);
                } else {
                    server_client_detach(r#loop, msgtype_0);
                }
            }
            r#loop = (*r#loop).entry.tqe_next;
        }
        return cmd_retval::CMD_RETURN_STOP;
    }
    if args_has(args, 'a' as u_char) != 0 {
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if !(*r#loop).session.is_null() && r#loop != tc {
                if !cmd.is_null() {
                    server_client_exec(r#loop, cmd);
                } else {
                    server_client_detach(r#loop, msgtype_0);
                }
            }
            r#loop = (*r#loop).entry.tqe_next;
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if !cmd.is_null() {
        server_client_exec(tc, cmd);
    } else {
        server_client_detach(tc, msgtype_0);
    }
    return cmd_retval::CMD_RETURN_STOP;
}
