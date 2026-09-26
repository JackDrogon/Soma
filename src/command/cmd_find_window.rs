use crate::command::arguments::{ArgValue, Args, args_has, args_string};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_get_target;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_mode;
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::xasprintf;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};
use crate::ui::window_tree::window_tree_mode;

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::{u_char, u_int};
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
    exec: legacy_exec!(cmd_find_window_exec),
};
unsafe extern "C" fn cmd_find_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut s: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    let mut suffix: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut star: *const ::core::ffi::c_char = b"*\0".as_ptr() as *const ::core::ffi::c_char;
    let mut filter: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut C: ::core::ffi::c_int = 0;
    let mut N: ::core::ffi::c_int = 0;
    let mut T: ::core::ffi::c_int = 0;
    C = args_has(args, 'C' as u_char);
    N = args_has(args, 'N' as u_char);
    T = args_has(args, 'T' as u_char);
    if args_has(args, 'r' as u_char) != 0 {
        star = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if args_has(args, 'r' as u_char) != 0 && args_has(args, 'i' as u_char) != 0 {
        suffix = b"/ri\0".as_ptr() as *const ::core::ffi::c_char;
    } else if args_has(args, 'r' as u_char) != 0 {
        suffix = b"/r\0".as_ptr() as *const ::core::ffi::c_char;
    } else if args_has(args, 'i' as u_char) != 0 {
        suffix = b"/i\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if C == 0 && N == 0 && T == 0 {
        T = 1 as ::core::ffi::c_int;
        N = T;
        C = N;
    }
    if C != 0 && N != 0 && T != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{C%s:%s},#{||:#{m%s:%s%s%s,#{window_name}},#{m%s:%s%s%s,#{pane_title}}}}\0".as_ptr()
                as *const ::core::ffi::c_char,
            suffix,
            s,
            suffix,
            star,
            s,
            star,
            suffix,
            star,
            s,
            star,
        );
    } else if C != 0 && N != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{C%s:%s},#{m%s:%s%s%s,#{window_name}}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            s,
            suffix,
            star,
            s,
            star,
        );
    } else if C != 0 && T != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{C%s:%s},#{m%s:%s%s%s,#{pane_title}}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            s,
            suffix,
            star,
            s,
            star,
        );
    } else if N != 0 && T != 0 {
        xasprintf(
            &raw mut filter,
            b"#{||:#{m%s:%s%s%s,#{window_name}},#{m%s:%s%s%s,#{pane_title}}}\0".as_ptr()
                as *const ::core::ffi::c_char,
            suffix,
            star,
            s,
            star,
            suffix,
            star,
            s,
            star,
        );
    } else if C != 0 {
        xasprintf(&raw mut filter, b"#{C%s:%s}\0".as_ptr() as *const ::core::ffi::c_char, suffix, s);
    } else if N != 0 {
        xasprintf(
            &raw mut filter,
            b"#{m%s:%s%s%s,#{window_name}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            star,
            s,
            star,
        );
    } else {
        xasprintf(
            &raw mut filter,
            b"#{m%s:%s%s%s,#{pane_title}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            star,
            s,
            star,
        );
    }
    let mut new_args = Args::default();
    if args_has(args, 'Z' as u_char) != 0 {
        new_args.set('Z' as u_char, None, false);
    }
    new_args.set('f' as u_char, Some(ArgValue::from(::core::ffi::CStr::from_ptr(filter))), false);
    free(filter as *mut ::core::ffi::c_void);
    window_pane_set_mode(
        wp,
        ::core::ptr::null_mut::<window_pane>(),
        &raw const window_tree_mode,
        item,
        target,
        &raw mut new_args,
    );
    return cmd_retval::CMD_RETURN_NORMAL;
}
