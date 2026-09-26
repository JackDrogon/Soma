pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_set_key_table, server_client_set_session};
use crate::app::server_fn::server_redraw_window;
pub use crate::command::cmd_find::cmd_find_state;
use crate::environment::environ_update;
use crate::platform::libc_bindings::{getuid, strcmp, strcspn};

use crate::command::arguments::Args;
use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
pub use crate::command::cmd::{cmd, cmd_retval};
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

pub use crate::platform::libc_bindings::{u_char, uid_t, uint64_t};

use crate::command::cmd::{CmdEntryFlags, legacy_exec};
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const CLIENT_IGNORESIZE: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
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
    exec: legacy_exec!(cmd_switch_client_exec),
};
unsafe extern "C" fn cmd_switch_client_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut Args = cmd_get_args(self_0);
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: cmd_find_state = cmd_find_state {
        flags: FindFlags::empty(),
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut tflag: *const ::core::ffi::c_char = args_get(args, 't' as u_char);
    let mut r#type: TargetKind = TargetKind::Pane;
    let mut flags: FindFlags = FindFlags::empty();
    let mut visible: ::core::ffi::c_int = 0;
    let mut Zflag: ::core::ffi::c_int = args_has(args, 'Z' as u_char);
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut tablename: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut table: *mut KeyTable = ::core::ptr::null_mut::<KeyTable>();
    let mut sort_crit: sort_criteria = sort_criteria {
        order: sort_order::SORT_ACTIVITY,
        reversed: 0,
        order_seq: ::core::ptr::null_mut::<sort_order>(),
    };
    let mut uid: uid_t = 0;
    if !tflag.is_null()
        && (*tflag.offset(strcspn(tflag, b":.%\0".as_ptr() as *const ::core::ffi::c_char) as isize)
            as ::core::ffi::c_int
            != '\0' as ::core::ffi::c_int
            || strcmp(tflag, b"=\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int)
    {
        r#type = TargetKind::Pane;
        flags = FindFlags::empty();
    } else {
        r#type = TargetKind::Session;
        flags = FindFlags::PREFER_UNATTACHED;
    }
    if cmd_find_target(&raw mut target, item, tflag, r#type, flags) != 0 as ::core::ffi::c_int {
        return cmd_retval::CMD_RETURN_ERROR;
    }
    s = target.s;
    wl = target.wl;
    wp = target.wp;
    if args_has(args, 'r' as u_char) != 0 {
        if (*tc).flags & CLIENT_READONLY as uint64_t != 0 {
            uid = proc_get_peer_uid((*c).peer);
            if uid != getuid() {
                cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        if (*tc).flags & CLIENT_READONLY as uint64_t != 0 {
            (*tc).flags &= !(CLIENT_READONLY | CLIENT_IGNORESIZE) as uint64_t;
        } else {
            (*tc).flags |= (CLIENT_READONLY | CLIENT_IGNORESIZE) as uint64_t;
        }
    }
    tablename = args_get(args, 'T' as u_char);
    if !tablename.is_null() {
        table = key_bindings_get_table(tablename, false);
        if table.is_null() {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"table ");
                message.c_str(tablename);
                message.bytes(b" doesn't exist");
            });
            return cmd_retval::CMD_RETURN_ERROR;
        }
        (*table).add_reference();
        key_bindings_unref_table((*tc).keytable);
        (*tc).keytable = table;
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    sort_crit.order = sort_order_from_string(args_get(args, 'O' as u_char));
    if sort_crit
        .order
        .0
        == sort_order::SORT_END.0
        && args_has(args, 'O' as u_char) != 0
    {
        cmdq_error_fmt(item, |message| message.bytes(b"invalid sort order"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    sort_crit.reversed = args_has(args, 'r' as u_char);
    if args_has(args, 'n' as u_char) != 0 {
        s = session_next_session((*tc).session, &raw mut sort_crit);
        if s.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"can't find next session"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args_has(args, 'p' as u_char) != 0 {
        s = session_previous_session((*tc).session, &raw mut sort_crit);
        if s.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"can't find previous session"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args_has(args, 'l' as u_char) != 0 {
        if !(*tc)
            .last_session
            .is_null()
            && session_alive((*tc).last_session) != 0
        {
            s = (*tc).last_session;
        } else {
            s = ::core::ptr::null_mut::<session>();
        }
        if s.is_null() {
            cmdq_error_fmt(item, |message| message.bytes(b"can't find last session"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else {
        if cmdq_get_client(item).is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if !wl.is_null() && !wp.is_null() && wp != (*(*wl).window).active {
            w = (*wl).window;
            if !(*w)
                .modal
                .is_null()
                && wp != (*w).modal
            {
                visible = 1 as ::core::ffi::c_int;
            } else {
                visible = window_pane_is_visible(wp);
            }
            if visible == 0 && window_push_zoom(w, 0 as ::core::ffi::c_int, Zflag) != 0 {
                server_redraw_window(w);
            }
            window_redraw_active_switch(w, wp);
            window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
            if visible == 0 && window_pop_zoom(w) != 0 {
                server_redraw_window(w);
            }
        }
        if !wl.is_null() {
            session_set_current(s, wl);
            cmd_find_from_session(current, s, FindFlags::empty());
        }
    }
    if args_has(args, 'E' as u_char) == 0 {
        environ_update((*s).options, (*tc).environ, (*s).environ);
    }
    server_client_set_session(tc, s);
    if !cmdq_get_flags(item).contains(QueueStateFlags::REPEAT) {
        server_client_set_key_table(tc, ::core::ptr::null::<::core::ffi::c_char>());
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
