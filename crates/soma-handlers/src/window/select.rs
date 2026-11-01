use std::ptr;

use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_kernel::error::{CommandError, Error};
use soma_kernel::queue_item::QueueFlow;
use soma_kernel::target::FindFlags;
use soma_language::catalogue::window::{
    CMD_LAST_WINDOW_ENTRY, CMD_NEXT_WINDOW_ENTRY, CMD_PREVIOUS_WINDOW_ENTRY,
};
use soma_language::command::Command;
use soma_mux::session::sessions::WindowSelection;
use soma_server::server_actions::ServerActions;
use soma_server::session_links;
use soma_server::window_resizes::WindowResizes;

pub(crate) const CMD_SELECT_WINDOW_EXEC: CmdExec = cmd_select_window_exec;
/// Executes `select-window`, `next-window`, `previous-window`, and `last-window`, port of
/// `cmd_select_window_exec()` in `cmd-select-window.c`. Selects `-t`, cycles via `-n`/`-p`/`-l` or
/// command identity, filters cycling by activity (`-a`), or toggles current/last (`-T`). Missing
/// alternatives fail; successful dispatch updates targets/redraw, inserts after-select-window,
/// records the latest attached client, and recalculates sizes.
/// # Panics
/// Panics if the resolved session/link or selected current window is absent.
/// # Errors
/// Reports missing next, previous or last windows before hook insertion and resize.
fn cmd_select_window_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let server = command_pack.server();
    let target = ctx.target();
    let session = target
        .session_key()
        .expect("resolved target has a session");
    let next = ptr::eq(command.entry(), &CMD_NEXT_WINDOW_ENTRY) || arguments.flag_count(b'n') != 0;
    let previous = ptr::eq(command.entry(), &CMD_PREVIOUS_WINDOW_ENTRY) || arguments.flag_count(b'p') != 0;
    let last = ptr::eq(command.entry(), &CMD_LAST_WINDOW_ENTRY) || arguments.flag_count(b'l') != 0;
    let activity = arguments.flag_count(b'a') != 0;
    // Step 1: select or cycle before publishing the queue's current target.
    let mut update_current = true;
    let redraw = if next || previous || last {
        let (result, error) = if next {
            (session_links::next(server, session, activity), CommandError::TargetNextWindowMissing)
        } else if previous {
            (session_links::previous(server, session, activity), CommandError::TargetPreviousWindowMissing)
        } else {
            (session_links::last(server, session), CommandError::TargetLastWindowMissing)
        };
        if result != WindowSelection::Changed {
            let error = Error::from(error);
            ctx.report(&error);
            return Err(error);
        }
        true
    } else {
        let winlink = target
            .winlink_key()
            .expect("resolved target has a winlink");
        let (is_current, index) = mux.with_registry(|registry| {
            let selected_session = registry
                .session(session)
                .expect("selected session is registered");
            let selected_link = registry
                .winlink(winlink)
                .expect("selected winlink is registered");
            (selected_session.current_key() == Some(winlink), selected_link.index())
        });
        if arguments.flag_count(b'T') != 0 && is_current {
            if session_links::last(server, session) != WindowSelection::Changed {
                let error = Error::from(CommandError::TargetLastWindowMissing);
                ctx.report(&error);
                return Err(error);
            }
            update_current = ctx
                .current_target()
                .session_key()
                == Some(session);
            true
        } else {
            session_links::select(server, session, index) == WindowSelection::Changed
        }
    };
    // Step 2: redraw changed selection, then insert the hook even for an unchanged selection.
    if redraw {
        if update_current {
            let mut current = ctx.current_target();
            mux.with_registry(|registry| current.fill_from_session(registry, session, FindFlags::empty()));
            ctx.set_current_target(current);
        }
        ServerActions::new(server).redraw_session(session);
    }
    ctx.insert_hook(Some(&ctx.current_target()), |name| name.bytes(b"after-select-window"));
    // Step 3: record the invoking client only after the hook snapshot has been inserted.
    record_latest_client(ctx);
    WindowResizes::new(server).recalculate_all(false);
    Ok(QueueFlow::Normal)
}

/// Records the attached invoking client on the selected window, as in `cmd_select_window_exec()`.
/// Borrows model and client stores together; no callbacks run during that borrow.
/// # Panics
/// Panics if the resolved session or its current window is absent.
fn record_latest_client(ctx: &CmdCtx<'_, '_>) {
    let command = ctx.command_borrow();
    let session = ctx
        .target()
        .session_key()
        .expect("resolved target has a session");
    if let Some(client) = ctx.client_key() {
        command
            .clients()
            .with_registry_and_clients_mut(|models, clients| {
                if clients
                    .client_session(models, client)
                    .is_none()
                {
                    return;
                }
                let session = models
                    .session(session)
                    .expect("selected session is registered");
                let winlink = models
                    .winlink(
                        session
                            .current_key()
                            .expect("selected session has a current window"),
                    )
                    .expect("current winlink is registered");
                let window = winlink
                    .window_key()
                    .expect("current winlink has a window");
                models
                    .window_mut(window)
                    .expect("current window is registered")
                    .set_latest_client(Some(client));
            });
    }
}
