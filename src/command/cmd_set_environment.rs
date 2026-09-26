use crate::app::tmux::global_environ;
use crate::command::arguments::{Args, args_count, args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::environment::{self as environment, Environment};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::{free, strchr};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::{u_char, u_int};
pub static cmd_set_environment_entry: cmd_entry = cmd_entry {
    name: c"set-environment",
    alias: Some(c"setenv"),
    args: args_parse {
        template: c"Fhgrt:u",
        lower: 1,
        upper: 2,
        cb: None,
    },
    usage: c"[-Fhgru] [-t target-session] variable [value]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_set_environment_exec),
};
unsafe extern "C" fn cmd_set_environment_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut env: *mut Environment = ::core::ptr::null_mut::<Environment>();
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
        } else if (*target)
            .s
            .is_null()
        {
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
                cmdq_error_fmt(item, |message| message.bytes(b"can't specify a value with -u"));
                retval = cmd_retval::CMD_RETURN_ERROR;
            } else {
                environment::remove(env, name);
            }
        } else if args_has(args, 'r' as u_char) != 0 {
            if !value.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"can't specify a value with -r"));
                retval = cmd_retval::CMD_RETURN_ERROR;
            } else {
                environment::clear_value(env, name);
            }
        } else if value.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"no value specified"));
            retval = cmd_retval::CMD_RETURN_ERROR;
        } else if args_has(args, 'h' as u_char) != 0 {
            environment::set_value(env, name, value, true);
        } else {
            environment::set_value(env, name, value, false);
        }
    }
    free(expanded as *mut ::core::ffi::c_void);
    return retval;
}
