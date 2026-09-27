pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_buffer_data, paste_free, paste_get_name, paste_get_top, paste_rename, paste_set};
pub use crate::app::server_client::client;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::{xmalloc, xrealloc};
use crate::terminal::tty::tty_set_selection;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{CMD_BUFFER_USAGE, CmdEntryFlags};
pub static cmd_set_buffer_entry: cmd_entry = cmd_entry {
    name: c"set-buffer",
    alias: Some(c"setb"),
    args: args_parse {
        template: c"ab:t:n:w",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-aw] [-b buffer-name] [-n new-buffer-name] [-t target-client] [data]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK
        .union(CmdEntryFlags::CLIENT_T_FLAG)
        .union(CmdEntryFlags::CLIENT_CAN_FAIL),
    exec: cmd_set_buffer_exec,
};
pub static cmd_delete_buffer_entry: cmd_entry = cmd_entry {
    name: c"delete-buffer",
    alias: Some(c"deleteb"),
    args: args_parse {
        template: c"b:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: CMD_BUFFER_USAGE,
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_buffer_exec,
};
unsafe fn cmd_set_buffer_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut owned_buffer_name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut bufdata: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut olddata: *const ::core::ffi::c_char = ptr::null();
    let mut bufsize: usize = 0 as usize;
    let mut newsize: usize = 0;
    let requested_name = arguments.get(b'b');
    if let Some(buffer_name) = requested_name {
        pb = paste_get_name(build_c_string_or_fatal(|output| output.bytes(buffer_name)).as_ptr());
    }
    '_fail: {
        if ptr::eq(command.entry(), &cmd_delete_buffer_entry) {
            if pb.is_null() {
                if requested_name.is_some() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"unknown buffer: ");
                        message.bytes(requested_name.expect("requested buffer name"));
                    });
                    break '_fail;
                } else {
                    pb = paste_get_top(&raw mut owned_buffer_name);
                }
            }
            if pb.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"no buffer"));
            } else {
                paste_free(pb);
                free(owned_buffer_name as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        } else if arguments.flag_count(b'n') != 0 {
            if pb.is_null() {
                if requested_name.is_some() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"unknown buffer: ");
                        message.bytes(requested_name.expect("requested buffer name"));
                    });
                    break '_fail;
                } else {
                    pb = paste_get_top(&raw mut owned_buffer_name);
                }
            }
            if pb.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"no buffer"));
            } else {
                let new_name = arguments
                    .get(b'n')
                    .expect("rename flag must have a value");
                let rename_result = match requested_name {
                    Some(buffer_name) => paste_rename(
                        build_c_string_or_fatal(|output| output.bytes(buffer_name)).as_ptr(),
                        build_c_string_or_fatal(|output| output.bytes(new_name)).as_ptr(),
                        &raw mut cause,
                    ),
                    None => paste_rename(
                        owned_buffer_name,
                        build_c_string_or_fatal(|output| output.bytes(new_name)).as_ptr(),
                        &raw mut cause,
                    ),
                };
                if rename_result != 0 {
                    cmdq_error_fmt(item, |message| message.c_str(cause));
                } else {
                    free(owned_buffer_name as *mut ::core::ffi::c_void);
                    return Ok(CmdFlow::Normal);
                }
            }
        } else if arguments.count() != 1 {
            cmdq_error_fmt(item, |message| message.bytes(b"no data specified"));
        } else {
            let data = arguments
                .string(0)
                .expect("one data argument must be text");
            newsize = data.len();
            if newsize == 0 {
                free(owned_buffer_name as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
            if arguments.flag_count(b'a') != 0 && !pb.is_null() {
                olddata = paste_buffer_data(pb, &raw mut bufsize);
                bufdata = xmalloc(bufsize) as *mut ::core::ffi::c_char;
                ptr::copy_nonoverlapping(olddata, bufdata, bufsize);
            }
            bufdata =
                xrealloc(bufdata as *mut ::core::ffi::c_void, bufsize + newsize) as *mut ::core::ffi::c_char;
            ptr::copy_nonoverlapping(
                data.as_ptr()
                    .cast(),
                bufdata.add(bufsize),
                newsize,
            );
            bufsize += newsize;
            let set_result = match requested_name {
                Some(buffer_name) => paste_set(
                    bufdata,
                    bufsize,
                    build_c_string_or_fatal(|output| output.bytes(buffer_name)).as_ptr(),
                    &raw mut cause,
                ),
                None => paste_set(bufdata, bufsize, ptr::null(), &raw mut cause),
            };
            if set_result != 0 {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                if arguments.flag_count(b'w') != 0 && !tc.is_null() {
                    tty_set_selection(
                        &raw mut (*tc).tty,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        bufdata,
                        bufsize,
                    );
                }
                free(owned_buffer_name as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        }
    }
    free(bufdata as *mut ::core::ffi::c_void);
    free(owned_buffer_name as *mut ::core::ffi::c_void);
    free(cause as *mut ::core::ffi::c_void);
    Err(CmdError)
}
