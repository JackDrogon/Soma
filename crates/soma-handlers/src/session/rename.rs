use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::FindState;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::expander::format_single_from_target;
use soma_kernel::error::{Error, MuxError};
use soma_kernel::name::check_name;
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_language::command::Command;
use soma_mux::session::sessions::Sessions;
use soma_platform::text_diagnostics::clean_name;
use soma_server::event_dispatch;
use soma_server::server_actions::ServerActions;
use soma_text::c_string::c_string_bytes;

pub(crate) const CMD_RENAME_SESSION_EXEC: CmdExec = cmd_rename_session_exec;
/// Executes `rename-session`, port of `cmd_rename_session_exec()` in `cmd-rename-session.c`.
/// Expands/validates the new name for `-t`, rejects duplicates, reindexes the renamed session, then
/// updates status and emits old/new-name notification. An unchanged cleaned name does nothing.
fn cmd_rename_session_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target = ctx.target();
    let session_key = target
        .session_key()
        .expect("resolved target has a session");
    let mut event_target = FindState::default();
    let expanded = format_single_from_target(
        command_pack.formats(),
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
    let new_name = clean_name(
        command_pack
            .mux()
            .widths(),
        &expanded,
        false,
    )
    .expect("validated session name must be cleanable");
    let new_name = c_string_bytes(&new_name);
    let old_name = command_pack
        .mux()
        .with_registry(|registry| {
            registry
                .session(session_key)
                .expect("renamed session is registered")
                .name()
                .to_owned()
        });
    if new_name == old_name.as_slice() {
        return Ok(QueueFlow::Normal);
    }
    if Sessions::new(command_pack.mux())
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
    command_pack
        .mux()
        .with_registry(|registry| event_target.fill_from_session(registry, session_key, FindFlags::empty()));
    event.set_target_keys(command_pack.mux(), event_target.snapshot());
    event.set_session_key(command_pack.mux(), b"session", session_key);
    event.set(b"old_name", &old_name);
    event.set(b"new_name", new_name);
    command_pack
        .mux()
        .with_registry_mut(|registry| {
            registry.detach_session_indices(session_key);
            registry
                .session_mut(session_key)
                .expect("renamed session is registered")
                .rename(BString::from(new_name));
            registry.index_session(session_key);
        });
    ServerActions::new(command_pack.server()).status_session(session_key);
    event_dispatch::fire(command_pack.server(), Notification::SessionRenamed(event));
    Ok(QueueFlow::Normal)
}
