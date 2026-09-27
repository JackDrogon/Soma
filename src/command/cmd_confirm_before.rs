pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_now;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_get_client, cmdq_get_command, cmdq_get_state, cmdq_get_target_client,
};
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
use crate::ui::status::status_prompt_set;
use std::ptr;

pub use crate::command::cmd::cmd_list;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_list_first, cmd_list_free};
use crate::command::cmd_queue::{cmdq_continue, cmdq_error_fmt, cmdq_get_target, cmdq_insert_after};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::xcalloc;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_confirm_before_data {
    pub item: *mut cmdq_item,
    pub cmdlist: *mut cmd_list,
    pub confirm_key: u8,
    pub default_yes: i32,
}
use crate::command::cmd::CmdEntryFlags;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const CLIENT_DEAD: i32 = 0x200 as i32;
pub static cmd_confirm_before_entry: cmd_entry = cmd_entry {
    name: c"confirm-before",
    alias: Some(c"confirm"),
    args: args_parse {
        template: c"bc:p:t:y",
        lower: 1,
        upper: 1,
        cb: Some(cmd_confirm_before_args_parse),
    },
    usage: c"[-by] [-c confirm-key] [-p prompt] [-t target-client] command",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_confirm_before_exec,
};
fn cmd_confirm_before_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_confirm_before_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args(command_ptr);
    let mut cdata: *mut cmd_confirm_before_data = ptr::null_mut();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let wait = (arguments.flag_count(b'b') == 0) as i32;
    cdata = xcalloc(1 as usize, size_of::<cmd_confirm_before_data>()) as *mut cmd_confirm_before_data;
    (*cdata).cmdlist = args_make_commands_now(io.core_handle(), command_ptr, item, 0 as u32, 1 as i32);
    if (*cdata)
        .cmdlist
        .is_null()
    {
        free(cdata as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    if wait != 0 {
        (*cdata).item = item;
    }
    (*cdata).default_yes = arguments.flag_count(b'y') as i32;
    if let Some(confirm_key) = arguments.get(b'c') {
        if confirm_key.len() == 1 && confirm_key[0] > 31 && confirm_key[0] < 127 {
            (*cdata).confirm_key = confirm_key[0];
        } else {
            cmdq_error_fmt(item, |message| message.bytes(b"invalid confirm key"));
            cmd_list_free((*cdata).cmdlist);
            free(cdata as *mut ::core::ffi::c_void);
            return Err(CmdError);
        }
    } else {
        (*cdata).confirm_key = 'y' as u8;
    }
    let new_prompt = if let Some(prompt) = arguments.get(b'p') {
        build_c_string_or_fatal(|output| {
            output.bytes(prompt);
            output.bytes(b" ");
        })
    } else {
        let command_name = (*cmd_get_entry(cmd_list_first((*cdata).cmdlist))).name;
        build_c_string_or_fatal(|output| {
            output.bytes(b"Confirm '");
            output.bytes(command_name.to_bytes());
            output.bytes(b"'? (");
            output.bytes(&[(*cdata).confirm_key]);
            output.bytes(b"/n) ");
        })
    };
    status_prompt_set(
        tc,
        cmdq_get_target(item),
        new_prompt.as_ptr(),
        ptr::null(),
        Box::new(move |c, s, key| cmd_confirm_before_callback(c, cdata, s, key)),
        Some(Box::new(move || cmd_confirm_before_free(cdata))),
        PROMPT_SINGLE,
        prompt_type::PROMPT_TYPE_COMMAND,
    );
    if wait == 0 {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_confirm_before_callback(
    mut c: *mut client,
    cdata: *mut cmd_confirm_before_data,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    let mut retcode: i32 = 1 as i32;
    if (*c).flags & CLIENT_DEAD as u64 == 0 {
        if !s.is_null() {
            if !(*s.offset(0isize) as i32 != (*cdata).confirm_key as i32
                && (*s.offset(0isize) as i32 != '\r' as i32 || (*cdata).default_yes == 0))
            {
                retcode = 0 as i32;
                if item.is_null() {
                    new_item = cmdq_get_command((*cdata).cmdlist, ptr::null_mut());
                    cmdq_append(c, new_item);
                } else {
                    new_item = cmdq_get_command((*cdata).cmdlist, cmdq_get_state(item));
                    cmdq_insert_after(item, new_item);
                }
            }
        }
    }
    if !item.is_null() {
        if !cmdq_get_client(item).is_null()
            && (*cmdq_get_client(item))
                .session
                .is_null()
        {
            (*cmdq_get_client(item)).retval = retcode;
        }
        cmdq_continue(item);
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe fn cmd_confirm_before_free(cdata: *mut cmd_confirm_before_data) {
    cmd_list_free((*cdata).cmdlist);
    free(cdata as *mut ::core::ffi::c_void);
}
