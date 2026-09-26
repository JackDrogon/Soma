use crate::app::paste::{paste_buffer, paste_buffer_data, paste_free, paste_get_name, paste_get_top};
use crate::platform::libc_bindings::{free, memchr, strlen};

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
pub use crate::mux::window::window_pane;
use crate::mux::window::{window_pane_exited, window_pane_write, window_pane_write_raw};
use crate::terminal::screen::ScreenMode;
use crate::terminal::utf8::utf8_stravisx;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

pub use crate::platform::libc_bindings::{VIS_NOSLASH, VIS_SAFE, size_t, u_char};
pub const PANE_INPUTOFF: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
use crate::command::cmd::{CmdEntryFlags, legacy_exec};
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
    exec: legacy_exec!(cmd_paste_buffer_exec),
};
unsafe extern "C" fn cmd_paste_buffer_paste(
    mut wp: *mut window_pane,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
) {
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut n: size_t = 0;
    n = utf8_stravisx(&raw mut cp, buf, len, VIS_SAFE | VIS_NOSLASH);
    window_pane_write_raw(wp, cp as *const ::core::ffi::c_void, n);
    free(cp as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_paste_buffer_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut sepstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufname: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufdata: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut bufend: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut seplen: size_t = 0;
    let mut bufsize: size_t = 0;
    let mut len: size_t = 0;
    let mut bracket: ::core::ffi::c_int = args_has(args, 'p' as u_char);
    if window_pane_exited(wp) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"target pane has exited"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    bufname = ::core::ptr::null::<::core::ffi::c_char>();
    if args_has(args, 'b' as u_char) != 0 {
        bufname = args_get(args, 'b' as u_char);
    }
    if bufname.is_null() {
        pb = paste_get_top(::core::ptr::null_mut::<*mut ::core::ffi::c_char>());
    } else {
        pb = paste_get_name(bufname);
        if pb.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"no buffer ");
                message.c_str(bufname);
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    if !pb.is_null() && !(*wp).flags & PANE_INPUTOFF != 0 {
        sepstr = args_get(args, 's' as u_char);
        if sepstr.is_null() {
            if args_has(args, 'r' as u_char) != 0 {
                sepstr = b"\n\0".as_ptr() as *const ::core::ffi::c_char;
            } else {
                sepstr = b"\r\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        seplen = strlen(sepstr);
        if bracket != 0
            && (*(*wp).screen)
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            window_pane_write(wp, b"\x1B[200~");
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        bufend = bufdata.offset(bufsize as isize);
        loop {
            line = memchr(
                bufdata as *const ::core::ffi::c_void,
                '\n' as ::core::ffi::c_int,
                bufend.offset_from(bufdata) as size_t,
            ) as *const ::core::ffi::c_void as *const ::core::ffi::c_char;
            if line.is_null() {
                break;
            }
            len = line.offset_from(bufdata) as size_t;
            if args_has(args, 'S' as u_char) != 0 {
                window_pane_write_raw(wp, bufdata as *const ::core::ffi::c_void, len);
            } else {
                cmd_paste_buffer_paste(wp, bufdata, len);
            }
            window_pane_write_raw(wp, sepstr as *const ::core::ffi::c_void, seplen);
            bufdata = line.offset(1 as ::core::ffi::c_int as isize);
        }
        if bufdata != bufend {
            len = bufend.offset_from(bufdata) as size_t;
            if args_has(args, 'S' as u_char) != 0 {
                window_pane_write_raw(wp, bufdata as *const ::core::ffi::c_void, len);
            } else {
                cmd_paste_buffer_paste(wp, bufdata, len);
            }
        }
        if bracket != 0
            && (*(*wp).screen)
                .mode
                .contains(ScreenMode::BRACKET_PASTE)
        {
            window_pane_write(wp, b"\x1B[201~");
        }
    }
    if !pb.is_null() && args_has(args, 'd' as u_char) != 0 {
        paste_free(pb);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
