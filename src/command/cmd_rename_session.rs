use crate::app::server_fn::server_status_session;
use crate::app::tmux::{check_name_bytes, clean_name_bytes};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_find::cmd_find_from_session;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target};
use crate::events::events_fire;
use crate::events::payload::{event_payload_create, event_payload_set_target};
use crate::format::format_single_from_target_bytes;
use crate::platform::bytes::build_c_string_or_fatal;
use std::ptr;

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
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = cmdq_get_target(item);
    let mut s: *mut session = target.session();
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut event_target = cmd_find_state::default();
    let expanded = format_single_from_target_bytes(
        io.core_handle(),
        item,
        arguments
            .string(0)
            .expect("rename-session requires a name"),
    );
    if !check_name_bytes(&expanded) {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"invalid session name: ");
            message.bytes(&expanded);
        });
        return Err(CmdError);
    }
    let new_name = clean_name_bytes(&expanded, false).expect("validated session name must be cleanable");
    if new_name.as_slice()
        == (*s)
            .name
            .as_bytes()
    {
        return Ok(CmdFlow::Normal);
    }
    if !session_find(build_c_string_or_fatal(|output| output.bytes(&new_name)).as_ptr()).is_null() {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"duplicate session: ");
            message.bytes(&new_name);
        });
        return Err(CmdError);
    }
    ep = event_payload_create();
    cmd_find_from_session(&mut event_target, s, FindFlags::empty());
    event_payload_set_target(ep, &event_target);
    // SAFETY: the newly created payload and target session remain live until events_fire consumes the payload.
    let payload = &mut *ep;
    payload.set_session(b"session", &*s);
    payload.set(
        b"old_name",
        (*s).name
            .as_bytes(),
    );
    payload.set(b"new_name", &new_name);
    sessions_remove(s);
    (*s).name = build_c_string_or_fatal(|output| output.bytes(&new_name));
    sessions_insert(s);
    server_status_session(s);
    events_fire(b"session-renamed\0".as_ptr() as *const ::core::ffi::c_char, ep);
    Ok(CmdFlow::Normal)
}
