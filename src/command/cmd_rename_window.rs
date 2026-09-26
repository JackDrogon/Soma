use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
use crate::app::tmux::check_name;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::free;

use crate::command::arguments::Args;
use crate::command::arguments::args_string;
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::config::options::options_set_number;
use crate::mux::window::window_set_name;
pub use crate::mux::window::winlink;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub use crate::platform::libc_bindings::u_int;
pub static cmd_rename_window_entry: cmd_entry = cmd_entry {
    name: c"rename-window",
    alias: Some(c"renamew"),
    args: args_parse {
        template: c"t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-t target-window] new-name",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Window,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: legacy_exec!(cmd_rename_window_exec),
};
unsafe extern "C" fn cmd_rename_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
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
