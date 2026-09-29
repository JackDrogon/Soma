pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::command::arguments::Args;
use crate::command::arguments::{args_make_commands, args_make_commands_free};
use crate::command::arguments::{args_make_commands_now, args_make_commands_prepare};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
use crate::format::format_single_from_target;
pub use crate::mux::session::Session;
use crate::ui::status::status_message_set;
use std::ptr;

use crate::process::job::{JobCallbacks, job_run};
use crate::runtime::identity::JobId;

pub use crate::command::arguments::PreparedCommandState;
pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, toupper};
pub struct IfShellState {
    pub cmd_if: *mut PreparedCommandState,
    pub cmd_else: *mut PreparedCommandState,
    pub client: *mut Client,
    pub core: crate::app::core::CoreHandle,
    pub item: Option<QueueItemId>,
}
use crate::command::cmd::CmdEntryFlags;
pub static cmd_if_shell_entry: CommandEntry = CommandEntry {
    name: c"if-shell",
    alias: Some(c"if"),
    args: ArgumentParseSpec {
        template: c"bFt:",
        lower: 2,
        upper: 3,
        cb: Some(cmd_if_shell_args_parse),
    },
    usage: c"[-bF] [-t target-pane] shell-command command [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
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
) -> ArgumentParseKind {
    if idx == 1 as u32 || idx == 2 as u32 {
        return ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return ArgumentParseKind::ARGS_PARSE_STRING;
}
unsafe fn cmd_if_shell_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args(command_ptr);
    let target = ctx.target();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = target.session();
    let count = arguments.count();
    let wait = (arguments.flag_count(b'b') == 0) as i32;
    let shell_format = arguments
        .string(0)
        .expect("if-shell requires a shell command");
    let shell_command = format_single_from_target(ctx.core_handle(), ctx.item_id(), shell_format);
    if arguments.flag_count(b'F') != 0 {
        let cmdlist = if !shell_command.is_empty() && shell_command[0] != b'0' {
            args_make_commands_now(ctx.core_handle(), command_ptr, ctx.item_id(), 1, 0)
        } else if count == 3 {
            args_make_commands_now(ctx.core_handle(), command_ptr, ctx.item_id(), 2, 0)
        } else {
            return Ok(CmdFlow::Normal);
        };
        let Some(cmdlist) = cmdlist else {
            return Err(CmdError);
        };
        let new_item = cmdq_get_command(cmdlist, Some(ctx.clone_state()));
        ctx.core()
            .insert_after(ctx.item_id(), new_item);
        return Ok(CmdFlow::Normal);
    }
    let cmd_if = args_make_commands_prepare(
        ctx.core_handle(),
        command_ptr,
        ctx.item_id(),
        1 as u32,
        ptr::null(),
        wait,
        0 as i32,
    );
    let cmd_else = if count == 3 {
        args_make_commands_prepare(
            ctx.core_handle(),
            command_ptr,
            ctx.item_id(),
            2 as u32,
            ptr::null(),
            wait,
            0 as i32,
        )
    } else {
        ptr::null_mut()
    };
    let (client, item) = if wait != 0 {
        (ctx.client(), Some(ctx.item_id()))
    } else {
        (tc, None)
    };
    let cdata = Box::into_raw(Box::new(IfShellState {
        cmd_if,
        cmd_else,
        client,
        core: ctx.core_handle(),
        item,
    }));
    if !(*cdata)
        .client
        .is_null()
    {
        let client = &mut *(*cdata).client;
        crate::app::server_client::server_client_add_ref(client);
    }
    let shell_command_c = build_c_string_or_fatal(|value| value.bytes(&shell_command));
    let cwd = server_client_get_cwd(ctx.client(), s);
    let cwd_c = build_c_string_or_fatal(|value| value.bytes(&cwd));
    if job_run(
        ctx.io(),
        shell_command_c.as_ptr(),
        0 as i32,
        ptr::null_mut(),
        None,
        s,
        cwd_c.as_ptr(),
        JobCallbacks {
            complete: Some(Box::new(move |job, callback_io| cmd_if_shell_callback(job, cdata, callback_io))),
            on_release: Some(Box::new(move || cmd_if_shell_free(cdata))),
            ..JobCallbacks::default()
        },
        0 as i32,
        -1 as i32,
        -1 as i32,
    )
    .is_none()
    {
        ctx.error_fmt(|message| {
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
    job: JobId,
    cdata: *mut IfShellState,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut c: *mut Client = (*cdata).client;
    let item = (*cdata).item;
    let core = (*cdata)
        .core
        .state();
    let mut state: *mut PreparedCommandState = ptr::null_mut();
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut status: i32 = 0;
    status = io
        .jobs
        .status(job)
        .expect("a completing job is still registered");
    if !(status & 0x7f as i32 == 0 as i32) || (status & 0xff00 as i32) >> 8 as i32 != 0 as i32 {
        state = (*cdata).cmd_else;
    } else {
        state = (*cdata).cmd_if;
    }
    if !state.is_null() {
        match args_make_commands(state, 0, ptr::null_mut(), &raw mut error) {
            None => {
                if item.is_none() {
                    *error = toupper(*error as u8 as i32) as ::core::ffi::c_char;
                    status_message_set(c, -1, 1, 0, 0, |message| message.c_str(error));
                } else {
                    core.queue_item(item.expect("waiting if-shell has an item"))
                        .error_fmt(|message| message.c_str(error));
                }
                free(error as *mut ::core::ffi::c_void);
            }
            Some(cmdlist) if item.is_none() => {
                let new_item = cmdq_get_command(cmdlist, None);
                core.append(c, new_item);
            }
            Some(cmdlist) => {
                let item = item.expect("waiting if-shell has an item");
                let new_item = cmdq_get_command(
                    cmdlist,
                    Some(
                        core.queue_item(item)
                            .state(),
                    ),
                );
                core.insert_after(item, new_item);
            }
        }
    }
    if let Some(item) = item {
        core.continue_item(item);
    }
}
unsafe fn cmd_if_shell_free(cdata: *mut IfShellState) {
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
    drop(Box::from_raw(cdata));
}
