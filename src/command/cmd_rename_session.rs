use crate::app::server_fn::server_status_session;
use crate::app::tmux::{check_name, clean_name};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::cmd_find_from_session;
use crate::events::{Notification, NotificationData, events_fire};
use crate::format::format_single_from_target;
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
pub use crate::mux::session::Session;
use crate::mux::session::{session_find, sessions_insert, sessions_remove};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_rename_session_entry: CommandEntry = CommandEntry {
    name: c"rename-session",
    alias: Some(c"rename"),
    args: ArgumentParseSpec {
        template: c"t:",
        lower: 1,
        upper: 1,
        cb: None,
    },
    usage: c"[-t target-session] new-name",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::empty(),
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_rename_session_exec,
};
unsafe fn cmd_rename_session_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let target = ctx.target();
    let mut s: *mut Session = target.session();
    let mut event_target = FindState::default();
    let expanded = format_single_from_target(
        ctx.core_handle(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("rename-session requires a name"),
    );
    if !check_name(&expanded) {
        ctx.error_fmt(|message| {
            message.bytes(b"invalid session name: ");
            message.bytes(&expanded);
        });
        return Err(CmdError);
    }
    let new_name = clean_name(&expanded, false).expect("validated session name must be cleanable");
    let new_name = c_string_bytes(&new_name);
    if new_name
        == (*s)
            .name
            .as_slice()
    {
        return Ok(CmdFlow::Normal);
    }
    if !session_find(ctx.core(), new_name).is_null() {
        ctx.error_fmt(|message| {
            message.bytes(b"duplicate session: ");
            message.bytes(new_name);
        });
        return Err(CmdError);
    }
    let mut event = NotificationData::new();
    cmd_find_from_session(&mut event_target, s, FindFlags::empty());
    event.set_target(&event_target);
    // SAFETY: the newly created payload and target session remain live until events_fire consumes the payload.
    let payload = &mut *event;
    payload.set_session(b"session", &*s);
    payload.set(
        b"old_name",
        (*s).name
            .as_slice(),
    );
    payload.set(b"new_name", new_name);
    sessions_remove(s);
    (*s).name = BString::from(new_name);
    sessions_insert(s);
    server_status_session(s);
    events_fire(Notification::SessionRenamed(event));
    Ok(CmdFlow::Normal)
}
