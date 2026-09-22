pub use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd_queue::cmdq_get_target_client;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::app::server_fn::{server_redraw_window, server_unzoom_window};
use crate::command::arguments::{args_count, args_has, args_string};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::events::events_fire_window;
use crate::mux::layout::layout_spread_out;
use crate::mux::layout_custom::{layout_dump, layout_parse};
use crate::mux::layout_set::{
    layout_set_lookup, layout_set_next, layout_set_previous, layout_set_select,
};
use crate::mux::resize::recalculate_sizes;
pub use crate::platform::libc_bindings::{u_char, u_int, uint64_t};
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_NEWLAYOUTS: ::core::ffi::c_ulonglong =
    0x800000000 as ::core::ffi::c_ulonglong;
pub const CMD_TARGET_WINDOW_USAGE: [::core::ffi::c_char; 19] = unsafe {
    ::core::mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"[-t target-window]\0")
};
pub const LAYOUT_CUSTOM_OLD_FORMAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_select_layout_entry: cmd_entry = cmd_entry {
    name: b"select-layout\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"selectl\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"Enopt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-Enop] [-t target-pane] [layout-name]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_select_layout_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_next_layout_entry: cmd_entry = cmd_entry {
    name: b"next-layout\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"nextl\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE.as_ptr(),
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_select_layout_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_previous_layout_entry: cmd_entry = cmd_entry {
    name: b"previous-layout\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"prevl\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_TARGET_WINDOW_USAGE.as_ptr(),
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_select_layout_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_select_layout_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_target_client(item);
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut wp: *mut window_pane = (*target).wp;
    let mut layoutname: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut oldlayout: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next: ::core::ffi::c_int = 0;
    let mut previous: ::core::ffi::c_int = 0;
    let mut layout: ::core::ffi::c_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    server_unzoom_window(w);
    next = (cmd_get_entry(self_0) == &raw const cmd_next_layout_entry) as ::core::ffi::c_int;
    if args_has(args, 'n' as u_char) != 0 {
        next = 1 as ::core::ffi::c_int;
    }
    previous =
        (cmd_get_entry(self_0) == &raw const cmd_previous_layout_entry) as ::core::ffi::c_int;
    if args_has(args, 'p' as u_char) != 0 {
        previous = 1 as ::core::ffi::c_int;
    }
    if !c.is_null()
        && (*c).flags & CLIENT_CONTROL as uint64_t != 0
        && !(*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_NEWLAYOUTS != 0
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    oldlayout = (*w).old_layout;
    (*w).old_layout = layout_dump(w, (*w).layout_root, flags);
    '_changed: {
        if next != 0 || previous != 0 {
            if next != 0 {
                layout_set_next(w);
            } else {
                layout_set_previous(w);
            }
        } else if args_has(args, 'E' as u_char) != 0 {
            layout_spread_out(wp);
        } else {
            if args_count(args) != 0 as u_int {
                layoutname = args_string(args, 0 as u_int);
            } else if args_has(args, 'o' as u_char) != 0 {
                layoutname = oldlayout;
            } else {
                layoutname = ::core::ptr::null::<::core::ffi::c_char>();
            }
            if args_has(args, 'o' as u_char) == 0 {
                if layoutname.is_null() {
                    layout = (*w).lastlayout;
                } else {
                    layout = layout_set_lookup(layoutname);
                }
                if layout != -1 as ::core::ffi::c_int {
                    layout_set_select(w, layout as u_int);
                    break '_changed;
                }
            }
            if !layoutname.is_null() {
                if layout_parse(w, layoutname, &raw mut cause) == -1 as ::core::ffi::c_int {
                    cmdq_error_fmt(item, |message| {
                        message.c_str(cause);
                        message.bytes(b": ");
                        message.c_str(layoutname);
                    });
                    free(cause as *mut ::core::ffi::c_void);
                    free((*w).old_layout as *mut ::core::ffi::c_void);
                    (*w).old_layout = oldlayout;
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            } else {
                free(oldlayout as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    free(oldlayout as *mut ::core::ffi::c_void);
    recalculate_sizes();
    server_redraw_window(w);
    events_fire_window(
        b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
        w,
    );
    return cmd_retval::CMD_RETURN_NORMAL;
}
