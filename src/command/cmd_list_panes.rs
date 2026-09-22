use crate::app::core::CoreHandle;
pub use crate::app::server_client::client;
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_target, cmdq_print_c_str,
};
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_create, format_defaults, format_expand, format_free, format_true,
};
pub use crate::mux::session::{session, sessions, sessions_RB_MINMAX, sessions_RB_NEXT};
pub use crate::mux::window::{window_pane, winlink};
use crate::mux::window::{winlinks_RB_MINMAX, winlinks_RB_NEXT};
pub use crate::platform::libc_bindings::{u_char, u_int};
use crate::ui::sort::{sort_criteria, sort_get_panes_window, sort_order, sort_order_from_string};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_list_panes_entry: cmd_entry = cmd_entry {
    name: b"list-panes\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"lsp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aF:f:O:rst:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-asr] [-F format] [-f filter] [-O order][-t target-window]\0".as_ptr()
        as *const ::core::ffi::c_char,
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
        cmd_list_panes_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_list_panes_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut s: *mut session = (*target).s;
    let mut wl: *mut winlink = (*target).wl;
    let mut order: sort_order = sort_order::SORT_ACTIVITY;
    order = sort_order_from_string(args_get(args, 'O' as u_char));
    if order.0 == sort_order::SORT_END.0 && args_has(args, 'O' as u_char) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'a' as u_char) != 0 {
        cmd_list_panes_server(io.core_handle(), self_0, item);
    } else if args_has(args, 's' as u_char) != 0 {
        cmd_list_panes_session(io.core_handle(), self_0, s, item, 1 as ::core::ffi::c_int);
    } else {
        cmd_list_panes_window(
            io.core_handle(),
            self_0,
            s,
            wl,
            item,
            0 as ::core::ffi::c_int,
        );
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_list_panes_server(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        cmd_list_panes_session(core, self_0, s, item, 2 as ::core::ffi::c_int);
        s = sessions_RB_NEXT(s);
    }
}
unsafe extern "C" fn cmd_list_panes_session(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut s: *mut session,
    mut item: *mut cmdq_item,
    mut r#type: ::core::ffi::c_int,
) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        cmd_list_panes_window(core, self_0, s, wl, item, r#type);
        wl = winlinks_RB_NEXT(wl);
    }
}
unsafe extern "C" fn cmd_list_panes_window(
    core: CoreHandle,
    mut self_0: *mut cmd,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut item: *mut cmdq_item,
    mut r#type: ::core::ffi::c_int,
) {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut c: *mut client = cmdq_get_client(item);
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut filter: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: ::core::ffi::c_int = 0;
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    template = args_get(args, 'F' as u_char);
    if template.is_null() {
        match r#type {
            0 => {
                template = b"#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}\0"
                    .as_ptr() as *const ::core::ffi::c_char;
            }
            1 => {
                template = b"#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}\0"
                    .as_ptr() as *const ::core::ffi::c_char;
            }
            2 => {
                template = b"#{session_name}:#{window_index}.#{pane_index}: [#{pane_width}x#{pane_height}#{?pane_floating_flag, #{pane_x}#,#{pane_y}#,#{pane_z}}] [history #{history_size}/#{history_limit}, #{history_bytes} bytes] #{pane_id}#{?pane_active, (active),}#{?pane_dead, (dead),}\0"
                    .as_ptr() as *const ::core::ffi::c_char;
            }
            _ => {}
        }
    }
    filter = args_get(args, 'f' as u_char);
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u_char));
    sort_crit.reversed = args_has(args, 'r' as u_char);
    l = sort_get_panes_window((*wl).window, &raw mut n, &raw mut sort_crit);
    i = 0 as u_int;
    while i < n {
        wp = *l.offset(i as isize);
        ft = format_create(
            core,
            cmdq_get_client(item),
            item,
            FORMAT_NONE,
            0 as ::core::ffi::c_int,
        );
        format_add(
            ft,
            b"line\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            n,
        );
        format_defaults(ft, c, s, wl, wp);
        if !filter.is_null() {
            expanded = format_expand(ft, filter);
            flag = format_true(expanded);
            free(expanded as *mut ::core::ffi::c_void);
        } else {
            flag = 1 as ::core::ffi::c_int;
        }
        if flag != 0 {
            line = format_expand(ft, template);
            cmdq_print_c_str(item, line);
            free(line as *mut ::core::ffi::c_void);
        }
        format_free(ft);
        i = i.wrapping_add(1);
    }
}
