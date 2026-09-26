pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_buffer_data, paste_free, paste_get_name, paste_get_top, paste_rename, paste_set};
pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::{args_count, args_get, args_has, args_string};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target_client};
use crate::platform::libc_bindings::{free, memcpy, strlen};
use crate::platform::xmalloc::{xmalloc, xrealloc, xstrdup};
use crate::terminal::tty::tty_set_selection;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{CMD_BUFFER_USAGE, CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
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
    exec: legacy_exec!(cmd_set_buffer_exec),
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
    exec: legacy_exec!(cmd_set_buffer_exec),
};
unsafe extern "C" fn cmd_set_buffer_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut bufname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut bufdata: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut olddata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufsize: size_t = 0 as size_t;
    let mut newsize: size_t = 0;
    if !args_get(args, 'b' as u_char).is_null() {
        bufname = xstrdup(args_get(args, 'b' as u_char));
        pb = paste_get_name(bufname);
    }
    '_fail: {
        if cmd_get_entry(self_0) == &raw const cmd_delete_buffer_entry {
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
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        } else if args_has(args, 'n' as u_char) != 0 {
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
            } else if paste_rename(bufname, args_get(args, 'n' as u_char), &raw mut cause)
                != 0 as ::core::ffi::c_int
            {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        } else if args_count(args) != 1 as u_int {
            cmdq_error_fmt(item, |message| message.bytes(b"no data specified"));
        } else {
            newsize = strlen(args_string(args, 0 as u_int));
            if newsize == 0 as size_t {
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            if args_has(args, 'a' as u_char) != 0 && !pb.is_null() {
                olddata = paste_buffer_data(pb, &raw mut bufsize);
                bufdata = xmalloc(bufsize) as *mut ::core::ffi::c_char;
                memcpy(bufdata as *mut ::core::ffi::c_void, olddata as *const ::core::ffi::c_void, bufsize);
            }
            bufdata = xrealloc(bufdata as *mut ::core::ffi::c_void, bufsize.wrapping_add(newsize))
                as *mut ::core::ffi::c_char;
            memcpy(
                bufdata.offset(bufsize as isize) as *mut ::core::ffi::c_void,
                args_string(args, 0 as u_int) as *const ::core::ffi::c_void,
                newsize,
            );
            bufsize = bufsize.wrapping_add(newsize);
            if paste_set(bufdata, bufsize, bufname, &raw mut cause) != 0 as ::core::ffi::c_int {
                cmdq_error_fmt(item, |message| message.c_str(cause));
            } else {
                if args_has(args, 'w' as u_char) != 0 && !tc.is_null() {
                    tty_set_selection(
                        &raw mut (*tc).tty,
                        b"\0".as_ptr() as *const ::core::ffi::c_char,
                        bufdata,
                        bufsize,
                    );
                }
                free(bufname as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    free(bufdata as *mut ::core::ffi::c_void);
    free(bufname as *mut ::core::ffi::c_void);
    free(cause as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
