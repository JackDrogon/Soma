use crate::command::arguments::{ArgValue, Args};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_target;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_mode;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::xasprintf;
use std::ffi::CStr;
use std::ptr;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};
use crate::ui::window_tree::window_tree_mode;

use crate::command::cmd::CmdEntryFlags;
pub static cmd_find_window_entry: cmd_entry = cmd_entry {
    name: c"find-window",
    alias: Some(c"findw"),
    args: args_parse {
        template: c"CiNrt:TZ",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-CiNrTZ] [-t target-pane] match-string",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_find_window_exec,
};
unsafe fn cmd_find_window_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args((&raw const *command).cast_mut());
    let target = cmdq_get_target(item);
    let mut wp: *mut window_pane = target.pane();
    let search = arguments
        .string(0)
        .expect("find-window requires one argument");
    let mut suffix: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut star: *const ::core::ffi::c_char = b"*\0".as_ptr() as *const ::core::ffi::c_char;
    let mut filter: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut C: i32 = 0;
    let mut N: i32 = 0;
    let mut T: i32 = 0;
    C = arguments.flag_count(b'C') as i32;
    N = arguments.flag_count(b'N') as i32;
    T = arguments.flag_count(b'T') as i32;
    if arguments.flag_count(b'r') != 0 {
        star = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if arguments.flag_count(b'r') != 0 && arguments.flag_count(b'i') != 0 {
        suffix = b"/ri\0".as_ptr() as *const ::core::ffi::c_char;
    } else if arguments.flag_count(b'r') != 0 {
        suffix = b"/r\0".as_ptr() as *const ::core::ffi::c_char;
    } else if arguments.flag_count(b'i') != 0 {
        suffix = b"/i\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if C == 0 && N == 0 && T == 0 {
        T = 1 as i32;
        N = T;
        C = N;
    }
    if C != 0 && N != 0 && T != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{C%s:%s},#{||:#{m%s:%s%s%s,#{window_name}},#{m%s:%s%s%s,#{pane_title}}}}\0".as_ptr()
                as *const ::core::ffi::c_char,
            suffix,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
        );
    } else if C != 0 && N != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{C%s:%s},#{m%s:%s%s%s,#{window_name}}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
        );
    } else if C != 0 && T != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{C%s:%s},#{m%s:%s%s%s,#{pane_title}}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
        );
    } else if N != 0 && T != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{m%s:%s%s%s,#{window_name}},#{m%s:%s%s%s,#{pane_title}}}\0".as_ptr()
                as *const ::core::ffi::c_char,
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
        );
    } else if C != 0 {
        xasprintf(
            &raw mut filter,
            b"#{C%s:%s}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
        );
    } else if N != 0 {
        xasprintf(
            &raw mut filter,
            b"#{m%s:%s%s%s,#{window_name}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
        );
    } else {
        xasprintf(
            &raw mut filter,
            b"#{m%s:%s%s%s,#{pane_title}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            star,
            build_c_string_or_fatal(|value| value.bytes(search)).as_ptr(),
            star,
        );
    }
    let mut new_args = Args::default();
    if arguments.flag_count(b'Z') != 0 {
        new_args.set('Z' as u8, None, false);
    }
    new_args.set(b'f', Some(ArgValue::from(CStr::from_ptr(filter))), false);
    free(filter as *mut ::core::ffi::c_void);
    window_pane_set_mode(wp, ptr::null_mut(), &raw const window_tree_mode, item, target, &raw mut new_args);
    Ok(CmdFlow::Normal)
}
