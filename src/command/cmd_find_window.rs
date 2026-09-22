pub use crate::command::arguments::args;
use crate::command::arguments::{
    args_create, args_free, args_has, args_set, args_string, args_type, args_value,
};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_get_target;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::window_pane;
use crate::mux::window::window_pane_set_mode;
use crate::platform::xmalloc::{xasprintf, xcalloc};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};
use crate::ui::window_tree::window_tree_mode;

pub use crate::platform::libc_bindings::{size_t, u_char, u_int};
#[unsafe(no_mangle)]
pub static mut cmd_find_window_entry: cmd_entry = cmd_entry {
    name: b"find-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"findw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"CiNrt:TZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-CiNrTZ] [-t target-pane] match-string\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_find_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_find_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut new_args: *mut args = ::core::ptr::null_mut::<args>();
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut s: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    let mut suffix: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut star: *const ::core::ffi::c_char = b"*\0".as_ptr() as *const ::core::ffi::c_char;
    let mut filter: *mut args_value = ::core::ptr::null_mut::<args_value>();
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
    filter = xcalloc(1 as size_t, ::core::mem::size_of::<args_value>()) as *mut args_value;
    (*filter).r#type = args_type::ARGS_STRING;
    if C != 0 && N != 0 && T != 0 {
        xasprintf(
            &raw mut (*filter).c2rust_unnamed.string,
            b"#{||:#{C%s:%s},#{||:#{m%s:%s%s%s,#{window_name}},#{m%s:%s%s%s,#{pane_title}}}}\0"
                .as_ptr() as *const ::core::ffi::c_char,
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
            &raw mut (*filter).c2rust_unnamed.string,
            b"#{||:#{C%s:%s},#{m%s:%s%s%s,#{window_name}}}\0".as_ptr()
                as *const ::core::ffi::c_char,
            suffix,
            s,
            suffix,
            star,
            s,
            star,
        );
    } else if C != 0 && T != 0 {
        xasprintf(
            &raw mut (*filter).c2rust_unnamed.string,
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
            &raw mut (*filter).c2rust_unnamed.string,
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
        xasprintf(
            &raw mut (*filter).c2rust_unnamed.string,
            b"#{C%s:%s}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            s,
        );
    } else if N != 0 {
        xasprintf(
            &raw mut (*filter).c2rust_unnamed.string,
            b"#{m%s:%s%s%s,#{window_name}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            star,
            s,
            star,
        );
    } else {
        xasprintf(
            &raw mut (*filter).c2rust_unnamed.string,
            b"#{m%s:%s%s%s,#{pane_title}}\0".as_ptr() as *const ::core::ffi::c_char,
            suffix,
            star,
            s,
            star,
        );
    }
    new_args = args_create();
    if args_has(args, 'Z' as u_char) != 0 {
        args_set(
            new_args,
            'Z' as u_char,
            ::core::ptr::null_mut::<args_value>(),
            0 as ::core::ffi::c_int,
        );
    }
    args_set(new_args, 'f' as u_char, filter, 0 as ::core::ffi::c_int);
    window_pane_set_mode(
        wp,
        ::core::ptr::null_mut::<window_pane>(),
        &raw const window_tree_mode,
        item,
        target,
        new_args,
    );
    args_free(new_args);
    return cmd_retval::CMD_RETURN_NORMAL;
}
