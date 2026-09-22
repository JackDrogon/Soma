use crate::app::tmux::global_environ;
use crate::command::arguments::{args, args_count, args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::environment::{self as environment, ENVIRON_HIDDEN, environ};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::{free, strchr};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_set_environment_entry: cmd_entry = cmd_entry {
    name: b"set-environment\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"setenv\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"Fhgrt:u\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-Fhgru] [-t target-session] variable [value]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_SESSION,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_set_environment_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_set_environment_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut tflag: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut retval: cmd_retval = cmd_retval::CMD_RETURN_NORMAL;
    if *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| message.bytes(b"empty variable name"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if !(strchr(name, '=' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        cmdq_error_fmt(item, |message| message.bytes(b"variable name contains ="));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_count(args) < 2 as u_int {
        value = ::core::ptr::null::<::core::ffi::c_char>();
    } else {
        value = args_string(args, 1 as u_int);
    }
    if !value.is_null() && args_has(args, 'F' as u_char) != 0 {
        expanded = format_single_from_target(io.core_handle(), item, value);
        value = expanded;
    }
    '_out: {
        if args_has(args, 'g' as u_char) != 0 {
            env = global_environ;
        } else if (*target).s.is_null() {
            tflag = args_get(args, 't' as u_char);
            if !tflag.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"no such session: ");
                    message.c_str(tflag);
                });
            } else {
                cmdq_error_fmt(item, |message| message.bytes(b"no current session"));
            }
            retval = cmd_retval::CMD_RETURN_ERROR;
            break '_out;
        } else {
            env = (*(*target).s).environ;
        }
        if args_has(args, 'u' as u_char) != 0 {
            if !value.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"can't specify a value with -u")
                });
                retval = cmd_retval::CMD_RETURN_ERROR;
            } else {
                environment::remove(env, name);
            }
        } else if args_has(args, 'r' as u_char) != 0 {
            if !value.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"can't specify a value with -r")
                });
                retval = cmd_retval::CMD_RETURN_ERROR;
            } else {
                environment::clear_value(env, name);
            }
        } else if value.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no value specified"));
            retval = cmd_retval::CMD_RETURN_ERROR;
        } else if args_has(args, 'h' as u_char) != 0 {
            environment::set_value(env, name, value, ENVIRON_HIDDEN);
        } else {
            environment::set_value(env, name, value, 0 as ::core::ffi::c_int);
        }
    }
    free(expanded as *mut ::core::ffi::c_void);
    return retval;
}
