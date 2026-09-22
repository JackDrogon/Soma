use crate::app::tmux::global_environ;
use crate::command::arguments::{args, args_get, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_print_fmt};
use crate::environment::{self as environment, EnvironmentEntryView, EnvironmentValue, environ};
use crate::platform::libc_bindings::{free, strlen};
use crate::platform::xmalloc::xmalloc;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_show_environment_entry: cmd_entry = cmd_entry {
    name: b"show-environment\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showenv\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"hgst:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-hgs] [-t target-session] [variable]\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_show_environment_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe fn cmd_show_environment_escape(
    mut value: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut c: ::core::ffi::c_char = 0;
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ret: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    ret = xmalloc(
        strlen(value)
            .wrapping_mul(2 as size_t)
            .wrapping_add(1 as size_t),
    ) as *mut ::core::ffi::c_char;
    out = ret;
    loop {
        let c2rust_fresh0 = value;
        value = value.offset(1);
        c = *c2rust_fresh0;
        if c as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            break;
        }
        if c as ::core::ffi::c_int == '$' as ::core::ffi::c_int
            || c as ::core::ffi::c_int == '`' as ::core::ffi::c_int
            || c as ::core::ffi::c_int == '"' as ::core::ffi::c_int
            || c as ::core::ffi::c_int == '\\' as ::core::ffi::c_int
        {
            let c2rust_fresh1 = out;
            out = out.offset(1);
            *c2rust_fresh1 = '\\' as ::core::ffi::c_char;
        }
        let c2rust_fresh2 = out;
        out = out.offset(1);
        *c2rust_fresh2 = c;
    }
    *out = '\0' as ::core::ffi::c_char;
    return ret;
}
unsafe fn cmd_show_environment_print(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    envent: EnvironmentEntryView,
) {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut escaped: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (args_has(args, 'h' as u_char) != 0) != envent.is_hidden() {
        return;
    }
    match (args_has(args, 's' as u_char) != 0, envent.value()) {
        (false, EnvironmentValue::Value(value)) => {
            cmdq_print_fmt(item, |message| {
                message.c_str(envent.name());
                message.bytes(b"=");
                message.c_str(value);
            });
        }
        (false, EnvironmentValue::Cleared) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(b"-");
                message.c_str(envent.name());
            });
        }
        (true, EnvironmentValue::Value(value)) => {
            escaped = cmd_show_environment_escape(value);
            cmdq_print_fmt(item, |message| {
                message.c_str(envent.name());
                message.bytes(b"=\"");
                message.c_str(escaped);
                message.bytes(b"\"; export ");
                message.c_str(envent.name());
                message.bytes(b";");
            });
            free(escaped as *mut ::core::ffi::c_void);
        }
        (true, EnvironmentValue::Cleared) => {
            cmdq_print_fmt(item, |message| {
                message.bytes(b"unset ");
                message.c_str(envent.name());
                message.bytes(b";");
            });
        }
    }
}
unsafe extern "C" fn cmd_show_environment_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut tflag: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    tflag = args_get(args, 't' as u_char);
    if !tflag.is_null() {
        if (*target).s.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no such session: ");
                message.c_str(tflag);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if args_has(args, 'g' as u_char) != 0 {
        env = global_environ;
    } else {
        if (*target).s.is_null() {
            tflag = args_get(args, 't' as u_char);
            if !tflag.is_null() {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"no such session: ");
                    message.c_str(tflag);
                });
            } else {
                cmdq_error_fmt(item, |message| message.bytes(b"no current session"));
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
        env = (*(*target).s).environ;
    }
    if !name.is_null() {
        let Some(envent) = environment::find_entry(env, name) else {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown variable: ");
                message.c_str(name);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        };
        cmd_show_environment_print(self_0, item, envent);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    environment::visit_entries(env, |envent| unsafe {
        cmd_show_environment_print(self_0, item, envent);
    });
    return cmd_retval::CMD_RETURN_NORMAL;
}
