pub use crate::app::server_client::client;
pub use crate::command::arguments::args;
use crate::command::arguments::args_make_commands_prepare;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_list, cmd_list_free};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_get_command, cmdq_get_state, cmdq_get_target_client,
};
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_prompt;
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
use crate::ui::status::{status_prompt_set, status_prompt_update};

pub use crate::command::cmd_queue::cmdq_state;

pub use crate::command::arguments::args_command_state;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{args_count, args_get, args_has};
use crate::command::arguments::{
    args_make_commands, args_make_commands_free, args_make_commands_get_command,
};
use crate::command::cmd::{cmd_append_argv, cmd_copy_argv, cmd_free_argv, cmd_get_args};
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_error, cmdq_get_target, cmdq_insert_after,
};
use crate::mux::window::{window_pane_has_prompt, window_pane_update_prompt};
use crate::platform::libc_bindings::{free, strsep};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
use crate::platform::xmalloc::{xasprintf, xcalloc, xreallocarray, xstrdup};
use crate::ui::prompt::prompt_type_0;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_command_prompt_cdata {
    pub item: *mut cmdq_item,
    pub state: *mut args_command_state,
    pub flags: ::core::ffi::c_int,
    pub prompt_type: prompt_type,
    pub wp: *mut window_pane,
    pub prompts: *mut cmd_command_prompt_prompt,
    pub count: u_int,
    pub current: u_int,
    pub argc: ::core::ffi::c_int,
    pub argv: *mut *mut ::core::ffi::c_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_command_prompt_prompt {
    pub input: *mut ::core::ffi::c_char,
    pub prompt: *mut ::core::ffi::c_char,
}
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_NUMERIC: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const PROMPT_INCREMENTAL: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_KEY: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PROMPT_BSPACE_EXIT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PROMPT_NOFREEZE: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PROMPT_ISPANE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_command_prompt_entry: cmd_entry = cmd_entry {
    name: b"command-prompt\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"1CbeFiklI:NPp:t:T:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_command_prompt_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage:
        b"[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]\0"
            .as_ptr() as *const ::core::ffi::c_char,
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
        cmd_command_prompt_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_command_prompt_args_parse(
    _args: *mut args,
    _idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe extern "C" fn cmd_command_prompt_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut r#type: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut input: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cdata: *mut cmd_command_prompt_cdata =
        ::core::ptr::null_mut::<cmd_command_prompt_cdata>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prompts: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next_prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut inputs: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next_input: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut wp: *mut window_pane = (*target).wp;
    let mut count: u_int = args_count(args);
    let mut wait: ::core::ffi::c_int = (args_has(args, 'b' as u_char) == 0) as ::core::ffi::c_int;
    let mut space: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    let mut pane: ::core::ffi::c_int = args_has(args, 'P' as u_char);
    if pane != 0 {
        if wp.is_null() || window_pane_has_prompt(wp) != 0 {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else if !(*tc).prompt.is_null() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'i' as u_char) != 0 {
        wait = 0 as ::core::ffi::c_int;
    }
    cdata = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<cmd_command_prompt_cdata>(),
    ) as *mut cmd_command_prompt_cdata;
    if wait != 0 {
        (*cdata).item = item;
    }
    if pane != 0 {
        (*cdata).wp = wp;
    }
    (*cdata).state = args_make_commands_prepare(
        io.core_handle(),
        self_0,
        item,
        0 as u_int,
        b"%1\0".as_ptr() as *const ::core::ffi::c_char,
        wait,
        args_has(args, 'F' as u_char),
    );
    s = args_get(args, 'p' as u_char);
    if s.is_null() {
        if count != 0 as u_int {
            tmp = args_make_commands_get_command((*cdata).state);
            xasprintf(
                &raw mut prompts,
                b"(%s)\0".as_ptr() as *const ::core::ffi::c_char,
                tmp,
            );
            free(tmp as *mut ::core::ffi::c_void);
        } else {
            prompts = xstrdup(b":\0".as_ptr() as *const ::core::ffi::c_char);
            space = 0 as ::core::ffi::c_int;
        }
        next_prompt = prompts;
    } else {
        prompts = xstrdup(s);
        next_prompt = prompts;
    }
    s = args_get(args, 'I' as u_char);
    if !s.is_null() {
        inputs = xstrdup(s);
        next_input = inputs;
    } else {
        next_input = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if args_has(args, 'l' as u_char) != 0 {
        (*cdata).prompts = xcalloc(
            1 as size_t,
            ::core::mem::size_of::<cmd_command_prompt_prompt>(),
        ) as *mut cmd_command_prompt_prompt;
        (*(*cdata).prompts.offset(0isize)).prompt = prompts;
        (*(*cdata).prompts.offset(0isize)).input = inputs;
        (*cdata).count = 1 as u_int;
    } else {
        loop {
            prompt = strsep(
                &raw mut next_prompt,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
            );
            if prompt.is_null() {
                break;
            }
            (*cdata).prompts = xreallocarray(
                (*cdata).prompts as *mut ::core::ffi::c_void,
                (*cdata).count.wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<cmd_command_prompt_prompt>(),
            ) as *mut cmd_command_prompt_prompt;
            if space == 0 {
                tmp = xstrdup(prompt);
            } else {
                xasprintf(
                    &raw mut tmp,
                    b"%s \0".as_ptr() as *const ::core::ffi::c_char,
                    prompt,
                );
            }
            (*(*cdata).prompts.offset((*cdata).count as isize)).prompt = tmp;
            if !next_input.is_null() {
                input = strsep(
                    &raw mut next_input,
                    b",\0".as_ptr() as *const ::core::ffi::c_char,
                );
                if input.is_null() {
                    input = b"\0".as_ptr() as *const ::core::ffi::c_char;
                }
            } else {
                input = b"\0".as_ptr() as *const ::core::ffi::c_char;
            }
            (*(*cdata).prompts.offset((*cdata).count as isize)).input = xstrdup(input);
            (*cdata).count = (*cdata).count.wrapping_add(1);
        }
        free(inputs as *mut ::core::ffi::c_void);
        free(prompts as *mut ::core::ffi::c_void);
    }
    r#type = args_get(args, 'T' as u_char);
    if !r#type.is_null() {
        (*cdata).prompt_type = prompt_type_0(r#type);
        if (*cdata).prompt_type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"unknown type: ");
                message.c_str(r#type);
            });
            cmd_command_prompt_free(cdata as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        (*cdata).prompt_type = prompt_type::PROMPT_TYPE_COMMAND;
    }
    if args_has(args, '1' as u_char) != 0 {
        (*cdata).flags |= PROMPT_SINGLE;
    } else if args_has(args, 'N' as u_char) != 0 {
        (*cdata).flags |= PROMPT_NUMERIC;
    } else if args_has(args, 'i' as u_char) != 0 {
        (*cdata).flags |= PROMPT_INCREMENTAL;
    } else if args_has(args, 'k' as u_char) != 0 {
        (*cdata).flags |= PROMPT_KEY;
    } else if args_has(args, 'e' as u_char) != 0 {
        (*cdata).flags |= PROMPT_BSPACE_EXIT;
    }
    if args_has(args, 'C' as u_char) != 0 {
        (*cdata).flags |= PROMPT_NOFREEZE;
    }
    if pane != 0 {
        (*cdata).flags |= PROMPT_ISPANE;
        window_pane_set_prompt(
            wp,
            tc,
            target,
            (*(*cdata).prompts.offset(0isize)).prompt,
            (*(*cdata).prompts.offset(0isize)).input,
            Some(
                cmd_command_prompt_callback
                    as unsafe extern "C" fn(
                        *mut client,
                        *mut ::core::ffi::c_void,
                        *const ::core::ffi::c_char,
                        prompt_key_result,
                    ) -> prompt_result,
            ),
            Some(cmd_command_prompt_free as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()),
            cdata as *mut ::core::ffi::c_void,
            (*cdata).flags,
            (*cdata).prompt_type,
        );
    } else {
        status_prompt_set(
            tc,
            target,
            (*(*cdata).prompts.offset(0isize)).prompt,
            (*(*cdata).prompts.offset(0isize)).input,
            Some(
                cmd_command_prompt_callback
                    as unsafe extern "C" fn(
                        *mut client,
                        *mut ::core::ffi::c_void,
                        *const ::core::ffi::c_char,
                        prompt_key_result,
                    ) -> prompt_result,
            ),
            Some(cmd_command_prompt_free as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()),
            cdata as *mut ::core::ffi::c_void,
            (*cdata).flags,
            (*cdata).prompt_type,
        );
    }
    if wait == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_command_prompt_callback(
    mut c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    let mut cdata: *mut cmd_command_prompt_cdata = data as *mut cmd_command_prompt_cdata;
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut prompt: *mut cmd_command_prompt_prompt =
        ::core::ptr::null_mut::<cmd_command_prompt_prompt>();
    let mut argc: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    '_out: {
        if !(s.is_null() || key.0 == prompt_key_result::PROMPT_KEY_MOVE.0) {
            if key.0 == prompt_key_result::PROMPT_KEY_CLOSE.0 {
                if (*cdata).flags & PROMPT_INCREMENTAL != 0 {
                    break '_out;
                } else {
                    cmd_append_argv(&raw mut (*cdata).argc, &raw mut (*cdata).argv, s);
                    (*cdata).current = (*cdata).current.wrapping_add(1);
                    if (*cdata).current != (*cdata).count {
                        prompt = (*cdata).prompts.offset((*cdata).current as isize);
                        if !(*cdata).wp.is_null() {
                            window_pane_update_prompt(
                                (*cdata).wp,
                                (*prompt).prompt,
                                (*prompt).input,
                            );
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
                new_item = cmdq_get_command(cmdlist, ::core::ptr::null_mut::<cmdq_state>());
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
        (*cdata).item = ::core::ptr::null_mut::<cmdq_item>();
        cmdq_continue(item);
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn cmd_command_prompt_free(mut data: *mut ::core::ffi::c_void) {
    let mut cdata: *mut cmd_command_prompt_cdata = data as *mut cmd_command_prompt_cdata;
    let mut i: u_int = 0;
    if !(*cdata).item.is_null() {
        cmdq_continue((*cdata).item);
        (*cdata).item = ::core::ptr::null_mut::<cmdq_item>();
    }
    i = 0 as u_int;
    while i < (*cdata).count {
        free((*(*cdata).prompts.offset(i as isize)).prompt as *mut ::core::ffi::c_void);
        free((*(*cdata).prompts.offset(i as isize)).input as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    free((*cdata).prompts as *mut ::core::ffi::c_void);
    cmd_free_argv((*cdata).argc, (*cdata).argv);
    args_make_commands_free((*cdata).state);
    free(cdata as *mut ::core::ffi::c_void);
}
