use crate::app::server::active_client_keys;
pub use crate::app::server_client::Client;
use crate::app::server_client::{ClientFlags, ClientView, server_client_open, server_client_set_key_table};

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::events::{Events, Notification, NotificationData};
use crate::format::FormatTree;
pub use crate::process::proc::MessageType;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd_find::find_target_bytes;
use crate::command::cmd_queue::{CmdCtx, QueueStateFlags};
use crate::config::cfg::{ConfigState, cfg_show_causes};
use crate::config::options::OptionOwner;
use crate::mux::window::window_set_active_pane;
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

use crate::process::proc::proc_get_peer_uid;

pub static cmd_attach_session_entry: CommandEntry = CommandEntry {
    name: c"attach-session",
    alias: Some(c"attach"),
    args: ArgumentParseSpec {
        template: c"c:dEf:rt:x",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dErx] [-c working-directory] [-f flags] [-t target-session]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::READ_ONLY),
    exec: cmd_attach_session_exec,
};
/// Attachment options shared by attach-session and new-session's existing-session branch.
#[derive(Clone, Copy, Default)]
pub(crate) struct AttachRequest<'a> {
    pub(crate) target: Option<&'a [u8]>,
    pub(crate) detach_others: bool,
    pub(crate) kill_others: bool,
    pub(crate) read_only: bool,
    pub(crate) cwd: Option<&'a [u8]>,
    pub(crate) keep_environment: bool,
    pub(crate) flags: Option<&'a [u8]>,
}

impl AttachRequest<'_> {
    // A separator selects a pane target; a bare name prefers an unattached session.
    fn target_kind(&self) -> (TargetKind, FindFlags) {
        if self
            .target
            .is_some_and(|target| {
                c_string_bytes(target)
                    .iter()
                    .any(|byte| matches!(byte, b':' | b'.'))
            })
        {
            (TargetKind::Pane, FindFlags::empty())
        } else {
            (TargetKind::Session, FindFlags::PREFER_UNATTACHED)
        }
    }
}

/// Attaches the command's client, preserving flag notification before the ready frame.
pub(crate) fn cmd_attach_session(ctx: &CmdCtx<'_, '_>, request: AttachRequest<'_>) -> CmdResult {
    let core = ctx.core();
    let mut current = ctx.current_target();
    if core.with_registry(|registry| {
        registry
            .first_session_key()
            .is_none()
    }) {
        ctx.error_fmt(|message| message.bytes(b"no sessions"));
        return Err(CmdError);
    }
    let Some(client_key) = ctx.client_key() else {
        return Ok(CmdFlow::Normal);
    };
    let client = ClientView::new(core, client_key);
    if client.is_nested() {
        ctx.error_fmt(|message| message.bytes(b"sessions should be nested with care, unset $TMUX to force"));
        return Err(CmdError);
    }
    let (kind, flags) = request.target_kind();
    let target_name = request
        .target
        .map(c_string_bytes);
    let target = find_target_bytes(core, ctx.item_id(), current, target_name, kind, flags)?;
    let (session_key, winlink_key, pane_keys) = core.with_registry(|registry| {
        let session = target
            .session_in(registry)
            .expect("attach target session is registered");
        let winlink = target
            .winlink_in(registry)
            .and_then(|winlink| winlink.key);
        let pane = target
            .pane_in(registry)
            .map(|pane| {
                (
                    pane.window_key()
                        .expect("attach window key"),
                    pane.model_key(),
                )
            });
        (
            session
                .key
                .expect("attach target session key"),
            winlink,
            pane,
        )
    });
    if let Some(winlink) = winlink_key {
        if let Some((window, pane)) = pane_keys {
            window_set_active_pane(core, window, pane, true);
        }
        core.sessions()
            .set_current(session_key, Some(winlink));
        if let Some((_, pane)) = pane_keys {
            current.fill_from_winlink_pane(core, winlink, pane, FindFlags::empty());
        } else {
            current.fill_from_winlink(core, winlink, FindFlags::empty());
        }
        ctx.set_current_target(current);
    }
    if let Some(cwd) = request.cwd {
        let cwd = FormatTree::expand_single(
            core,
            ctx.item_id(),
            c_string_bytes(cwd),
            Some(client_key),
            Some(session_key),
            target.winlink_key(),
            target.pane_key(),
        );
        core.with_registry_mut(|registry| {
            registry
                .session_mut(session_key)
                .expect("attach session is live")
                .cwd = Some(BString::from(c_string_bytes(&cwd)));
        });
    }
    if let Some(flags) = request.flags {
        client.set_flags(c_string_bytes(flags));
    }
    if request.read_only {
        let (read_only, peer) = client.read(|client| {
            (
                client
                    .flags
                    .contains(ClientFlags::READ_ONLY),
                client.peer_id(),
            )
        });
        if read_only {
            let peer = peer.expect("live client is missing its peer");
            let uid = core
                .server_state()
                .with_process(|process| proc_get_peer_uid(process, peer));
            if uid != nix::unistd::getuid().as_raw() {
                ctx.error_fmt(|message| message.bytes(b"client is read-only"));
                return Err(CmdError);
            }
        }
        client.update(|client| {
            client
                .flags
                .insert(ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE)
        });
    }
    let detach_other_clients = || {
        if !request.detach_others && !request.kill_others {
            return;
        }
        let message_type = if request.kill_others {
            MessageType::MSG_DETACHKILL
        } else {
            MessageType::MSG_DETACH
        };
        for key in active_client_keys(core) {
            let same_session = core.with_registry(|registry| {
                registry
                    .client(key)
                    .is_some_and(|client| client.session_key() == Some(session_key))
            });
            if key != client_key && same_session {
                crate::app::server_actions::ServerActions::new(core).detach_client(key, message_type);
            }
        }
    };
    let previous_session = client.read(Client::session_key);
    let previous_session = core.with_registry(|registry| {
        previous_session.filter(|key| {
            registry
                .session(*key)
                .is_some()
        })
    });
    client.update(|client| client.set_last_session_key(previous_session));
    let was_attached = previous_session.is_some();
    if !was_attached && let Err(cause) = server_client_open(core, client_key) {
        ctx.error_fmt(|message| {
            message.bytes(b"open terminal failed: ");
            message.bytes(&cause);
        });
        return Err(CmdError);
    }
    detach_other_clients();
    if !request.keep_environment {
        // Option lookup re-enters the registry, so update a snapshot before committing it.
        let (mut environment, client_environment) = core.with_registry(|registry| {
            let session = registry
                .session(session_key)
                .expect("attach session is live");
            let client = registry
                .client(client_key)
                .expect("attach client is live");
            (
                session
                    .environ
                    .clone(),
                client
                    .environ
                    .clone(),
            )
        });
        environment.update_from(core.options(OptionOwner::Session(session_key)), &client_environment);
        core.with_registry_mut(|registry| {
            registry
                .session_mut(session_key)
                .expect("attach session is live")
                .environ = environment;
        });
    }
    client.set_session(Some(session_key));
    if !was_attached
        || !ctx
            .flags()
            .contains(QueueStateFlags::REPEAT)
    {
        server_client_set_key_table(core, client_key, None);
    }
    if !was_attached {
        if !client.read(|client| {
            client
                .flags
                .contains(ClientFlags::CONTROL)
        }) {
            let _ = client.send(MessageType::MSG_READY, &[]);
        }
        Events::new(core).fire(Notification::ClientAttached(NotificationData::for_client(core, client_key)));
        client.update(|client| {
            client
                .flags
                .insert(ClientFlags::ATTACHED)
        });
    }
    if core.with_config_state(ConfigState::is_finished) {
        cfg_show_causes(core, Some(session_key));
    }
    Ok(CmdFlow::Normal)
}
fn cmd_attach_session_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    cmd_attach_session(
        ctx,
        AttachRequest {
            target: arguments
                .get(b't')
                .map(AsRef::as_ref),
            detach_others: arguments.flag_count(b'd') != 0,
            kill_others: arguments.flag_count(b'x') != 0,
            read_only: arguments.flag_count(b'r') != 0,
            cwd: arguments
                .get(b'c')
                .map(AsRef::as_ref),
            keep_environment: arguments.flag_count(b'E') != 0,
            flags: arguments
                .get(b'f')
                .map(AsRef::as_ref),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Given raw targets, when selecting their kind, then only a separator before NUL selects a pane.
    #[test]
    fn target_kind_follows_the_separator_rule() {
        // Given
        let cases: [(Option<&[u8]>, TargetKind, FindFlags); 9] = [
            (Some(b"s:1"), TargetKind::Pane, FindFlags::empty()),
            (Some(b"s.1"), TargetKind::Pane, FindFlags::empty()),
            (Some(b":"), TargetKind::Pane, FindFlags::empty()),
            (Some(b"s"), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (None, TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (Some(b""), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (Some(b"s\0:1"), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
            (Some(b"\xff:1"), TargetKind::Pane, FindFlags::empty()),
            (Some(b"\xff"), TargetKind::Session, FindFlags::PREFER_UNATTACHED),
        ];
        for (target, kind, flags) in cases {
            let request = AttachRequest {
                target,
                ..Default::default()
            };
            // When / Then
            assert_eq!(request.target_kind(), (kind, flags), "target {target:?}");
        }
    }
}
