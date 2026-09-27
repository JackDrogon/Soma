pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_set_key_table, server_client_set_session};
use crate::app::server_fn::server_redraw_window;
pub use crate::command::cmd_find::cmd_find_state;
use crate::environment::environ_update;
use crate::platform::libc_bindings::{getuid, strcmp, strcspn};
use std::ptr;

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_find::{cmd_find_from_session, cmd_find_target};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_error_fmt, cmdq_get_client, cmdq_get_current, cmdq_get_flags, cmdq_get_target_client,
};
use crate::config::key_bindings::{KeyTable, key_bindings_get_table, key_bindings_unref_table};
pub use crate::mux::session::session;
use crate::mux::session::{session_alive, session_next_session, session_previous_session, session_set_current};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_pane_is_visible, window_pop_zoom, window_push_zoom, window_redraw_active_switch,
    window_set_active_pane,
};
use crate::process::proc::proc_get_peer_uid;
use crate::ui::sort::{sort_criteria, sort_order, sort_order_from_string};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
pub const CLIENT_READONLY: i32 = 0x800 as i32;
pub const CLIENT_IGNORESIZE: i32 = 0x20000 as i32;
pub static cmd_switch_client_entry: cmd_entry = cmd_entry {
    name: c"switch-client",
    alias: Some(c"switchc"),
    args: args_parse {
        template: c"c:EFlnO:pt:rT:Z",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-ElnprZ] [-c target-client] [-t target-session] [-T key-table] [-O order]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::READ_ONLY.union(CmdEntryFlags::CLIENT_C_FLAG),
    exec: cmd_switch_client_exec,
};
unsafe fn cmd_switch_client_exec(
    command: &Command,
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let args: *mut Args = cmd_get_args((command as *const Command).cast_mut());
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target = cmd_find_state::default();
    let mut tflag: *const ::core::ffi::c_char = args_get(args, b't');
    let mut r#type: TargetKind = TargetKind::Pane;
    let mut flags: FindFlags = FindFlags::empty();
    let mut visible: i32 = 0;
    let mut Zflag: i32 = args_has(args, 'Z' as u8);
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut tablename: *const ::core::ffi::c_char = ptr::null();
    let mut table: *mut KeyTable = ptr::null_mut();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let mut uid: u32 = 0;
    if !tflag.is_null()
        && (*tflag.offset(strcspn(tflag, b":.%\0".as_ptr() as *const ::core::ffi::c_char) as isize) as i32
            != '\0' as i32
            || strcmp(tflag, b"=\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32)
    {
        r#type = TargetKind::Pane;
        flags = FindFlags::empty();
    } else {
        r#type = TargetKind::Session;
        flags = FindFlags::PREFER_UNATTACHED;
    }
    if cmd_find_target(&mut target, item, tflag, r#type, flags) != 0 as i32 {
        return Err(CmdError);
    }
    s = target.session();
    wl = target.winlink();
    wp = target.pane();
    if args_has(args, 'r' as u8) != 0 {
        if (*tc).flags & CLIENT_READONLY as u64 != 0 {
            uid = proc_get_peer_uid((*c).peer);
            if uid != getuid() {
                cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
                return Err(CmdError);
            }
        }
        if (*tc).flags & CLIENT_READONLY as u64 != 0 {
            (*tc).flags &= !(CLIENT_READONLY | CLIENT_IGNORESIZE) as u64;
        } else {
            (*tc).flags |= (CLIENT_READONLY | CLIENT_IGNORESIZE) as u64;
        }
    }
    tablename = args_get(args, 'T' as u8);
    if !tablename.is_null() {
        table = key_bindings_get_table(tablename, false);
        if table.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"table ");
                message.c_str(tablename);
                message.bytes(b" doesn't exist");
            });
            return Err(CmdError);
        }
        (*table).add_reference();
        key_bindings_unref_table((*tc).keytable);
        (*tc).keytable = table;
        return Ok(CmdFlow::Normal);
    }
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u8));
    if sort_crit
        .order
        .0
        == sort_order::SORT_END.0
        && args_has(args, 'O' as u8) != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return Err(CmdError);
    }
    sort_crit.reversed = args_has(args, 'r' as u8);
    if args_has(args, 'n' as u8) != 0 {
        s = session_next_session((*tc).session, &raw mut sort_crit);
        if s.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"can't find next session"));
            return Err(CmdError);
        }
    } else if args_has(args, 'p' as u8) != 0 {
        s = session_previous_session((*tc).session, &raw mut sort_crit);
        if s.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"can't find previous session"));
            return Err(CmdError);
        }
    } else if args_has(args, 'l' as u8) != 0 {
        if !(*tc)
            .last_session
            .is_null()
            && session_alive((*tc).last_session) != 0
        {
            s = (*tc).last_session;
        } else {
            s = ptr::null_mut();
        }
        if s.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"can't find last session"));
            return Err(CmdError);
        }
    } else {
        if cmdq_get_client(item).is_null() {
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
                if visible == 0 && window_push_zoom(w, 0 as i32, Zflag) != 0 {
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
    if args_has(args, 'E' as u8) == 0 {
        environ_update(
            (*s).options,
            (*tc).environ,
            (*s).environ
                .as_mut(),
        );
    }
    server_client_set_session(tc, s);
    if !cmdq_get_flags(item).contains(QueueStateFlags::REPEAT) {
        server_client_set_key_table(tc, ptr::null());
    }
    Ok(CmdFlow::Normal)
}
