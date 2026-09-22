pub use crate::command::arguments::args;
use crate::command::arguments::args_get;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_print_data, cmdq_print_fmt};
pub use crate::ui::prompt::prompt_type;
use crate::ui::prompt::{prompt_type_0, prompt_type_string};
use crate::ui::prompt_history::{prompt_history_clear, prompt_history_get, prompt_history_size};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_NTYPES: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_show_prompt_history_entry: cmd_entry = cmd_entry {
    name: b"show-prompt-history\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showphist\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"T:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-T prompt-type]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_prompt_history_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_clear_prompt_history_entry: cmd_entry = cmd_entry {
    name: b"clear-prompt-history\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"clearphist\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"T:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-T prompt-type]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_prompt_history_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_show_prompt_history_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut typestr: *const ::core::ffi::c_char = args_get(args, 'T' as u_char);
    let mut r#type: prompt_type = prompt_type::PROMPT_TYPE_COMMAND;
    let mut t: u_int = 0;
    let mut h: u_int = 0;
    let mut v: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if cmd_get_entry(self_0) == &raw const cmd_clear_prompt_history_entry {
        if typestr.is_null() {
            t = 0 as u_int;
            while t < PROMPT_NTYPES as u_int {
                prompt_history_clear(prompt_type(t));
                t = t.wrapping_add(1);
            }
        } else {
            r#type = prompt_type_0(typestr);
            if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"invalid type: ");
                    message.c_str(typestr);
                });
                return cmd_retval::CMD_RETURN_ERROR;
            }
            prompt_history_clear(r#type);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if typestr.is_null() {
        t = 0 as u_int;
        while t < PROMPT_NTYPES as u_int {
            typestr = prompt_type_string(prompt_type(t));
            print_history_heading(item, typestr);
            h = 0 as u_int;
            while h < prompt_history_size(prompt_type(t)) {
                v = prompt_history_get(prompt_type(t), h);
                print_history_entry(item, h.wrapping_add(1 as u_int), v);
                h = h.wrapping_add(1);
            }
            cmdq_print_data(item, b"");
            t = t.wrapping_add(1);
        }
    } else {
        r#type = prompt_type_0(typestr);
        if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid type: ");
                message.c_str(typestr);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        print_history_heading(item, prompt_type_string(r#type));
        h = 0 as u_int;
        while h < prompt_history_size(r#type) {
            v = prompt_history_get(r#type, h);
            print_history_entry(item, h.wrapping_add(1 as u_int), v);
            h = h.wrapping_add(1);
        }
        cmdq_print_data(item, b"");
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}

unsafe fn print_history_heading(item: *mut cmdq_item, typestr: *const ::core::ffi::c_char) {
    cmdq_print_fmt(item, |message| {
        message.bytes(b"History for ");
        message.c_str(typestr);
        message.bytes(b":\n");
    });
}

unsafe fn print_history_entry(
    item: *mut cmdq_item,
    position: u_int,
    value: *const ::core::ffi::c_char,
) {
    cmdq_print_fmt(item, |message| {
        // The history position was printed with `%d`, so it keeps its signed
        // reading of the unsigned counter.
        write!(message, "{}: ", position as ::core::ffi::c_int);
        message.c_str(value);
    });
}
