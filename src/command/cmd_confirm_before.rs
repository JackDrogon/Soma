pub use crate::app::server_client::client;
pub use crate::command::arguments::args;
use crate::command::arguments::args_make_commands_now;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_append, cmdq_get_client, cmdq_get_command, cmdq_get_state, cmdq_get_target_client,
};
pub use crate::ui::prompt::{prompt_key_result, prompt_result, prompt_type};
use crate::ui::status::status_prompt_set;

pub use crate::command::cmd::cmd_list;
pub use crate::command::cmd_queue::cmdq_state;

pub use crate::command::arguments::{args_parse, args_parse_type};
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::{cmd_get_args, cmd_get_entry, cmd_list_first, cmd_list_free};
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_target, cmdq_insert_after,
};
use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{size_t, u_char, u_int, uint64_t};
use crate::platform::xmalloc::{xasprintf, xcalloc};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_confirm_before_data {
    pub item: *mut cmdq_item,
    pub cmdlist: *mut cmd_list,
    pub confirm_key: u_char,
    pub default_yes: ::core::ffi::c_int,
}
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_confirm_before_entry: cmd_entry = cmd_entry {
    name: b"confirm-before\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"confirm\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"bc:p:t:y\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: Some(
            cmd_confirm_before_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-by] [-c confirm-key] [-p prompt] [-t target-client] command\0".as_ptr()
        as *const ::core::ffi::c_char,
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
        cmd_confirm_before_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_confirm_before_args_parse(
    _args: *mut args,
    _idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe extern "C" fn cmd_confirm_before_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut cdata: *mut cmd_confirm_before_data =
        ::core::ptr::null_mut::<cmd_confirm_before_data>();
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut new_prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut confirm_key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut prompt: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut wait: ::core::ffi::c_int = (args_has(args, 'b' as u_char) == 0) as ::core::ffi::c_int;
    cdata = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<cmd_confirm_before_data>(),
    ) as *mut cmd_confirm_before_data;
    (*cdata).cmdlist = args_make_commands_now(
        io.core_handle(),
        self_0,
        item,
        0 as u_int,
        1 as ::core::ffi::c_int,
    );
    if (*cdata).cmdlist.is_null() {
        free(cdata as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if wait != 0 {
        (*cdata).item = item;
    }
    (*cdata).default_yes = args_has(args, 'y' as u_char);
    confirm_key = args_get(args, 'c' as u_char);
    if !confirm_key.is_null() {
        if *confirm_key.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
            && *confirm_key.offset(0isize) as ::core::ffi::c_int > 31 as ::core::ffi::c_int
            && (*confirm_key.offset(0isize) as ::core::ffi::c_int) < 127 as ::core::ffi::c_int
        {
            (*cdata).confirm_key = *confirm_key.offset(0isize) as u_char;
        } else {
            cmdq_error_fmt(item, |message| message.bytes(b"invalid confirm key"));
            cmd_list_free((*cdata).cmdlist);
            free(cdata as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        (*cdata).confirm_key = 'y' as u_char;
    }
    prompt = args_get(args, 'p' as u_char);
    if !prompt.is_null() {
        xasprintf(
            &raw mut new_prompt,
            b"%s \0".as_ptr() as *const ::core::ffi::c_char,
            prompt,
        );
    } else {
        cmd = (*cmd_get_entry(cmd_list_first((*cdata).cmdlist))).name;
        xasprintf(
            &raw mut new_prompt,
            b"Confirm '%s'? (%c/n) \0".as_ptr() as *const ::core::ffi::c_char,
            cmd,
            (*cdata).confirm_key as ::core::ffi::c_int,
        );
    }
    status_prompt_set(
        tc,
        target,
        new_prompt,
        ::core::ptr::null::<::core::ffi::c_char>(),
        Some(
            cmd_confirm_before_callback
                as unsafe extern "C" fn(
                    *mut client,
                    *mut ::core::ffi::c_void,
                    *const ::core::ffi::c_char,
                    prompt_key_result,
                ) -> prompt_result,
        ),
        Some(cmd_confirm_before_free as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()),
        cdata as *mut ::core::ffi::c_void,
        PROMPT_SINGLE,
        prompt_type::PROMPT_TYPE_COMMAND,
    );
    free(new_prompt as *mut ::core::ffi::c_void);
    if wait == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_confirm_before_callback(
    mut c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    _key: prompt_key_result,
) -> prompt_result {
    let mut cdata: *mut cmd_confirm_before_data = data as *mut cmd_confirm_before_data;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut retcode: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    if (*c).flags & CLIENT_DEAD as uint64_t == 0 {
        if !s.is_null() {
            if !(*s.offset(0isize) as ::core::ffi::c_int
                != (*cdata).confirm_key as ::core::ffi::c_int
                && (*s.offset(0isize) as ::core::ffi::c_int != '\r' as ::core::ffi::c_int
                    || (*cdata).default_yes == 0))
            {
                retcode = 0 as ::core::ffi::c_int;
                if item.is_null() {
                    new_item =
                        cmdq_get_command((*cdata).cmdlist, ::core::ptr::null_mut::<cmdq_state>());
                    cmdq_append(c, new_item);
                } else {
                    new_item = cmdq_get_command((*cdata).cmdlist, cmdq_get_state(item));
                    cmdq_insert_after(item, new_item);
                }
            }
        }
    }
    if !item.is_null() {
        if !cmdq_get_client(item).is_null() && (*cmdq_get_client(item)).session.is_null() {
            (*cmdq_get_client(item)).retval = retcode;
        }
        cmdq_continue(item);
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn cmd_confirm_before_free(mut data: *mut ::core::ffi::c_void) {
    let mut cdata: *mut cmd_confirm_before_data = data as *mut cmd_confirm_before_data;
    cmd_list_free((*cdata).cmdlist);
    free(cdata as *mut ::core::ffi::c_void);
}
