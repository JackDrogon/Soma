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
use crate::ui::sort::{sort_criteria, sort_get_clients, sort_order, sort_order_from_string};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_READONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const LIST_CLIENTS_TEMPLATE: [::core::ffi::c_char; 225] = unsafe {
    ::core::mem::transmute::<
        [u8; 225],
        [::core::ffi::c_char; 225],
    >(
        *b"#{client_name}: #{session_name} [#{client_width}x#{client_height} #{client_termname}] #{?#{!=:#{client_uid},#{uid}},[user #{?client_user,#{client_user},#{client_uid},}] ,}#{?client_flags,(,}#{client_flags}#{?client_flags,),}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_list_clients_entry: cmd_entry = cmd_entry {
    name: b"list-clients\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"lsc\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"F:f:O:rt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-F format] [-f filter] [-O order][-t target-session]\0".as_ptr()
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
    flags: CMD_READONLY | CMD_AFTERHOOK,
    exec: Some(
        cmd_list_clients_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_list_clients_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut l: *mut *mut client = ::core::ptr::null_mut::<*mut client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut filter: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: ::core::ffi::c_int = 0;
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    if args_has(args, 't' as u_char) != 0 {
        s = (*target).s;
    } else {
        s = ::core::ptr::null_mut::<session>();
    }
    template = args_get(args, 'F' as u_char);
    if template.is_null() {
        template = LIST_CLIENTS_TEMPLATE.as_ptr();
    }
    filter = args_get(args, 'f' as u_char);
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u_char));
    if sort_crit.order.0 == sort_order::SORT_END.0 && args_has(args, 'O' as u_char) != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    sort_crit.reversed = args_has(args, 'r' as u_char);
    l = sort_get_clients(&raw mut n, &raw mut sort_crit);
    i = 0 as u_int;
    while i < n {
        if !((**l.offset(i as isize)).session.is_null()
            || !s.is_null() && s != (**l.offset(i as isize)).session)
        {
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
                i,
            );
            format_defaults(
                ft,
                *l.offset(i as isize),
                ::core::ptr::null_mut::<session>(),
                ::core::ptr::null_mut::<winlink>(),
                ::core::ptr::null_mut::<window_pane>(),
            );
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
        }
        i = i.wrapping_add(1);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
