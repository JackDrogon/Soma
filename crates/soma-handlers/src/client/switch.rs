use bstr::BString;
use rustix::process::getuid;
use soma_client::client_view::ClientView;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::target::find_state::{FindState, find_target_bytes};
use soma_config::environment::{UPDATE_ENVIRONMENT, update_environment};
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_config::options::option_owner::OptionOwner;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::{ClientError, CommandError, ConfigError, Error, Result};
use soma_kernel::model_key::SessionKey;
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::sort::{SortCriteria, SortOrder};
use soma_kernel::target::{FindFlags, TargetKind};
use soma_language::command::Command;
use soma_mux::session::sessions::session_adjacent;
use soma_mux::window::windows::Windows;
use soma_queue::queue_state::QueueStateFlags;
use soma_server::client_session::set_client_session;
use soma_server::server_actions::ServerActions;
use soma_server::{pane_selection, session_links, window_zoom};
use soma_ui::sort::sort_order_from_string;

pub(crate) const CMD_SWITCH_CLIENT_EXEC: CmdExec = cmd_switch_client_exec;
/// Executes `switch-client`, port of `cmd_switch_client_exec()` in `cmd-switch-client.c`.
/// Selects the `-c` client and `-t` session/pane, or cycles via `-n`/`-p`/`-l` and `-O`; `-r` toggles
/// read-only/ignore-size, `-T` changes only the key table, `-Z` preserves zoom, and `-E` skips environment
/// updates. Propagates target errors and reports forbidden toggles, missing tables/sessions, or bad order.
/// # Panics
/// Panics if the resolved client, session or explicit pane/window target is no longer live.
/// # Errors
/// Propagates target failures; reports toggle/table/sort/cycling failures at their original phase.
fn cmd_switch_client_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let current = ctx.current_target();
    let target_name = arguments.get(b't');
    let target_client = ctx
        .target_client_key()
        .expect("switch-client requires a client");
    // Step 1: resolve the target before toggling flags, even for a key-table-only switch.
    let pane_target = match target_name {
        Some(name) => name.contains(&b':') || name.contains(&b'.') || name.contains(&b'%') || name == b"=",
        None => false,
    };
    let (target_type, find_flags) = if pane_target {
        (TargetKind::Pane, FindFlags::empty())
    } else {
        (TargetKind::Session, FindFlags::PREFER_UNATTACHED)
    };
    let found = find_target_bytes(
        command_pack,
        ctx.item_id(),
        current,
        target_name.map(AsRef::as_ref),
        target_type,
        find_flags,
    );
    let target = found?;
    // Step 2: apply the read-only toggle before the key-table early return or sort validation.
    if arguments.flag_count(b'r') != 0 {
        toggle_read_only(ctx)?;
    }
    if let Some(table_name) = arguments.get(b'T') {
        let Some(key_table) = KeyTableRef::lookup(
            command_pack
                .clients()
                .bindings(),
            table_name,
            false,
        ) else {
            let error = Error::from(ConfigError::KeyTableUnknown {
                name: BString::from(table_name),
            });
            ctx.report(&error);
            return Err(error);
        };
        let previous = command_pack
            .clients()
            .with_clients_mut(|clients| {
                clients
                    .client_mut(target_client)
                    .expect("switch client is live")
                    .set_key_table(key_table)
            });
        if let Some(previous) = previous {
            previous.release();
        }
        return Ok(QueueFlow::Normal);
    }
    // Step 3: choose the session and pane before importing environment and attaching the client.
    let Some(session) = select_switch_session(command, ctx, &target)? else {
        return Ok(QueueFlow::Normal);
    };
    if arguments.flag_count(b'E') == 0 {
        update_switch_environment(ctx, session);
    }
    set_client_session(command_pack.server(), target_client, Some(session));
    if !ctx
        .flags()
        .contains(QueueStateFlags::REPEAT)
    {
        ClientView::new(command_pack.clients(), target_client).set_key_table(None);
    }
    Ok(QueueFlow::Normal)
}

/// Applies the owner-UID-checked read-only toggle from `cmd_switch_client_exec()`.
/// The resolved target and invoking client must remain live; no store borrow crosses reporting.
/// # Panics
/// Panics if a required invoking or target client is absent.
/// # Errors
/// Reports and returns read-only refusal when a different UID attempts to unlock the client.
fn toggle_read_only(ctx: &CmdCtx<'_, '_>) -> Result<()> {
    let command = ctx.command_borrow();
    let client = ctx.client_key();
    let target_client = ctx
        .target_client_key()
        .expect("switch-client requires a client");
    let read_only = command
        .clients()
        .with_clients(|clients| {
            clients
                .client(target_client)
                .expect("switch client is live")
                .flags()
                .contains(ClientFlags::READ_ONLY)
        });
    if read_only {
        let uid = command
            .clients()
            .with_clients(|clients| {
                let client = clients
                    .client(client.expect("read-only switch has an invoking client"))
                    .expect("invoking client is live");
                client.peer_uid()
            });
        if uid != getuid().as_raw() {
            let error = Error::from(ClientError::ConnectionReadOnly);
            ctx.report(&error);
            return Err(error);
        }
    }
    command
        .clients()
        .with_clients_mut(|clients| {
            let client = clients
                .client_mut(target_client)
                .expect("switch client is live");
            let flags = ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE;
            if read_only {
                client.apply_flags(ClientFlags::empty(), flags);
            } else {
                client.apply_flags(flags, ClientFlags::empty());
            }
        });
    Ok(())
}

/// Selects the cycling/last/explicit target section of `cmd_switch_client_exec()`.
/// Returns no session for the clientless explicit-target no-op; updates pane/current only on that branch.
/// # Panics
/// Panics if queue-resolved clients, sessions or explicit pane/window targets are absent.
/// # Errors
/// Reports invalid sorting or a missing next, previous or last session.
fn select_switch_session(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    target: &FindState,
) -> Result<Option<SessionKey>> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let target_client = ctx
        .target_client_key()
        .expect("switch-client requires a client");
    let mut session = target
        .session_key()
        .expect("switch target session key");
    let order = match arguments.get(b'O') {
        Some(order) => sort_order_from_string(order),
        None => sort_order_from_string(b""),
    };
    if order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        let error = Error::from(CommandError::ArgumentsSortOrderInvalid);
        ctx.report(&error);
        return Err(error);
    }
    let criteria = SortCriteria::new(order, i32::from(arguments.flag_count(b'r') != 0), &[]);
    if arguments.flag_count(b'n') != 0 || arguments.flag_count(b'p') != 0 {
        let forward = arguments.flag_count(b'n') != 0;
        let current_session = command_pack
            .clients()
            .with_clients(|clients| {
                clients
                    .client(target_client)
                    .expect("switch client is registered")
                    .session_key()
            });
        // Session cycling follows C's selected sort criteria, not registry name order.
        let adjacent = current_session
            .and_then(|session| session_adjacent(command_pack.mux(), session, &criteria, forward));
        let Some(adjacent) = adjacent else {
            let error = Error::from(if forward {
                CommandError::TargetNextSessionMissing
            } else {
                CommandError::TargetPreviousSessionMissing
            });
            ctx.report(&error);
            return Err(error);
        };
        session = adjacent;
    } else if arguments.flag_count(b'l') != 0 {
        session = last_switch_session(ctx)?;
    } else {
        if ctx
            .client_key()
            .is_none()
        {
            return Ok(None);
        }
        select_switch_pane(command, ctx, target);
        if target
            .winlink_key()
            .is_some()
        {
            session_links::set_current(command_pack.server(), session, target.winlink_key());
            let mut current = ctx.current_target();
            command_pack
                .mux()
                .with_registry(|registry| current.fill_from_session(registry, session, FindFlags::empty()));
            ctx.set_current_target(current);
        }
    }
    Ok(Some(session))
}

/// Resolves the live previous-session branch of `cmd_switch_client_exec()` after sort validation.
/// # Panics
/// Panics if the target client is no longer registered.
/// # Errors
/// Reports and returns a missing last session, including an already destroyed previous session.
fn last_switch_session(ctx: &CmdCtx<'_, '_>) -> Result<SessionKey> {
    let command = ctx.command_borrow();
    let target_client = ctx
        .target_client_key()
        .expect("switch-client requires a client");
    let last_session = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients
                .client(target_client)
                .expect("switch client is registered");
            client
                .last_session_key()
                .filter(|&session| {
                    models
                        .session_records()
                        .is_alive(session)
                })
        });
    let Some(session) = last_session else {
        let error = Error::from(CommandError::TargetLastSessionMissing);
        ctx.report(&error);
        return Err(error);
    };
    Ok(session)
}

/// Activates an explicit pane for `cmd_switch_client_exec()`, preserving zoom/redraw order.
/// Called only on the non-cycling branch with an invoking client, before session selection changes.
/// # Panics
/// Panics if an explicit resolved winlink, window or pane is no longer registered.
fn select_switch_pane(command: &Command, ctx: &CmdCtx<'_, '_>, target: &FindState) {
    let command_pack = ctx.command_borrow();
    let zoom = command
        .args()
        .flag_count(b'Z')
        != 0;
    let (Some(winlink), Some(pane)) = (target.winlink_key(), target.pane_key()) else {
        return;
    };
    let (window, active, visible) = command_pack
        .mux()
        .with_registry(|registry| {
            let winlink = registry
                .winlink(winlink)
                .expect("switch winlink is live");
            let window_key = winlink
                .window_key()
                .expect("switch winlink has a window");
            let window = registry
                .window(window_key)
                .expect("switch window is live");
            let pane_state = registry
                .pane(pane)
                .expect("switch pane is live");
            let visible = match window.modal_key() {
                Some(modal) if modal != pane => true,
                _ => pane_state.is_visible(window),
            };
            (window_key, window.active_key(), visible)
        });
    if Some(pane) != active {
        if !visible && window_zoom::push_zoom(command_pack.server(), window, false, zoom) {
            ServerActions::new(command_pack.server()).redraw_window(window);
        }
        Windows::new(command_pack.mux()).redraw_active_switch(window, pane);
        pane_selection::set_active_pane(command_pack.server(), window, pane, true);
        if !visible && window_zoom::pop_zoom(command_pack.server(), window) {
            ServerActions::new(command_pack.server()).redraw_window(window);
        }
    }
}

/// Imports the target client's environment in `cmd_switch_client_exec()` before changing its session.
/// Uses owned snapshots because option expansion may re-enter the registry.
/// # Panics
/// Panics if the selected session or target client is absent.
fn update_switch_environment(ctx: &CmdCtx<'_, '_>, session: SessionKey) {
    let command = ctx.command_borrow();
    let clients = command.clients();
    let target_client = ctx
        .target_client_key()
        .expect("switch-client requires a client");
    // Option lookup re-enters the registry, so update an owned environment before committing it.
    let (mut environment, client_environment) = clients.with_registry_and_clients(|models, clients| {
        (
            Box::new(
                models
                    .session(session)
                    .expect("switch session is live")
                    .environ()
                    .clone(),
            ),
            clients
                .client(target_client)
                .expect("switch client is live")
                .environ()
                .clone(),
        )
    });
    clients
        .options()
        .at(OptionOwner::Session(session))
        .with_entry(UPDATE_ENVIRONMENT, |entry| {
            update_environment(&mut environment, entry, &client_environment);
        });
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .session_mut(session)
                .expect("switch session is live")
                .replace_environ(environment);
        });
}
