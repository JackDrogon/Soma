use crate::command::arguments::Args;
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
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const PROMPT_NTYPES: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub static cmd_show_prompt_history_entry: cmd_entry = cmd_entry {
    name: c"show-prompt-history",
    alias: Some(c"showphist"),
    args: args_parse {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_show_prompt_history_exec),
};
pub static cmd_clear_prompt_history_entry: cmd_entry = cmd_entry {
    name: c"clear-prompt-history",
    alias: Some(c"clearphist"),
    args: args_parse {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_show_prompt_history_exec),
};
unsafe extern "C" fn cmd_show_prompt_history_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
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

unsafe fn print_history_entry(item: *mut cmdq_item, position: u_int, value: *const ::core::ffi::c_char) {
    cmdq_print_fmt(item, |message| {
        // The history position was printed with `%d`, so it keeps its signed
        // reading of the unsigned counter.
        write!(message, "{}: ", position as ::core::ffi::c_int);
        message.c_str(value);
    });
}
