use crate::app::server_fn::server_status_session;
use crate::app::tmux::{check_name, clean_name};
use crate::command::arguments::args_string;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::events::events_fire;
use crate::events::payload::{
    event_payload_create, event_payload_set_session, event_payload_set_string, event_payload_set_target,
};
use crate::format::format_single_from_target;
use crate::platform::libc_bindings::free;
use std::ffi::CStr;
use std::ptr;

use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::session::session;
use crate::mux::session::{session_find, sessions_insert, sessions_remove};

pub use crate::events::payload::event_payload;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_rename_session_entry: cmd_entry = cmd_entry {
    name: c"rename-session",
    alias: Some(c"rename"),
    args: args_parse {
        template: c"t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-t target-session] new-name",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_rename_session_exec,
};
unsafe fn cmd_rename_session_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut event_target = cmd_find_state::default();
    let mut newname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut tmp: *mut ::core::ffi::c_char = ptr::null_mut();
    tmp = format_single_from_target(io.core_handle(), item, args_string(args, 0 as u32));
    if check_name(tmp) == 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid session name: ");
            message.c_str(tmp);
        });
        free(tmp as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    newname = clean_name(tmp, 0 as i32);
    free(tmp as *mut ::core::ffi::c_void);
    if CStr::from_ptr(newname)
        == (*s)
            .name
            .as_c_str()
    {
        free(newname as *mut ::core::ffi::c_void);
        return Ok(CmdFlow::Normal);
    }
    if !session_find(newname).is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"duplicate session: ");
            message.c_str(newname);
        });
        free(newname as *mut ::core::ffi::c_void);
        return Err(CmdError);
    }
    ep = event_payload_create();
    cmd_find_from_session(&mut event_target, s, FindFlags::empty());
    event_payload_set_target(ep, &event_target);
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    event_payload_set_string(ep, c"old_name".as_ptr(), |value| {
        value.c_str(
            (*s).name
                .as_ptr(),
        )
    });
    event_payload_set_string(ep, c"new_name".as_ptr(), |value| value.c_str(newname));
    sessions_remove(s);
    (*s).name = CStr::from_ptr(newname).to_owned();
    free(newname.cast());
    sessions_insert(s);
    server_status_session(s);
    events_fire(b"session-renamed\0".as_ptr() as *const ::core::ffi::c_char, ep);
    Ok(CmdFlow::Normal)
}
