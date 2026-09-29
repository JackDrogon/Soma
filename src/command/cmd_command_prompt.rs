pub use crate::app::server_client::Client;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_prepare;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
pub use crate::mux::window::Pane;
use crate::mux::window::window_pane_set_prompt;
pub use crate::ui::prompt::{PromptKeyResult, PromptKind, PromptResult};
use std::{ptr, slice};

pub use crate::command::arguments::PreparedCommandState;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::arguments::{args_make_commands, args_make_commands_free, args_make_commands_get_command};
use crate::command::cmd::{cmd_append_argv, cmd_copy_argv, cmd_free_argv, cmd_get_args};
use crate::command::cmd_queue::cmdq_get_error;
use crate::mux::window::{window_pane_has_prompt, window_pane_update_prompt};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, strsep};
use crate::platform::xmalloc::{xcalloc, xmemdup, xreallocarray, xstrdup};
use crate::ui::prompt::prompt_type_0;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct CommandPromptState {
    pub core: Option<crate::app::core::CoreHandle>,
    pub item: Option<QueueItemId>,
    pub state: *mut PreparedCommandState,
    pub flags: i32,
    pub prompt_type: PromptKind,
    target: crate::command::cmd_find::FindState,
    pub prompts: *mut CommandPromptEntry,
    pub count: u32,
    pub current: u32,
    pub argc: i32,
    pub argv: *mut *mut ::core::ffi::c_char,
}

impl CommandPromptState {
    fn pane(&self) -> *mut Pane {
        self.target
            .pane()
    }

    fn set_pane(&mut self, pane: Option<&Pane>) {
        self.target
            .set_pane(pane);
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct CommandPromptEntry {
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
pub static cmd_command_prompt_entry: CommandEntry = CommandEntry {
    name: c"command-prompt",
    alias: None,
    args: ArgumentParseSpec {
        template: c"1CbeFiklI:NPp:t:T:",
        lower: 0,
        upper: 1,
        cb: Some(cmd_command_prompt_args_parse),
    },
    usage: c"[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_command_prompt_exec,
};

fn cmd_command_prompt_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> ArgumentParseKind {
    return ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_command_prompt_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    let args: *mut Args = cmd_get_args(command_ptr);
    let arguments = &*args;
    let mut tc: *mut Client = ctx.target_client();
    let target = ctx.target();
    let mut input: *const ::core::ffi::c_char = ptr::null();
    let mut cdata: *mut CommandPromptState = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prompts: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next_prompt: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut inputs: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next_input: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut wp: *mut Pane = target.pane();
    let mut wait: i32 = (arguments.flag_count(b'b') == 0) as i32;
    let mut space: i32 = 1 as i32;
    let pane = arguments.flag_count(b'P') as i32;
    if pane != 0 {
        if wp.is_null() || window_pane_has_prompt(wp) != 0 {
            return Ok(CmdFlow::Normal);
        }
    } else if (*tc)
        .prompt
        .is_some()
    {
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'i') != 0 {
        wait = 0 as i32;
    }
    cdata = xcalloc(1 as usize, size_of::<CommandPromptState>()) as *mut CommandPromptState;
    (*cdata).core = Some(ctx.core_handle());
    if wait != 0 {
        (*cdata).item = Some(ctx.item_id());
    }
    if pane != 0 {
        (*cdata).set_pane(wp.as_ref());
    }
    (*cdata).state = args_make_commands_prepare(
        ctx.core_handle(),
        command_ptr,
        ctx.item_id(),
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
        let formatted = build_c_string_or_fatal(|formatted| {
            formatted.bytes(b"(");
            formatted.c_str(tmp);
            formatted.bytes(b")");
        });
        prompts = xmemdup(
            formatted
                .as_ptr()
                .cast(),
            formatted
                .as_bytes()
                .len(),
        );
        free(tmp.cast());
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
    }
    if arguments.flag_count(b'l') != 0 {
        (*cdata).prompts = xcalloc(1 as usize, size_of::<CommandPromptEntry>()) as *mut CommandPromptEntry;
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
                size_of::<CommandPromptEntry>(),
            ) as *mut CommandPromptEntry;
            if space == 0 {
                tmp = xstrdup(prompt);
            } else {
                let formatted = build_c_string_or_fatal(|formatted| {
                    formatted.c_str(prompt);
                    formatted.bytes(b" ");
                });
                tmp = xmemdup(
                    formatted
                        .as_ptr()
                        .cast(),
                    formatted
                        .as_bytes()
                        .len(),
                );
            }
            let prompt = &mut *(*cdata)
                .prompts
                .offset((*cdata).count as isize);
            prompt.prompt = tmp;
            input = if next_input.is_null() {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                strsep(&raw mut next_input, b",\0".as_ptr() as *const ::core::ffi::c_char)
            };
            if input.is_null() {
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
            == PromptKind::PROMPT_TYPE_INVALID.0
        {
            ctx.error_fmt(|message| {
                message.bytes(b"unknown type: ");
                message.bytes(prompt_type_name);
            });
            cmd_command_prompt_free(cdata);
            return Err(CmdError);
        }
    } else {
        (*cdata).prompt_type = PromptKind::PROMPT_TYPE_COMMAND;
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
        let client_key = (*tc)
            .model_key
            .expect("target client missing model key");
        ctx.core()
            .set_status_prompt(
                client_key,
                target,
                prompt.prompt,
                prompt.input,
                Box::new(move |c, s, key| cmd_command_prompt_callback(c, cdata, s, key)),
                Some(Box::new(move || cmd_command_prompt_free(cdata))),
                (*cdata).flags,
                (*cdata).prompt_type,
            );
    }
    Ok(if wait == 0 { CmdFlow::Normal } else { CmdFlow::Wait })
}
unsafe fn cmd_command_prompt_callback(
    mut c: *mut Client,
    cdata: *mut CommandPromptState,
    mut s: *const ::core::ffi::c_char,
    mut key: PromptKeyResult,
) -> PromptResult {
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    let item = (*cdata).item;
    let core = (*cdata)
        .core
        .expect("command prompt has no core")
        .state();
    let mut prompt: *mut CommandPromptEntry = ptr::null_mut();
    let mut argc: i32 = 0 as i32;
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    '_out: {
        if !(s.is_null() || key.0 == PromptKeyResult::PROMPT_KEY_MOVE.0) {
            if key.0 == PromptKeyResult::PROMPT_KEY_CLOSE.0 {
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
                            let client_key = (*c)
                                .model_key
                                .expect("command prompt client missing model key");
                            core.update_status_prompt(client_key, (*prompt).prompt, (*prompt).input);
                        }
                        return PromptResult::PROMPT_CONTINUE;
                    }
                }
            }
            argc = (*cdata).argc;
            argv = cmd_copy_argv((*cdata).argc, (*cdata).argv);
            if key.0 != PromptKeyResult::PROMPT_KEY_CLOSE.0 {
                cmd_append_argv(&raw mut argc, &raw mut argv, s);
            } else {
                cmd_free_argv((*cdata).argc, (*cdata).argv);
                (*cdata).argc = argc;
                (*cdata).argv = cmd_copy_argv(argc, argv);
            }
            match args_make_commands((*cdata).state, argc, argv, &raw mut error) {
                None => {
                    core.append(c, cmdq_get_error(error));
                    free(error as *mut ::core::ffi::c_void);
                }
                Some(cmdlist) if item.is_none() => {
                    core.append(c, cmdq_get_command(cmdlist, None));
                }
                Some(cmdlist) => {
                    let item = item.expect("waiting command prompt has an item");
                    let command = cmdq_get_command(
                        cmdlist,
                        Some(
                            core.queue_item(item)
                                .state(),
                        ),
                    );
                    core.insert_after(item, command);
                }
            }
            cmd_free_argv(argc, argv);
            if (*cdata).flags & PROMPT_INCREMENTAL != 0 {
                return PromptResult::PROMPT_CONTINUE;
            }
        }
    }
    if let Some(item) = item {
        (*cdata).item = None;
        core.continue_item(item);
    }
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn cmd_command_prompt_free(cdata: *mut CommandPromptState) {
    if let Some(item) = (*cdata)
        .item
        .take()
    {
        let core = (*cdata)
            .core
            .expect("command prompt has no core");
        core.state()
            .continue_item(item);
    }
    // SAFETY: prompts is the calloc'd array of `count` entries owned by cdata.
    let prompts = slice::from_raw_parts((*cdata).prompts, (*cdata).count as usize);
    for prompt in prompts {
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
    }
    free((*cdata).prompts as *mut ::core::ffi::c_void);
    cmd_free_argv((*cdata).argc, (*cdata).argv);
    args_make_commands_free((*cdata).state);
    free(cdata as *mut ::core::ffi::c_void);
}
