pub use crate::app::server_client::client;
use crate::app::server_fn::server_redraw_session;
pub use crate::command::arguments::args;
use crate::command::arguments::args_has;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_entry};
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_error_fmt, cmdq_get_client, cmdq_get_current, cmdq_get_target, cmdq_insert_hook,
};
use crate::mux::resize::recalculate_sizes;
pub use crate::mux::session::session;
use crate::mux::session::{session_last, session_next, session_previous, session_select};
pub use crate::mux::window::winlink;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::u_char;
pub const CMD_TARGET_SESSION_USAGE: [::core::ffi::c_char; 20] = unsafe {
    ::core::mem::transmute::<[u8; 20], [::core::ffi::c_char; 20]>(*b"[-t target-session]\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_select_window_entry: cmd_entry = cmd_entry {
    name: b"select-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"selectw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"lnpTt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-lnpT] [-t target-window]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_select_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_next_window_entry: cmd_entry = cmd_entry {
    name: b"next-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"next\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"at:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-a] [-t target-session]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_select_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_previous_window_entry: cmd_entry = cmd_entry {
    name: b"previous-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"prev\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"at:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-a] [-t target-session]\0".as_ptr() as *const ::core::ffi::c_char,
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_select_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_last_window_entry: cmd_entry = cmd_entry {
    name: b"last-window\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"last\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: CMD_TARGET_SESSION_USAGE.as_ptr(),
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_select_window_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_select_window_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut c: *mut client = cmdq_get_client(item);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wl: *mut winlink = (*target).wl;
    let mut s: *mut session = (*target).s;
    let mut next: ::core::ffi::c_int = 0;
    let mut previous: ::core::ffi::c_int = 0;
    let mut last: ::core::ffi::c_int = 0;
    let mut activity: ::core::ffi::c_int = 0;
    next = (cmd_get_entry(self_0) == &raw const cmd_next_window_entry) as ::core::ffi::c_int;
    if args_has(args, 'n' as u_char) != 0 {
        next = 1 as ::core::ffi::c_int;
    }
    previous =
        (cmd_get_entry(self_0) == &raw const cmd_previous_window_entry) as ::core::ffi::c_int;
    if args_has(args, 'p' as u_char) != 0 {
        previous = 1 as ::core::ffi::c_int;
    }
    last = (cmd_get_entry(self_0) == &raw const cmd_last_window_entry) as ::core::ffi::c_int;
    if args_has(args, 'l' as u_char) != 0 {
        last = 1 as ::core::ffi::c_int;
    }
    if next != 0 || previous != 0 || last != 0 {
        activity = args_has(args, 'a' as u_char);
        if next != 0 {
            if session_next(s, activity) != 0 as ::core::ffi::c_int {
                cmdq_error_fmt(item, |message| message.bytes(b"no next window"));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else if previous != 0 {
            if session_previous(s, activity) != 0 as ::core::ffi::c_int {
                cmdq_error_fmt(item, |message| message.bytes(b"no previous window"));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else if session_last(s) != 0 as ::core::ffi::c_int {
            cmdq_error_fmt(item, |message| message.bytes(b"no last window"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        cmd_find_from_session(current, s, 0 as ::core::ffi::c_int);
        server_redraw_session(s);
        cmdq_insert_hook(
            s,
            item,
            current,
            b"after-select-window\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        if args_has(args, 'T' as u_char) != 0 && wl == (*s).curw {
            if session_last(s) != 0 as ::core::ffi::c_int {
                cmdq_error_fmt(item, |message| message.bytes(b"no last window"));
                return cmd_retval(-1 as ::core::ffi::c_int);
            }
            if (*current).s == s {
                cmd_find_from_session(current, s, 0 as ::core::ffi::c_int);
            }
            server_redraw_session(s);
        } else if session_select(s, (*wl).idx) == 0 as ::core::ffi::c_int {
            cmd_find_from_session(current, s, 0 as ::core::ffi::c_int);
            server_redraw_session(s);
        }
        cmdq_insert_hook(
            s,
            item,
            current,
            b"after-select-window\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !c.is_null() && !(*c).session.is_null() {
        (*(*(*s).curw).window).latest = c as *mut ::core::ffi::c_void;
    }
    recalculate_sizes();
    return cmd_retval::CMD_RETURN_NORMAL;
}
