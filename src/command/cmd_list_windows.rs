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
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
pub use crate::platform::libc_bindings::{u_char, u_int};
use crate::ui::sort::{
    sort_criteria, sort_get_winlinks, sort_get_winlinks_session, sort_order, sort_order_from_string,
};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const LIST_WINDOWS_WITH_SESSION_TEMPLATE: [::core::ffi::c_char; 127] = unsafe {
    ::core::mem::transmute::<
        [u8; 127],
        [::core::ffi::c_char; 127],
    >(
        *b"#{session_name}:#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] \0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_list_windows_entry: cmd_entry = cmd_entry {
    name: b"list-windows\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"lsw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aF:f:O:rt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-ar] [-F format] [-f filter] [-O order][-t target-session]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_SESSION,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_list_windows_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_list_windows_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut c: *mut client = cmdq_get_client(item);
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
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
    filter = args_get(args, 'f' as u_char);
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u_char));
    if sort_crit.order.0 == sort_order::SORT_END.0 && args_has(args, 'O' as u_char) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    sort_crit.reversed = args_has(args, 'r' as u_char);
    if args_has(args, 'a' as u_char) != 0 {
        l = sort_get_winlinks(&raw mut n, &raw mut sort_crit);
        if template.is_null() {
            template = LIST_WINDOWS_WITH_SESSION_TEMPLATE.as_ptr();
        }
    } else {
        l = sort_get_winlinks_session((*target).s, &raw mut n, &raw mut sort_crit);
        if template.is_null() {
            template = b"#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] [layout #{window_layout}] #{window_id}#{?window_active, (active),}\0"
            .as_ptr() as *const ::core::ffi::c_char;
        }
    }
    i = 0 as u_int;
    while i < n {
        wl = *l.offset(i as isize);
        s = (*wl).session as *mut session;
        ft = format_create(
            io.core_handle(),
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
        format_defaults(ft, c, s, wl, ::core::ptr::null_mut::<window_pane>());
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
    return cmd_retval::CMD_RETURN_NORMAL;
}
