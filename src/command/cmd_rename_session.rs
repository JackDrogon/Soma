use crate::app::server_fn::server_status_session;
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::args_string;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::events::events_fire;
use crate::events::payload::{
    event_payload_create, event_payload_set_session, event_payload_set_string,
    event_payload_set_target,
};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::{free, strcmp};

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::session::session;
use crate::mux::session::{session_find, sessions, sessions_RB_INSERT, sessions_RB_REMOVE};
pub use crate::mux::window::{window, window_pane, winlink};

pub use crate::events::payload::event_payload;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

pub use crate::platform::libc_bindings::u_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_rename_session_entry: cmd_entry = cmd_entry {
    name: b"rename-session\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"rename\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-t target-session] new-name\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_rename_session_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_rename_session_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut s: *mut session = (*target).s;
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut newname: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    tmp = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u_int));
    if check_name(tmp) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid session name: ");
            message.c_str(tmp);
        });
        free(tmp as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    newname = clean_name(tmp, 0 as ::core::ffi::c_int);
    free(tmp as *mut ::core::ffi::c_void);
    if strcmp(newname, (*s).name) == 0 as ::core::ffi::c_int {
        free(newname as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if !session_find(newname).is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"duplicate session: ");
            message.c_str(newname);
        });
        free(newname as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    ep = event_payload_create();
    cmd_find_from_session(&raw mut fs, s, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    event_payload_set_string(
        ep,
        b"old_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        (*s).name,
    );
    event_payload_set_string(
        ep,
        b"new_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        newname,
    );
    sessions_RB_REMOVE(&raw mut sessions, s);
    free((*s).name as *mut ::core::ffi::c_void);
    (*s).name = newname;
    sessions_RB_INSERT(&raw mut sessions, s);
    server_status_session(s);
    events_fire(
        b"session-renamed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
    return cmd_retval::CMD_RETURN_NORMAL;
}
