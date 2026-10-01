use crate::app::server_actions::ServerActions;
use crate::app::server_client::ClientFlags;
use crate::app::server_client::{ClientView, server_client_set_key_table};
use crate::config::options::OptionOwner;
use nix::unistd::Uid;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::find_target_bytes;
use crate::command::cmd_queue::QueueStateFlags;
use crate::config::key_bindings::KeyTableRef;
use crate::mux::session::session_adjacent;
use crate::mux::window::{
    window_pop_zoom, window_push_zoom, window_redraw_active_switch, window_set_active_pane,
};
use crate::process::proc::proc_get_peer_uid;
use crate::ui::sort::{SortCriteria, SortOrder, sort_order_from_string};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;

pub static cmd_switch_client_entry: CommandEntry = CommandEntry {
    name: c"switch-client",
    alias: Some(c"switchc"),
    args: ArgumentParseSpec {
        template: c"c:EFlnO:pt:rT:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-ElnprZ] [-c target-client] [-t target-session] [-T key-table] [-O order]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_C_FLAG),
    exec: cmd_switch_client_exec,
};
fn cmd_switch_client_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let mut current = ctx.current_target();
    let target_name = arguments.get(b't');
    let zoom = arguments.flag_count(b'Z') != 0;
    let client = ctx.client_key();
    let target_client = ctx
        .target_client_key()
        .expect("switch-client requires a client");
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
        ctx.core(),
        ctx.item_id(),
        current,
        target_name.map(AsRef::as_ref),
        target_type,
        find_flags,
    );
    let target = found?;
    let mut session = target
        .session_key()
        .expect("switch target session key");
    if arguments.flag_count(b'r') != 0 {
        let read_only = core.with_registry(|registry| {
            registry
                .client(target_client)
                .expect("switch client is live")
                .flags
                .contains(ClientFlags::READ_ONLY)
        });
        if read_only {
            let peer_id = core.with_registry(|registry| {
                let client = registry
                    .client(client.expect("read-only switch has an invoking client"))
                    .expect("invoking client is live");
                client
                    .peer_id()
                    .expect("live client is missing its peer")
            });
            let uid = ctx
                .core()
                .server_state()
                .with_process(|process| proc_get_peer_uid(process, peer_id));
            if uid != Uid::current().as_raw() {
                ctx.error_fmt(|message| message.bytes(b"client is read-only"));
                return Err(CmdError);
            }
        }
        core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(target_client)
                .expect("switch client is live");
            let flags = ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE;
            if read_only {
                client
                    .flags
                    .remove(flags);
            } else {
                client
                    .flags
                    .insert(flags);
            }
        });
    }
    if let Some(table_name) = arguments.get(b'T') {
        let Some(key_table) = KeyTableRef::lookup(ctx.core(), table_name, false) else {
            ctx.error_fmt(|message| {
                message.bytes(b"table ");
                message.bytes(table_name);
                message.bytes(b" doesn't exist");
            });
            return Err(CmdError);
        };
        core.with_registry_mut(|registry| {
            registry
                .client_mut(target_client)
                .expect("switch client is live")
                .set_key_table(key_table);
        });
        return Ok(CmdFlow::Normal);
    }
    let order = match arguments.get(b'O') {
        Some(order) => sort_order_from_string(order),
        None => sort_order_from_string(b""),
    };
    if order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    let criteria = SortCriteria {
        order,
        reversed: i32::from(arguments.flag_count(b'r') != 0),
        order_seq: &[],
    };
    if arguments.flag_count(b'n') != 0 || arguments.flag_count(b'p') != 0 {
        let forward = arguments.flag_count(b'n') != 0;
        let current_session = ctx
            .core()
            .with_registry(|registry| {
                registry
                    .client(target_client)
                    .expect("switch client is registered")
                    .session_key()
            });
        // Session cycling follows C's selected sort criteria, not registry name order.
        let adjacent =
            current_session.and_then(|session| session_adjacent(ctx.core(), session, &criteria, forward));
        let Some(adjacent) = adjacent else {
            let message: &[u8] = if forward {
                b"can't find next session"
            } else {
                b"can't find previous session"
            };
            ctx.error_fmt(|output| output.bytes(message));
            return Err(CmdError);
        };
        session = adjacent;
    } else if arguments.flag_count(b'l') != 0 {
        let last_session = ctx
            .core()
            .with_registry(|registry| {
                let client = registry
                    .client(target_client)
                    .expect("switch client is registered");
                client
                    .last_session_key()
                    .filter(|&session| {
                        registry
                            .session_records()
                            .is_alive(session)
                    })
            });
        let Some(last_session) = last_session else {
            ctx.error_fmt(|message| message.bytes(b"can't find last session"));
            return Err(CmdError);
        };
        session = last_session;
    } else {
        if client.is_none() {
            return Ok(CmdFlow::Normal);
        }
        if let (Some(winlink), Some(pane)) = (target.winlink_key(), target.pane_key()) {
            let (window, active, visible) = core.with_registry(|registry| {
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
                if !visible && window_push_zoom(core, window, false, zoom) {
                    ServerActions::new(core).redraw_window(window);
                }
                window_redraw_active_switch(core, window, pane);
                window_set_active_pane(core, window, pane, true);
                if !visible && window_pop_zoom(core, window) {
                    ServerActions::new(core).redraw_window(window);
                }
            }
        }
        if target
            .winlink_key()
            .is_some()
        {
            core.sessions()
                .set_current(session, target.winlink_key());
            current.fill_from_session(core, session, FindFlags::empty());
            ctx.set_current_target(current);
        }
    }
    if arguments.flag_count(b'E') == 0 {
        // Option lookup re-enters the registry, so update an owned environment before committing it.
        let (mut environment, client_environment) = core.with_registry(|registry| {
            (
                registry
                    .session(session)
                    .expect("switch session is live")
                    .environ
                    .clone(),
                registry
                    .client(target_client)
                    .expect("switch client is live")
                    .environ
                    .clone(),
            )
        });
        environment.update_from(core.options(OptionOwner::Session(session)), &client_environment);
        core.with_registry_mut(|registry| {
            registry
                .session_mut(session)
                .expect("switch session is live")
                .environ = environment;
        });
    }
    ClientView::new(core, target_client).set_session(Some(session));
    if !ctx
        .flags()
        .contains(QueueStateFlags::REPEAT)
    {
        server_client_set_key_table(core, target_client, None);
    }
    Ok(CmdFlow::Normal)
}
