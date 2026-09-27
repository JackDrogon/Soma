pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_prepare;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd::{cmd_list, cmd_list_free};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_append, cmdq_get_command, cmdq_get_state, cmdq_get_target_client};
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_prompt;
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
use crate::ui::status::{status_prompt_set, status_prompt_update};
use std::ptr;

pub use crate::command::arguments::args_command_state;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::arguments::{args_make_commands, args_make_commands_free, args_make_commands_get_command};
use crate::command::cmd::{cmd_append_argv, cmd_copy_argv, cmd_free_argv, cmd_get_args};
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_error, cmdq_get_target, cmdq_insert_after,
};
use crate::mux::window::{window_pane_has_prompt, window_pane_update_prompt};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, strsep};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmemdup, xreallocarray, xstrdup};
use crate::ui::prompt::prompt_type_0;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_command_prompt_cdata {
    pub item: *mut cmdq_item,
    pub state: *mut args_command_state,
    pub flags: i32,
    pub prompt_type: prompt_type,
    target: crate::command::cmd_find::cmd_find_state,
    pub prompts: *mut cmd_command_prompt_prompt,
    pub count: u32,
    pub current: u32,
    pub argc: i32,
    pub argv: *mut *mut ::core::ffi::c_char,
}

impl cmd_command_prompt_cdata {
    fn pane(&self) -> *mut window_pane {
        self.target
            .pane()
    }

    fn set_pane(&mut self, pane: Option<&window_pane>) {
        self.target
            .set_pane(pane);
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_command_prompt_prompt {
    pub input: *mut ::core::ffi::c_char,
    pub prompt: *mut ::core::ffi::c_char,
}
use crate::command::cmd::CmdEntryFlags;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;
pub const PROMPT_NUMERIC: i32 = 0x2 as i32;
pub const PROMPT_INCREMENTAL: i32 = 0x4 as i32;
pub const PROMPT_KEY: i32 = 0x10 as i32;
pub const PROMPT_BSPACE_EXIT: i32 = 0x80 as i32;
pub const PROMPT_NOFREEZE: i32 = 0x100 as i32;
pub const PROMPT_ISPANE: i32 = 0x400 as i32;
pub static cmd_command_prompt_entry: cmd_entry = cmd_entry {
    name: c"command-prompt",
    alias: None,
    args: args_parse {
        template: c"1CbeFiklI:NPp:t:T:",
        lower: 0,
        upper: 1,
        cb: Some(cmd_command_prompt_args_parse),
    },
    usage: c"[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_command_prompt_exec,
};

fn cmd_command_prompt_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_command_prompt_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(command_ptr);
    let arguments = &*args;
    let mut tc: *mut client = cmdq_get_target_client(item);
    let target = cmdq_get_target(item);
    let mut input: *const ::core::ffi::c_char = ptr::null();
    let mut cdata: *mut cmd_command_prompt_cdata = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prompts: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next_prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut inputs: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next_input: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut wp: *mut window_pane = target.pane();
    let mut wait: i32 = (arguments.flag_count(b'b') == 0) as i32;
    let mut space: i32 = 1 as i32;
    let pane = arguments.flag_count(b'P') as i32;
    if pane != 0 {
        if wp.is_null() || window_pane_has_prompt(wp) != 0 {
            return Ok(CmdFlow::Normal);
        }
    } else if !(*tc)
        .prompt
        .is_null()
    {
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'i') != 0 {
        wait = 0 as i32;
    }
    cdata = xcalloc(1 as usize, size_of::<cmd_command_prompt_cdata>()) as *mut cmd_command_prompt_cdata;
    if wait != 0 {
        (*cdata).item = item;
    }
    if pane != 0 {
        (*cdata).set_pane(wp.as_ref());
    }
    (*cdata).state = args_make_commands_prepare(
        io.core_handle(),
        command_ptr,
        item,
        0 as u32,
        b"%1\0".as_ptr() as *const ::core::ffi::c_char,
        wait,
        arguments.flag_count(b'F') as i32,
    );
    if let Some(prompt_argument) = arguments.get(b'p') {
        prompts = xmemdup(
            prompt_argument
                .as_ptr()
                .cast(),
            prompt_argument.len(),
        );
    } else if arguments.count() != 0 {
        tmp = args_make_commands_get_command((*cdata).state);
        xasprintf(&raw mut prompts, b"(%s)\0".as_ptr() as *const ::core::ffi::c_char, tmp);
        free(tmp as *mut ::core::ffi::c_void);
    } else {
        prompts = xstrdup(b":\0".as_ptr() as *const ::core::ffi::c_char);
        space = 0 as i32;
    }
    next_prompt = prompts;
    if let Some(input_argument) = arguments.get(b'I') {
        inputs = xmemdup(
            input_argument
                .as_ptr()
                .cast(),
            input_argument.len(),
        );
        next_input = inputs;
    } else {
        next_input = ptr::null_mut();
    }
    if arguments.flag_count(b'l') != 0 {
        (*cdata).prompts =
            xcalloc(1 as usize, size_of::<cmd_command_prompt_prompt>()) as *mut cmd_command_prompt_prompt;
        let prompt = &mut *(*cdata).prompts;
        prompt.prompt = prompts;
        prompt.input = inputs;
        (*cdata).count = 1 as u32;
    } else {
        loop {
            prompt = strsep(&raw mut next_prompt, b",\0".as_ptr() as *const ::core::ffi::c_char);
            if prompt.is_null() {
                break;
            }
            (*cdata).prompts = xreallocarray(
                (*cdata).prompts as *mut ::core::ffi::c_void,
                ((*cdata).count + 1) as usize,
                size_of::<cmd_command_prompt_prompt>(),
            ) as *mut cmd_command_prompt_prompt;
            if space == 0 {
                tmp = xstrdup(prompt);
            } else {
                xasprintf(&raw mut tmp, b"%s \0".as_ptr() as *const ::core::ffi::c_char, prompt);
            }
            let prompt = &mut *(*cdata)
                .prompts
                .offset((*cdata).count as isize);
            prompt.prompt = tmp;
            if !next_input.is_null() {
                input = strsep(&raw mut next_input, b",\0".as_ptr() as *const ::core::ffi::c_char);
                if input.is_null() {
                    input = b"\0".as_ptr() as *const ::core::ffi::c_char;
                }
            } else {
                input = b"\0".as_ptr() as *const ::core::ffi::c_char;
            }
            prompt.input = xstrdup(input);
            (*cdata).count += 1;
        }
        free(inputs as *mut ::core::ffi::c_void);
        free(prompts as *mut ::core::ffi::c_void);
    }
    if let Some(prompt_type_name) = arguments.get(b'T') {
        (*cdata).prompt_type =
            prompt_type_0(build_c_string_or_fatal(|output| output.bytes(prompt_type_name)).as_ptr());
        if (*cdata)
            .prompt_type
            .0
            == prompt_type::PROMPT_TYPE_INVALID.0
        {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown type: ");
                message.bytes(prompt_type_name);
            });
            cmd_command_prompt_free(cdata);
            return Err(CmdError);
        }
    } else {
        (*cdata).prompt_type = prompt_type::PROMPT_TYPE_COMMAND;
    }
    if arguments.flag_count(b'1') != 0 {
        (*cdata).flags |= PROMPT_SINGLE;
    } else if arguments.flag_count(b'N') != 0 {
        (*cdata).flags |= PROMPT_NUMERIC;
    } else if arguments.flag_count(b'i') != 0 {
        (*cdata).flags |= PROMPT_INCREMENTAL;
    } else if arguments.flag_count(b'k') != 0 {
        (*cdata).flags |= PROMPT_KEY;
    } else if arguments.flag_count(b'e') != 0 {
        (*cdata).flags |= PROMPT_BSPACE_EXIT;
    }
    if arguments.flag_count(b'C') != 0 {
        (*cdata).flags |= PROMPT_NOFREEZE;
    }
    if pane != 0 {
        (*cdata).flags |= PROMPT_ISPANE;
        let prompt = &*(*cdata).prompts;
        window_pane_set_prompt(
            wp,
            tc,
            target,
            prompt.prompt,
            prompt.input,
            Box::new(move |c, s, key| cmd_command_prompt_callback(c, cdata, s, key)),
            Some(Box::new(move || cmd_command_prompt_free(cdata))),
            (*cdata).flags,
            (*cdata).prompt_type,
        );
    } else {
        let prompt = &*(*cdata).prompts;
        status_prompt_set(
            tc,
            target,
            prompt.prompt,
            prompt.input,
            Box::new(move |c, s, key| cmd_command_prompt_callback(c, cdata, s, key)),
            Some(Box::new(move || cmd_command_prompt_free(cdata))),
            (*cdata).flags,
            (*cdata).prompt_type,
        );
    }
    if wait == 0 {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_command_prompt_callback(
    mut c: *mut client,
    cdata: *mut cmd_command_prompt_cdata,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    let mut cmdlist: *mut cmd_list = ptr::null_mut();
    let mut prompt: *mut cmd_command_prompt_prompt = ptr::null_mut();
    let mut argc: i32 = 0 as i32;
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    '_out: {
        if !(s.is_null() || key.0 == prompt_key_result::PROMPT_KEY_MOVE.0) {
            if key.0 == prompt_key_result::PROMPT_KEY_CLOSE.0 {
                if (*cdata).flags & PROMPT_INCREMENTAL != 0 {
                    break '_out;
                } else {
                    cmd_append_argv(&raw mut (*cdata).argc, &raw mut (*cdata).argv, s);
                    (*cdata).current += 1;
                    if (*cdata).current != (*cdata).count {
                        prompt = (*cdata)
                            .prompts
                            .offset((*cdata).current as isize);
                        let pane = (*cdata).pane();
                        if !pane.is_null() {
                            window_pane_update_prompt(pane, (*prompt).prompt, (*prompt).input);
                        } else {
                            status_prompt_update(c, (*prompt).prompt, (*prompt).input);
                        }
                        return prompt_result::PROMPT_CONTINUE;
                    }
                }
            }
            argc = (*cdata).argc;
            argv = cmd_copy_argv((*cdata).argc, (*cdata).argv);
            if key.0 != prompt_key_result::PROMPT_KEY_CLOSE.0 {
                cmd_append_argv(&raw mut argc, &raw mut argv, s);
            } else {
                cmd_free_argv((*cdata).argc, (*cdata).argv);
                (*cdata).argc = argc;
                (*cdata).argv = cmd_copy_argv(argc, argv);
            }
            cmdlist = args_make_commands((*cdata).state, argc, argv, &raw mut error);
            if cmdlist.is_null() {
                cmdq_append(c, cmdq_get_error(error));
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
            cmd_free_argv(argc, argv);
            if (*cdata).flags & PROMPT_INCREMENTAL != 0 {
                return prompt_result::PROMPT_CONTINUE;
            }
        }
    }
    if !item.is_null() {
        (*cdata).item = ptr::null_mut();
        cmdq_continue(item);
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe fn cmd_command_prompt_free(cdata: *mut cmd_command_prompt_cdata) {
    let mut i: u32 = 0;
    if !(*cdata)
        .item
        .is_null()
    {
        cmdq_continue((*cdata).item);
        (*cdata).item = ptr::null_mut();
    }
    i = 0 as u32;
    while i < (*cdata).count {
        let prompt = &*(*cdata)
            .prompts
            .offset(i as isize);
        free(
            prompt
                .prompt
                .cast(),
        );
        free(
            prompt
                .input
                .cast(),
        );
        i += 1;
    }
    free((*cdata).prompts as *mut ::core::ffi::c_void);
    cmd_free_argv((*cdata).argc, (*cdata).argv);
    args_make_commands_free((*cdata).state);
    free(cdata as *mut ::core::ffi::c_void);
}
