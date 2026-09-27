use crate::app::paste::{paste_buffer, paste_buffer_data, paste_free, paste_get_name, paste_get_top};
use crate::platform::libc_bindings::{free, memchr, strlen};
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
pub use crate::mux::window::window_pane;
use crate::mux::window::{window_pane_exited, window_pane_write, window_pane_write_raw};
use crate::terminal::screen::ScreenMode;
use crate::terminal::utf8::utf8_stravisx;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub use crate::platform::libc_bindings::{VIS_NOSLASH, VIS_SAFE};
pub static cmd_paste_buffer_entry: cmd_entry = cmd_entry {
    name: c"paste-buffer",
    alias: Some(c"pasteb"),
    args: args_parse {
        template: c"db:prSs:t:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dprS] [-s separator] [-b buffer-name] [-t target-pane]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_paste_buffer_exec,
};
unsafe extern "C" fn cmd_paste_buffer_paste(
    mut wp: *mut window_pane,
    mut buf: *const ::core::ffi::c_char,
    mut len: usize,
) {
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut n: usize = 0;
    n = utf8_stravisx(&raw mut cp, buf, len, VIS_SAFE | VIS_NOSLASH);
    window_pane_write_raw(wp, cp as *const ::core::ffi::c_void, n);
    free(cp as *mut ::core::ffi::c_void);
}
unsafe fn cmd_paste_buffer_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut wp: *mut window_pane = target.pane();
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut sepstr: *const ::core::ffi::c_char = ptr::null();
    let mut bufname: *const ::core::ffi::c_char = ptr::null();
    let mut bufdata: *const ::core::ffi::c_char = ptr::null();
    let mut bufend: *const ::core::ffi::c_char = ptr::null();
    let mut line: *const ::core::ffi::c_char = ptr::null();
    let mut seplen: usize = 0;
    let mut bufsize: usize = 0;
    let mut len: usize = 0;
    let mut bracket: i32 = args_has(args, 'p' as u8);
    if window_pane_exited(wp) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"target pane has exited"));
        return Err(CmdError);
    }
    bufname = ptr::null();
    if args_has(args, 'b' as u8) != 0 {
        bufname = args_get(args, 'b' as u8);
    }
    if bufname.is_null() {
        pb = paste_get_top(ptr::null_mut());
    } else {
        pb = paste_get_name(bufname);
        if pb.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no buffer ");
                message.c_str(bufname);
            });
            return Err(CmdError);
        }
    }
    if !pb.is_null()
        && !(*wp)
            .flags
            .contains(crate::mux::window::PaneFlags::INPUTOFF)
    {
        sepstr = args_get(args, 's' as u8);
        if sepstr.is_null() {
            if args_has(args, 'r' as u8) != 0 {
                sepstr = b"\n\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                sepstr = b"\r\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        seplen = strlen(sepstr);
        let pane = &*wp;
        let screen = &*pane.screen;
        if bracket != 0
            && screen
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            window_pane_write(wp, b"\x1B[200~");
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        bufend = bufdata.offset(bufsize as isize);
        loop {
            line =
                memchr(bufdata as *const ::core::ffi::c_void, '\n' as i32, bufend.offset_from(bufdata) as usize)
                    as *const ::core::ffi::c_void as *const ::core::ffi::c_char;
            if line.is_null() {
                break;
            }
            len = line.offset_from(bufdata) as usize;
            if args_has(args, 'S' as u8) != 0 {
                window_pane_write_raw(wp, bufdata as *const ::core::ffi::c_void, len);
            } else {
                cmd_paste_buffer_paste(wp, bufdata, len);
            }
            window_pane_write_raw(wp, sepstr as *const ::core::ffi::c_void, seplen);
            bufdata = line.offset(1 as i32 as isize);
        }
        if bufdata != bufend {
            len = bufend.offset_from(bufdata) as usize;
            if args_has(args, 'S' as u8) != 0 {
                window_pane_write_raw(wp, bufdata as *const ::core::ffi::c_void, len);
            } else {
                cmd_paste_buffer_paste(wp, bufdata, len);
            }
        }
        let pane = &*wp;
        let screen = &*pane.screen;
        if bracket != 0
            && screen
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            window_pane_write(wp, b"\x1B[201~");
        }
    }
    if !pb.is_null() && args_has(args, b'd') != 0 {
        paste_free(pb);
    }
    Ok(CmdFlow::Normal)
}
