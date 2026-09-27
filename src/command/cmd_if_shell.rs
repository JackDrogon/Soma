pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::command::arguments::Args;
use crate::command::arguments::{args_make_commands, args_make_commands_free};
use crate::command::arguments::{args_make_commands_now, args_make_commands_prepare};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_continue, cmdq_error_fmt, cmdq_get_client, cmdq_get_command, cmdq_get_state,
    cmdq_get_target, cmdq_get_target_client, cmdq_insert_after,
};
use crate::format::format_single_from_target_bytes;
pub use crate::mux::session::session;
use crate::ui::status::status_message_set;
use std::ptr;

pub use crate::process::job::job;
use crate::process::job::{JobCallbacks, job_get_status, job_run};

pub use crate::command::arguments::args_command_state;
pub use crate::command::cmd::cmd_list;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
use crate::command::cmd::cmd_list_free;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, toupper};
use crate::platform::xmalloc::xcalloc;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_if_shell_data {
    pub cmd_if: *mut args_command_state,
    pub cmd_else: *mut args_command_state,
    pub client: *mut client,
    pub item: *mut cmdq_item,
}
use crate::command::cmd::CmdEntryFlags;
pub static cmd_if_shell_entry: cmd_entry = cmd_entry {
    name: c"if-shell",
    alias: Some(c"if"),
    args: args_parse {
        template: c"bFt:",
        lower: 2,
        upper: 3,
        cb: Some(cmd_if_shell_args_parse),
    },
    usage: c"[-bF] [-t target-pane] shell-command command [command]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_if_shell_exec,
};
fn cmd_if_shell_args_parse(
    _args: *mut Args,
    mut idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if idx == 1 as u32 || idx == 2 as u32 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe fn cmd_if_shell_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args(command_ptr);
    let target = cmdq_get_target(item);
    let mut cdata: *mut cmd_if_shell_data = ptr::null_mut();
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = target.session();
    let mut cmdlist: *mut cmd_list = ptr::null_mut();
    let count = arguments.count();
    let wait = (arguments.flag_count(b'b') == 0) as i32;
    let shell_format = arguments
        .string(0)
        .expect("if-shell requires a shell command");
    let shell_command = format_single_from_target_bytes(io.core_handle(), item, shell_format);
    if arguments.flag_count(b'F') != 0 {
        if !shell_command.is_empty() && shell_command[0] != b'0' {
            cmdlist = args_make_commands_now(io.core_handle(), command_ptr, item, 1, 0);
        } else if count == 3 {
            cmdlist = args_make_commands_now(io.core_handle(), command_ptr, item, 2, 0);
        } else {
            return Ok(CmdFlow::Normal);
        }
        if cmdlist.is_null() {
            return Err(CmdError);
        }
        new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
        cmdq_insert_after(item, new_item);
        cmd_list_free(cmdlist);
        return Ok(CmdFlow::Normal);
    }
    cdata = xcalloc(1 as usize, size_of::<cmd_if_shell_data>()) as *mut cmd_if_shell_data;
    (*cdata).cmd_if =
        args_make_commands_prepare(io.core_handle(), command_ptr, item, 1 as u32, ptr::null(), wait, 0 as i32);
    if count == 3 {
        (*cdata).cmd_else = args_make_commands_prepare(
            io.core_handle(),
            command_ptr,
            item,
            2 as u32,
            ptr::null(),
            wait,
            0 as i32,
        );
    }
    if wait != 0 {
        (*cdata).client = cmdq_get_client(item);
        (*cdata).item = item;
    } else {
        (*cdata).client = tc;
    }
    if !(*cdata)
        .client
        .is_null()
    {
        let client = &mut *(*cdata).client;
        client.references += 1;
    }
    if job_run(
        io,
        build_c_string_or_fatal(|value| value.bytes(&shell_command)).as_ptr(),
        0 as i32,
        ptr::null_mut(),
        ptr::null_mut(),
        s,
        server_client_get_cwd(cmdq_get_client(item), s),
        JobCallbacks {
            complete: Some(Box::new(move |job, io| cmd_if_shell_callback(job, cdata, io))),
            on_release: Some(Box::new(move || cmd_if_shell_free(cdata))),
            ..JobCallbacks::default()
        },
        0 as i32,
        -1 as i32,
        -1 as i32,
    )
    .is_null()
    {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"failed to run command: ");
            message.bytes(&shell_command);
        });
        cmd_if_shell_free(cdata);
        return Err(CmdError);
    }
    if wait == 0 {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_if_shell_callback(
    mut job: *mut job,
    cdata: *mut cmd_if_shell_data,
    _io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut c: *mut client = (*cdata).client;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    let mut state: *mut args_command_state = ptr::null_mut();
    let mut cmdlist: *mut cmd_list = ptr::null_mut();
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut status: i32 = 0;
    status = job_get_status(job);
    if !(status & 0x7f as i32 == 0 as i32) || (status & 0xff00 as i32) >> 8 as i32 != 0 as i32 {
        state = (*cdata).cmd_else;
    } else {
        state = (*cdata).cmd_if;
    }
    if !state.is_null() {
        cmdlist = args_make_commands(state, 0 as i32, ptr::null_mut(), &raw mut error);
        if cmdlist.is_null() {
            if (*cdata)
                .item
                .is_null()
            {
                *error = toupper(*error as u8 as i32) as ::core::ffi::c_char;
                status_message_set(c, -1 as i32, 1 as i32, 0 as i32, 0 as i32, |message| message.c_str(error));
            } else {
                cmdq_error_fmt((*cdata).item, |message| message.c_str(error));
            }
            free(error as *mut ::core::ffi::c_void);
        } else if item.is_null() {
            new_item = cmdq_get_command(cmdlist, ptr::null_mut());
            cmdq_append(c, new_item);
            cmd_list_free(cmdlist);
        } else {
            new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
            cmdq_insert_after(item, new_item);
            cmd_list_free(cmdlist);
        }
    }
    if !(*cdata)
        .item
        .is_null()
    {
        cmdq_continue((*cdata).item);
    }
}
unsafe fn cmd_if_shell_free(cdata: *mut cmd_if_shell_data) {
    if !(*cdata)
        .client
        .is_null()
    {
        server_client_unref((*cdata).client);
    }
    if !(*cdata)
        .cmd_else
        .is_null()
    {
        args_make_commands_free((*cdata).cmd_else);
    }
    args_make_commands_free((*cdata).cmd_if);
    free(cdata as *mut ::core::ffi::c_void);
}
