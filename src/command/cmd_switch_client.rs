use crate::app::server::server_proc;
pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_set_key_table, server_client_set_session};
use crate::app::server_fn::server_redraw_window;
pub use crate::command::cmd_find::FindState;
use crate::environment::environ_update;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::getuid;
use std::ptr;

use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::{cmd_find_from_session, find_target};
use crate::command::cmd_queue::QueueStateFlags;
use crate::config::key_bindings::KeyTableRef;
pub use crate::mux::session::Session;
use crate::mux::session::{session_alive, session_next_session, session_previous_session, session_set_current};
pub use crate::mux::window::{Pane, WinLink, Window};
use crate::mux::window::{
    window_pane_is_visible, window_pop_zoom, window_push_zoom, window_redraw_active_switch,
    window_set_active_pane,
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
unsafe fn cmd_switch_client_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let current = ctx.current();
    let mut target = FindState::default();
    let target_name = arguments.get(b't');
    let mut visible: i32 = 0;
    let zoom_flag = i32::from(arguments.flag_count(b'Z') != 0);
    let mut c: *mut Client = ctx.client();
    let mut tc: *mut Client = ctx.target_client();
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut w: *mut Window = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut sort_crit: SortCriteria = SortCriteria {
        order: SortOrder::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let mut uid: u32 = 0;
    let pane_target = match target_name {
        Some(name) => name.contains(&b':') || name.contains(&b'.') || name.contains(&b'%') || name == b"=",
        None => false,
    };
    let (target_type, find_flags) = if pane_target {
        (TargetKind::Pane, FindFlags::empty())
    } else {
        (TargetKind::Session, FindFlags::PREFER_UNATTACHED)
    };
    let find_target =
        |target_name| find_target(ctx.core(), ctx.item_id(), *current, target_name, target_type, find_flags);
    let found = match target_name {
        Some(name) => {
            let name = build_c_string_or_fatal(|value| value.bytes(name));
            find_target(name.as_ptr())
        }
        None => find_target(ptr::null()),
    };
    target = found?;
    s = target.session();
    wl = target.winlink();
    wp = target.pane();
    if arguments.flag_count(b'r') != 0 {
        if (*tc)
            .flags
            .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
        {
            let peer_id = (*c)
                .peer_id()
                .expect("live client is missing its peer");
            uid = proc_get_peer_uid(&*server_proc(), peer_id);
            if uid != getuid() {
                ctx.error_fmt(|message| message.bytes(b"client is read-only"));
                return Err(CmdError);
            }
        }
        if (*tc)
            .flags
            .intersects(crate::app::server_client::ClientFlags::READ_ONLY)
        {
            (*tc)
                .flags
                .remove(
                    crate::app::server_client::ClientFlags::READ_ONLY
                        | crate::app::server_client::ClientFlags::IGNORE_SIZE,
                );
        } else {
            (*tc)
                .flags
                .insert(
                    crate::app::server_client::ClientFlags::READ_ONLY
                        | crate::app::server_client::ClientFlags::IGNORE_SIZE,
                );
        }
    }
    if let Some(table_name) = arguments.get(b'T') {
        let Some(key_table) = KeyTableRef::lookup(table_name, false) else {
            ctx.error_fmt(|message| {
                message.bytes(b"table ");
                message.bytes(table_name);
                message.bytes(b" doesn't exist");
            });
            return Err(CmdError);
        };
        (&mut *tc).set_key_table(key_table);
        return Ok(CmdFlow::Normal);
    }
    sort_crit.order = match arguments.get(b'O') {
        Some(order) => sort_order_from_string(build_c_string_or_fatal(|value| value.bytes(order)).as_ptr()),
        None => sort_order_from_string(ptr::null()),
    };
    if sort_crit.order == SortOrder::SORT_END && arguments.flag_count(b'O') != 0 {
        ctx.error_fmt(|message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = i32::from(arguments.flag_count(b'r') != 0);
    if arguments.flag_count(b'n') != 0 {
        s = session_next_session((*tc).session(), &raw mut sort_crit);
        if s.is_null() {
            ctx.error_fmt(|message| message.bytes(b"can't find next session"));
            return Err(CmdError);
        }
    } else if arguments.flag_count(b'p') != 0 {
        s = session_previous_session((*tc).session(), &raw mut sort_crit);
        if s.is_null() {
            ctx.error_fmt(|message| message.bytes(b"can't find previous session"));
            return Err(CmdError);
        }
    } else if arguments.flag_count(b'l') != 0 {
        if !(*tc)
            .last_session()
            .is_null()
            && session_alive((*tc).last_session()) != 0
        {
            s = (*tc).last_session();
        } else {
            s = ptr::null_mut();
        }
        if s.is_null() {
            ctx.error_fmt(|message| message.bytes(b"can't find last session"));
            return Err(CmdError);
        }
    } else {
        if ctx
            .client()
            .is_null()
        {
            return Ok(CmdFlow::Normal);
        }
        if !wl.is_null() && !wp.is_null() {
            let winlink = &*wl;
            w = winlink.window();
            let (active_pane, modal_pane) = {
                let window = &*w;
                (window.active(), window.modal())
            };
            if wp != active_pane {
                if !modal_pane.is_null() && wp != modal_pane {
                    visible = 1 as i32;
                } else {
                    visible = window_pane_is_visible(wp);
                }
                if visible == 0 && window_push_zoom(w, 0 as i32, zoom_flag) != 0 {
                    server_redraw_window(w);
                }
                window_redraw_active_switch(w, wp);
                window_set_active_pane(w, wp, 1 as i32);
                if visible == 0 && window_pop_zoom(w) != 0 {
                    server_redraw_window(w);
                }
            }
        }
        if !wl.is_null() {
            session_set_current(s, wl);
            cmd_find_from_session(&mut *current, s, FindFlags::empty());
        }
    }
    if arguments.flag_count(b'E') == 0 {
        environ_update(
            ctx.core()
                .options((*s).option_owner()),
            &(*tc).environ,
            (*s).environ
                .as_mut(),
        );
    }
    server_client_set_session(tc, s);
    if !ctx
        .flags()
        .contains(QueueStateFlags::REPEAT)
    {
        server_client_set_key_table(tc, ptr::null());
    }
    Ok(CmdFlow::Normal)
}
