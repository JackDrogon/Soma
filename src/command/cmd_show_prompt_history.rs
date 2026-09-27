use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_print_data, cmdq_print_fmt};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::ui::prompt::prompt_type;
use crate::ui::prompt::{prompt_type_0, prompt_type_string};
use crate::ui::prompt_history::{prompt_history_clear, prompt_history_get, prompt_history_size};
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::CmdEntryFlags;
pub const PROMPT_NTYPES: i32 = 2 as i32;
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
    exec: cmd_show_prompt_history_exec,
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
    exec: cmd_show_prompt_history_exec,
};
unsafe fn cmd_show_prompt_history_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let requested_type = arguments.get(b'T');
    let mut typestr: *const ::core::ffi::c_char = ptr::null();
    let mut r#type: prompt_type = prompt_type::PROMPT_TYPE_COMMAND;
    let mut t: u32 = 0;
    let mut h: u32 = 0;
    let mut v: *const ::core::ffi::c_char = ptr::null();
    if ptr::eq(command.entry(), &cmd_clear_prompt_history_entry) {
        if requested_type.is_none() {
            t = 0 as u32;
            while t < PROMPT_NTYPES as u32 {
                prompt_history_clear(prompt_type(t));
                t += 1;
            }
        } else {
            let type_name = requested_type.expect("present type flag must have a value");
            r#type = prompt_type_0(build_c_string_or_fatal(|output| output.bytes(type_name)).as_ptr());
            if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
                cmdq_error_fmt(item, |message| {
                    message.bytes(b"invalid type: ");
                    message.bytes(type_name);
                });
                return Err(CmdError);
            }
            prompt_history_clear(r#type);
        }
        return Ok(CmdFlow::Normal);
    }
    if requested_type.is_none() {
        t = 0 as u32;
        while t < PROMPT_NTYPES as u32 {
            typestr = prompt_type_string(prompt_type(t));
            print_history_heading(item, typestr);
            h = 0 as u32;
            while h < prompt_history_size(prompt_type(t)) {
                v = prompt_history_get(prompt_type(t), h);
                print_history_entry(item, h + 1, v);
                h += 1;
            }
            cmdq_print_data(item, b"");
            t += 1;
        }
    } else {
        let type_name = requested_type.expect("present type flag must have a value");
        r#type = prompt_type_0(build_c_string_or_fatal(|output| output.bytes(type_name)).as_ptr());
        if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"invalid type: ");
                message.bytes(type_name);
            });
            return Err(CmdError);
        }
        print_history_heading(item, prompt_type_string(r#type));
        h = 0 as u32;
        while h < prompt_history_size(r#type) {
            v = prompt_history_get(r#type, h);
            print_history_entry(item, h + 1, v);
            h += 1;
        }
        cmdq_print_data(item, b"");
    }
    Ok(CmdFlow::Normal)
}

unsafe fn print_history_heading(item: *mut cmdq_item, typestr: *const ::core::ffi::c_char) {
    cmdq_print_fmt(item, |message| {
        message.bytes(b"History for ");
        message.c_str(typestr);
        message.bytes(b":\n");
    });
}

unsafe fn print_history_entry(item: *mut cmdq_item, position: u32, value: *const ::core::ffi::c_char) {
    cmdq_print_fmt(item, |message| {
        // The history position was printed with `%d`, so it keeps its signed
        // reading of the unsigned counter.
        write!(message, "{}: ", position as i32);
        message.c_str(value);
    });
}
