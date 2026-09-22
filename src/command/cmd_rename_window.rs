use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
use crate::app::tmux::check_name;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::free;

pub use crate::command::arguments::args;
use crate::command::arguments::args_string;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::config::options::options_set_number;
use crate::mux::window::window_set_name;
pub use crate::mux::window::winlink;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::u_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_rename_window_entry: cmd_entry = cmd_entry {
    name: b"rename-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"renamew\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-t target-window] new-name\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_rename_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_rename_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wl: *mut winlink = (*target).wl;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    name = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    if check_name(name) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid window name: ");
            message.c_str(name);
        });
        free(name as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    window_set_name((*wl).window, name, 0 as ::core::ffi::c_int);
    options_set_number(
        (*(*wl).window).options,
        b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_longlong,
    );
    free(name as *mut ::core::ffi::c_void);
    server_redraw_window_borders((*wl).window);
    server_status_window((*wl).window);
    return cmd_retval::CMD_RETURN_NORMAL;
}
