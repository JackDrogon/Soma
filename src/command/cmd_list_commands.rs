pub use crate::app::server_client::client;
pub use crate::command::arguments::args;
use crate::command::arguments::{args_get, args_string};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_find, cmd_get_args, cmd_table};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_print_c_str};
pub use crate::format::format_tree;
use crate::format::{format_add, format_create, format_defaults, format_expand, format_free};
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{u_char, u_int};
pub const CMD_STARTSERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const LIST_COMMANDS_TEMPLATE: [::core::ffi::c_char; 91] = unsafe {
    ::core::mem::transmute::<
        [u8; 91],
        [::core::ffi::c_char; 91],
    >(
        *b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}\0",
    )
};
#[unsafe(no_mangle)]
pub static mut cmd_list_commands_entry: cmd_entry = cmd_entry {
    name: b"list-commands\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"lscm\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"F:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-F format] [command]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_STARTSERVER | CMD_AFTERHOOK,
    exec: Some(
        cmd_list_commands
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_list_single_command(
    mut entry: *const cmd_entry,
    mut ft: *mut format_tree,
    mut template: *const ::core::ffi::c_char,
    mut item: *mut cmdq_item,
) {
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    format_add(
        ft,
        b"command_list_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        (*entry).name,
    );
    if !(*entry).alias.is_null() {
        s = (*entry).alias;
    } else {
        s = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    format_add(
        ft,
        b"command_list_alias\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    if !(*entry).usage.is_null() {
        s = (*entry).usage;
    } else {
        s = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    format_add(
        ft,
        b"command_list_usage\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    line = format_expand(ft, template);
    if *line as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        cmdq_print_c_str(item, line);
    }
    free(line as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_list_commands(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut entryp: *mut *const cmd_entry = ::core::ptr::null_mut::<*const cmd_entry>();
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut command: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    template = args_get(args, 'F' as u_char);
    if template.is_null() {
        template = LIST_COMMANDS_TEMPLATE.as_ptr();
    }
    ft = format_create(
        io.core_handle(),
        cmdq_get_client(item),
        item,
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    command = args_string(args, 0 as u_int);
    if command.is_null() {
        entryp = &raw mut cmd_table as *mut *const cmd_entry;
        while !(*entryp).is_null() {
            cmd_list_single_command(*entryp, ft, template, item);
            entryp = entryp.offset(1);
        }
    } else {
        entry = cmd_find(command, &raw mut cause);
        if !entry.is_null() {
            cmd_list_single_command(entry, ft, template, item);
        } else {
            cmdq_error_fmt(item, |message| message.c_str(cause));
            free(cause as *mut ::core::ffi::c_void);
            format_free(ft);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    format_free(ft);
    return cmd_retval::CMD_RETURN_NORMAL;
}
