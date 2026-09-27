pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_buffer_data, paste_free, paste_get_name, paste_get_top, paste_rename, paste_set};
pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command, cmd_get_args};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::platform::libc_bindings::{free, memcpy, strlen};
use crate::platform::xmalloc::{xmalloc, xrealloc, xstrdup};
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
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut bufname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut bufdata: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut olddata: *const ::core::ffi::c_char = ptr::null();
    let mut bufsize: usize = 0 as usize;
    let mut newsize: usize = 0;
    if !args_get(args, 'b' as u8).is_null() {
        bufname = xstrdup(args_get(args, 'b' as u8));
        pb = paste_get_name(bufname);
    }
    '_fail: {
        if ptr::eq(command.entry(), &cmd_delete_buffer_entry) {
            if pb.is_null() {
                if !bufname.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"unknown buffer: ");
                        message.c_str(bufname);
                    });
                    break '_fail;
                } else {
                    pb = paste_get_top(&raw mut bufname);
                }
            }
            if pb.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"no buffer"));
            } else {
                paste_free(pb);
                free(bufname as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        } else if args_has(args, 'n' as u8) != 0 {
            if pb.is_null() {
                if !bufname.is_null() {
                    cmdq_error_fmt(item, |message| {
                        message.bytes(b"unknown buffer: ");
                        message.c_str(bufname);
                    });
                    break '_fail;
                } else {
                    pb = paste_get_top(&raw mut bufname);
                }
            }
            if pb.is_null() {
                cmdq_error_fmt(item, |message| message.bytes(b"no buffer"));
            } else if paste_rename(bufname, args_get(args, 'n' as u8), &raw mut cause) != 0 as i32 {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                free(bufname as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        } else if args_count(args) != 1 as u32 {
            cmdq_error_fmt(item, |message| message.bytes(b"no data specified"));
        } else {
            newsize = strlen(args_string(args, 0 as u32));
            if newsize == 0 as usize {
                free(bufname as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
            if args_has(args, b'a') != 0 && !pb.is_null() {
                olddata = paste_buffer_data(pb, &raw mut bufsize);
                bufdata = xmalloc(bufsize) as *mut ::core::ffi::c_char;
                ptr::copy_nonoverlapping(olddata, bufdata, bufsize);
            }
            bufdata =
                xrealloc(bufdata as *mut ::core::ffi::c_void, bufsize + newsize) as *mut ::core::ffi::c_char;
            memcpy(
                bufdata.offset(bufsize as isize) as *mut ::core::ffi::c_void,
                args_string(args, 0 as u32) as *const ::core::ffi::c_void,
                newsize,
            );
            bufsize += newsize;
            if paste_set(bufdata, bufsize, bufname, &raw mut cause) != 0 as i32 {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                if args_has(args, 'w' as u8) != 0 && !tc.is_null() {
                    tty_set_selection(
                        &raw mut (*tc).tty,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        bufdata,
                        bufsize,
                    );
                }
                free(bufname as *mut ::core::ffi::c_void);
                return Ok(CmdFlow::Normal);
            }
        }
    }
    free(bufdata as *mut ::core::ffi::c_void);
    free(bufname as *mut ::core::ffi::c_void);
    free(cause as *mut ::core::ffi::c_void);
    Err(CmdError)
}
