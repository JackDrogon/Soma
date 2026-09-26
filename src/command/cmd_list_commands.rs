pub use crate::app::server_client::client;
use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_string};
use crate::command::cmd::{CMD_TABLE, cmd_find, cmd_get_args};
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_print_c_str};
pub use crate::format::format_tree;
use crate::format::{format_add, format_create, format_defaults, format_expand, format_free};
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::cmd_entry_flag;

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
use crate::platform::libc_bindings::free;
pub use crate::platform::libc_bindings::{u_char, u_int};
use std::ffi::CStr;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const LIST_COMMANDS_TEMPLATE: [::core::ffi::c_char; 91] = unsafe {
    ::core::mem::transmute::<[u8; 91], [::core::ffi::c_char; 91]>(
        *b"#{command_list_name}#{?command_list_alias, (#{command_list_alias}),} #{command_list_usage}\0",
    )
};
pub static cmd_list_commands_entry: cmd_entry = cmd_entry {
    name: c"list-commands",
    alias: Some(c"lscm"),
    args: args_parse {
        template: c"F:",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-F format] [command]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::AFTER_HOOK),
    exec: legacy_exec!(cmd_list_commands),
};
unsafe extern "C" fn cmd_list_single_command(
    mut entry: *const cmd_entry,
    mut ft: *mut format_tree,
    mut template: *const ::core::ffi::c_char,
    mut item: *mut cmdq_item,
) {
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    format_add(ft, c"command_list_name".as_ptr(), |value| {
        value.c_str(
            (*entry)
                .name
                .as_ptr(),
        )
    });
    s = (*entry)
        .alias
        .unwrap_or(c"")
        .as_ptr();
    format_add(ft, c"command_list_alias".as_ptr(), |value| value.c_str(s));
    s = (*entry)
        .usage
        .as_ptr();
    format_add(ft, c"command_list_usage".as_ptr(), |value| value.c_str(s));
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
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut command: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    template = args_get(args, 'F' as u_char);
    if template.is_null() {
        template = LIST_COMMANDS_TEMPLATE.as_ptr();
    }
    ft = format_create(io.core_handle(), cmdq_get_client(item), item, FORMAT_NONE, 0 as ::core::ffi::c_int);
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    command = args_string(args, 0 as u_int);
    if command.is_null() {
        for entry in CMD_TABLE {
            cmd_list_single_command(entry, ft, template, item);
        }
    } else {
        match cmd_find(CStr::from_ptr(command).to_bytes()) {
            Ok(entry) => cmd_list_single_command(entry, ft, template, item),
            Err(cause) => {
                cmdq_error_fmt(item, |message| message.bytes(&cause));
                format_free(ft);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }
    format_free(ft);
    return cmd_retval::CMD_RETURN_NORMAL;
}
