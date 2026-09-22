pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
pub use crate::command::arguments::args;
use crate::command::arguments::{
    args_count, args_has, args_make_commands, args_make_commands_free, args_string,
};
use crate::command::arguments::{args_make_commands_now, args_make_commands_prepare};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_get_command, cmdq_get_state,
    cmdq_get_target, cmdq_get_target_client, cmdq_insert_after,
};
use crate::format::format_single_from_target;
pub use crate::mux::session::session;
use crate::ui::status::status_message_set;

pub use crate::environment::environ;

pub use crate::command::cmd_queue::cmdq_state;

pub use crate::process::job::job;
use crate::process::job::{job_get_data, job_get_status, job_run};

pub use crate::command::arguments::args_command_state;
pub use crate::command::cmd::cmd_list;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
use crate::command::cmd::cmd_list_free;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};
use crate::platform::libc_bindings::{free, toupper};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
use crate::platform::xmalloc::xcalloc;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_if_shell_data {
    pub cmd_if: *mut args_command_state,
    pub cmd_else: *mut args_command_state,
    pub client: *mut client,
    pub item: *mut cmdq_item,
}
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_if_shell_entry: cmd_entry = cmd_entry {
    name: b"if-shell\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"if\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"bFt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 2 as ::core::ffi::c_int,
        upper: 3 as ::core::ffi::c_int,
        cb: Some(
            cmd_if_shell_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-bF] [-t target-pane] shell-command command [command]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_if_shell_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_if_shell_args_parse(
    _args: *mut args,
    mut idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if idx == 1 as u_int || idx == 2 as u_int {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe extern "C" fn cmd_if_shell_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut cdata: *mut cmd_if_shell_data = ::core::ptr::null_mut::<cmd_if_shell_data>();
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut shellcmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut count: u_int = args_count(args);
    let mut wait: ::core::ffi::c_int = (args_has(args, 'b' as u_char) == 0) as ::core::ffi::c_int;
    shellcmd = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    if args_has(args, 'F' as u_char) != 0 {
        if *shellcmd as ::core::ffi::c_int != '0' as ::core::ffi::c_int
            && *shellcmd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        {
            cmdlist = args_make_commands_now(
                io.core_handle(),
                self_0,
                item,
                1 as u_int,
                0 as ::core::ffi::c_int,
            );
        } else if count == 3 as u_int {
            cmdlist = args_make_commands_now(
                io.core_handle(),
                self_0,
                item,
                2 as u_int,
                0 as ::core::ffi::c_int,
            );
        } else {
            free(shellcmd as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        free(shellcmd as *mut ::core::ffi::c_void);
        if cmdlist.is_null() {
            return cmd_retval::CMD_RETURN_ERROR;
        }
        new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
        cmdq_insert_after(item, new_item);
        cmd_list_free(cmdlist);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cdata =
        xcalloc(1 as size_t, ::core::mem::size_of::<cmd_if_shell_data>()) as *mut cmd_if_shell_data;
    (*cdata).cmd_if = args_make_commands_prepare(
        io.core_handle(),
        self_0,
        item,
        1 as u_int,
        ::core::ptr::null::<::core::ffi::c_char>(),
        wait,
        0 as ::core::ffi::c_int,
    );
    if count == 3 as u_int {
        (*cdata).cmd_else = args_make_commands_prepare(
            io.core_handle(),
            self_0,
            item,
            2 as u_int,
            ::core::ptr::null::<::core::ffi::c_char>(),
            wait,
            0 as ::core::ffi::c_int,
        );
    }
    if wait != 0 {
        (*cdata).client = cmdq_get_client(item);
        (*cdata).item = item;
    } else {
        (*cdata).client = tc;
    }
    if !(*cdata).client.is_null() {
        (*(*cdata).client).references += 1;
    }
    if job_run(
        io,
        shellcmd,
        0 as ::core::ffi::c_int,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        ::core::ptr::null_mut::<environ>(),
        s,
        server_client_get_cwd(cmdq_get_client(item), s),
        None,
        Some(cmd_if_shell_callback),
        Some(cmd_if_shell_free as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()),
        cdata as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    )
    .is_null()
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"failed to run command: ");
            message.c_str(shellcmd);
        });
        free(shellcmd as *mut ::core::ffi::c_void);
        cmd_if_shell_free(cdata as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    free(shellcmd as *mut ::core::ffi::c_void);
    if wait == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe fn cmd_if_shell_callback(mut job: *mut job, _io: &mut crate::app::driver::IoContext<'_>) {
    let mut cdata: *mut cmd_if_shell_data = job_get_data(job) as *mut cmd_if_shell_data;
    let mut c: *mut client = (*cdata).client;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut state: *mut args_command_state = ::core::ptr::null_mut::<args_command_state>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut status: ::core::ffi::c_int = 0;
    status = job_get_status(job);
    if !(status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int)
        || (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int
            != 0 as ::core::ffi::c_int
    {
        state = (*cdata).cmd_else;
    } else {
        state = (*cdata).cmd_if;
    }
    if !state.is_null() {
        cmdlist = args_make_commands(
            state,
            0 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
            &raw mut error,
        );
        if cmdlist.is_null() {
            if (*cdata).item.is_null() {
                *error = toupper(*error as u_char as ::core::ffi::c_int) as ::core::ffi::c_char;
                status_message_set(
                    c,
                    -1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    |message| message.c_str(error),
                );
            } else {
                cmdq_error_fmt((*cdata).item, |message| message.c_str(error));
            }
            free(error as *mut ::core::ffi::c_void);
        } else if item.is_null() {
            new_item = cmdq_get_command(cmdlist, ::core::ptr::null_mut::<cmdq_state>());
            cmdq_append(c, new_item);
            cmd_list_free(cmdlist);
        } else {
            new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
            cmdq_insert_after(item, new_item);
            cmd_list_free(cmdlist);
        }
    }
    if !(*cdata).item.is_null() {
        cmdq_continue((*cdata).item);
    }
}
unsafe extern "C" fn cmd_if_shell_free(mut data: *mut ::core::ffi::c_void) {
    let mut cdata: *mut cmd_if_shell_data = data as *mut cmd_if_shell_data;
    if !(*cdata).client.is_null() {
        server_client_unref((*cdata).client);
    }
    if !(*cdata).cmd_else.is_null() {
        args_make_commands_free((*cdata).cmd_else);
    }
    args_make_commands_free((*cdata).cmd_if);
    free(cdata as *mut ::core::ffi::c_void);
}
