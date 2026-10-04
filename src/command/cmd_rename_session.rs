use crate::app::server_actions::ServerActions;
use crate::app::tmux::{check_name, clean_name};
pub use crate::command::cmd_find::FindState;
use crate::error::{Error, MuxError};
use crate::events::{Events, Notification, NotificationData};
use crate::format::format_single_from_target;
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

use crate::command::cmd::{CmdFlow, CmdResult, Command};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_RENAME_SESSION_ENTRY: CommandEntry = CommandEntry {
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
fn cmd_rename_session_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let mut event_target = FindState::default();
    let expanded = format_single_from_target(
        ctx.core(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("rename-session requires a name"),
    );
    if !check_name(&expanded) {
        let error = Error::from(MuxError::SessionNameInvalid {
            name: expanded,
        });
        ctx.report(&error);
        return Err(error);
    }
    let new_name = clean_name(core.utf8(), &expanded, false).expect("validated session name must be cleanable");
    let new_name = c_string_bytes(&new_name);
    let old_name = core.with_registry(|registry| {
        registry
            .session(session_key)
            .expect("renamed session is registered")
            .name()
            .to_owned()
    });
    if new_name == old_name.as_slice() {
        return Ok(CmdFlow::Normal);
    }
    if ctx
        .core()
        .sessions()
        .find(new_name)
        .is_some()
    {
        let error = Error::from(MuxError::SessionDuplicate {
            name: BString::from(new_name),
        });
        ctx.report(&error);
        return Err(error);
    }
    let mut event = NotificationData::new();
    event_target.fill_from_session(core, session_key, FindFlags::empty());
    event.set_target_keys(core, &event_target);
    event.set_session_key(core, b"session", session_key);
    event.set(b"old_name", &old_name);
    event.set(b"new_name", new_name);
    ctx.core()
        .with_registry_mut(|registry| {
            registry.detach_session_indices(session_key);
            registry
                .session_mut(session_key)
                .expect("renamed session is registered")
                .rename(BString::from(new_name));
            registry.index_session(session_key);
        });
    ServerActions::new(ctx.core()).status_session(session_key);
    Events::new(core).fire(Notification::SessionRenamed(event));
    Ok(CmdFlow::Normal)
}
