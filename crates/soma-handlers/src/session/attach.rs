use bstr::BString;
use rustix::process;
use soma_client::client::Client;
use soma_client::client_view::ClientView;
use soma_client::exit_reply::DetachMode;
use soma_command::command_borrow;
use soma_command::configuration::causes::cfg_show_causes;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::{FindState, find_target_bytes};
use soma_config::environment::{UPDATE_ENVIRONMENT, update_environment};
use soma_config::options::option_owner::OptionOwner;
use soma_events::payload::notification::Notification;
use soma_events::payload::notification_data::NotificationData;
use soma_format::format_tree::FormatTree;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, CommandError, Error, Result, TtyError};
use soma_kernel::model_key::{ClientKey, SessionKey};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_language::command::Command;
use soma_mux::window::windows::Windows;
use soma_queue::queue_state::QueueStateFlags;
use soma_server::client_session::set_client_session;
use soma_server::server_actions::ServerActions;
use soma_server::{client_flags, client_terminal, event_dispatch, pane_selection, session_links};
use soma_text::c_string::c_string_bytes;

use super::attach_request::AttachRequest;

pub(crate) const CMD_ATTACH_SESSION_EXEC: CmdExec = cmd_attach_session_exec;
/// Attaches the command's client, preserving flag notification before the ready frame.
/// Ports `cmd_attach_session()` from `cmd-attach-session.c`: resolves/updates selection, cwd, flags,
/// environment, and optional detachment of peers before readiness and client-attached notification.
/// Reports no sessions, nested/read-only clients, and terminal-open failures; propagates target errors.
/// # Panics
/// Panics if a resolved session, link, pane or attaching client is no longer registered.
/// # Errors
/// Reports absent sessions, nested/read-only clients and terminal-open failures; propagates lookup failures.
pub(crate) fn cmd_attach_session(ctx: &CmdCtx<'_, '_>, request: AttachRequest<'_>) -> CmdResult {
    // Step 1: resolve and select the requested target before changing client flags or attachment.
    let command = ctx.command_borrow();
    let mut current = ctx.current_target();
    if command
        .mux()
        .with_registry(|registry| {
            registry
                .first_session_key()
                .is_none()
        })
    {
        let error = Error::from(CommandError::TargetNoSessions);
        ctx.report(&error);
        return Err(error);
    }
    let Some(client_key) = ctx.client_key() else {
        return Ok(QueueFlow::Normal);
    };
    let client = ClientView::new(command.clients(), client_key);
    if client.is_nested() {
        let error = Error::from(ClientError::ConnectionNested);
        ctx.report(&error);
        return Err(error);
    }
    let (kind, flags) = request.target_kind();
    let target_name = request
        .target
        .map(c_string_bytes);
    let target = find_target_bytes(command, ctx.item_id(), current, target_name, kind, flags)?;
    let session_key = select_attach_target(ctx, &target, &mut current);
    // Step 2: apply cwd/flags before opening the terminal; refusals leave earlier selection intact.
    prepare_attach_client(ctx, &request, &target, session_key, client_key)?;
    let previous_session = client.read(Client::session_key);
    let previous_session = command
        .mux()
        .with_registry(|registry| {
            previous_session.filter(|key| {
                registry
                    .session(*key)
                    .is_some()
            })
        });
    client.update(|client| client.set_last_session_key(previous_session));
    let was_attached = previous_session.is_some();
    if !was_attached && let Err(cause) = client_terminal::open(command.server(), client_key) {
        let error = Error::from(TtyError::TerminalOpen {
            cause: Box::new(cause),
        });
        ctx.report(&error);
        return Err(error);
    }
    detach_attach_peers(ctx, &request, session_key, client_key);
    // Step 3: inherit the environment before attachment, readiness and client-attached notification.
    if !request.keep_environment {
        inherit_attach_environment(ctx, session_key, client_key);
    }
    set_client_session(command.server(), client_key, Some(session_key));
    if !was_attached
        || !ctx
            .flags()
            .contains(QueueStateFlags::REPEAT)
    {
        client.set_key_table(None);
    }
    if !was_attached {
        publish_attached_client(command, &client, client_key);
    }
    if command
        .clients()
        .config()
        .is_finished()
    {
        cfg_show_causes(command, Some(session_key));
    }
    Ok(QueueFlow::Normal)
}

/// Sends readiness before the first attachment notification, then marks the client attached.
fn publish_attached_client(
    command: command_borrow::CommandBorrow<'_>,
    client: &ClientView<'_>,
    client_key: ClientKey,
) {
    if !client.read(|client| {
        client
            .flags()
            .contains(ClientFlags::CONTROL)
    }) {
        let _ = client.send_ready();
    }
    let target = client.notification_target();
    event_dispatch::fire(
        command.server(),
        Notification::ClientAttached(NotificationData::for_client(
            command
                .server()
                .control()
                .events(),
            client_key,
            target,
        )),
    );
    client.update(|client| client.mark_attached(true));
}

/// Applies the resolved window/pane selection section of `cmd_attach_session()` before client changes.
/// Updates queue current only when a winlink was resolved; returns the target session identity.
/// # Panics
/// Panics if the resolved session or pane window is not registered.
fn select_attach_target(ctx: &CmdCtx<'_, '_>, target: &FindState, current: &mut FindState) -> SessionKey {
    let command = ctx.command_borrow();
    let (session_key, winlink_key, pane_keys) = command
        .mux()
        .with_registry(|registry| {
            let session = target
                .session_in(registry)
                .expect("attach target session is registered");
            let winlink = target
                .winlink_in(registry)
                .and_then(|winlink| winlink.key());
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
                    .key()
                    .expect("attach target session key"),
                winlink,
                pane,
            )
        });
    if let Some(winlink) = winlink_key {
        if let Some((window, pane)) = pane_keys {
            Windows::new(command.mux()).redraw_active_switch(window, pane);
            pane_selection::set_active_pane(command.server(), window, pane, true);
        }
        session_links::set_current(command.server(), session_key, Some(winlink));
        if let Some((_, pane)) = pane_keys {
            command
                .mux()
                .with_registry(|registry| {
                    current.fill_from_winlink_pane(registry, winlink, pane, FindFlags::empty())
                });
        } else {
            command
                .mux()
                .with_registry(|registry| current.fill_from_winlink(registry, winlink, FindFlags::empty()));
        }
        ctx.set_current_target(*current);
    }
    session_key
}

/// Applies cwd and client flag changes from `cmd_attach_session()` after target selection.
/// Cwd expansion may re-enter state; its borrow ends before flag notification or read-only reporting.
/// # Panics
/// Panics if the selected session or invoking client is absent.
/// # Errors
/// Reports and returns read-only refusal after earlier cwd and flag effects have already committed.
fn prepare_attach_client(
    ctx: &CmdCtx<'_, '_>,
    request: &AttachRequest<'_>,
    target: &FindState,
    session_key: SessionKey,
    client_key: ClientKey,
) -> Result<()> {
    let command = ctx.command_borrow();
    let client = ClientView::new(command.clients(), client_key);
    if let Some(cwd) = request.cwd {
        let cwd = FormatTree::expand_single(
            command.formats(),
            ctx.item_id(),
            c_string_bytes(cwd),
            Some(client_key),
            Some(session_key),
            target.winlink_key(),
            target.pane_key(),
        );
        command
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(session_key)
                    .expect("attach session is live")
                    .set_cwd(BString::from(c_string_bytes(&cwd)));
            });
    }
    if let Some(flags) = request.flags {
        client_flags::set_flags(command.server(), client_key, c_string_bytes(flags));
    }
    if request.read_only {
        let (read_only, uid) = client.read(|client| {
            (
                client
                    .flags()
                    .contains(ClientFlags::READ_ONLY),
                client.peer_uid(),
            )
        });
        if read_only && uid != process::getuid().as_raw() {
            let error = Error::from(ClientError::ConnectionReadOnly);
            ctx.report(&error);
            return Err(error);
        }
        client.update(|client| {
            client.apply_flags(ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE, ClientFlags::empty())
        });
    }
    Ok(())
}

/// Detaches other clients in `cmd_attach_session()` only after a new client's terminal opened.
/// Visits active clients in server order and rechecks session membership before each detach.
fn detach_attach_peers(
    ctx: &CmdCtx<'_, '_>,
    request: &AttachRequest<'_>,
    session_key: SessionKey,
    client_key: ClientKey,
) {
    if !request.detach_others && !request.kill_others {
        return;
    }
    let command = ctx.command_borrow();
    let mode = if request.kill_others {
        DetachMode::KillParent
    } else {
        DetachMode::Detach
    };
    for key in ServerActions::new(command.server()).active_clients() {
        let same_session = command
            .clients()
            .with_clients(|clients| {
                clients
                    .client(key)
                    .is_some_and(|client| client.session_key() == Some(session_key))
            });
        if key != client_key && same_session {
            ServerActions::new(command.server()).detach_client(key, mode);
        }
    }
}

/// Applies `cmd_attach_session()`'s configured client-to-session environment inheritance.
/// Option lookup reenters the registry, so update a snapshot before committing it.
/// # Panics
/// The resolved session and attaching client must remain live.
fn inherit_attach_environment(ctx: &CmdCtx<'_, '_>, session_key: SessionKey, client_key: ClientKey) {
    let command = ctx.command_borrow();
    let (mut environment, client_environment) = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let session = models
                .session(session_key)
                .expect("attach session is live");
            let client = clients
                .client(client_key)
                .expect("attach client is live");
            (
                Box::new(
                    session
                        .environ()
                        .clone(),
                ),
                client
                    .environ()
                    .clone(),
            )
        });
    command
        .formats()
        .options(OptionOwner::Session(session_key))
        .with_entry(UPDATE_ENVIRONMENT, |entry| {
            update_environment(&mut environment, entry, &client_environment);
        });
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .session_mut(session_key)
                .expect("attach session is live")
                .replace_environ(environment);
        });
}
/// Executes `attach-session`, port of `cmd_attach_session_exec()` in `cmd-attach-session.c`.
/// Maps `-t` target, `-d` detach/`-x` kill peers, `-r` read-only, `-c` cwd, `-E` environment preservation,
/// and `-f` client flags into the shared attachment path, returning its flow or error.
fn cmd_attach_session_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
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
