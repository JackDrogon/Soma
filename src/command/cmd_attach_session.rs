use crate::app::core::CoreHandle;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::app::server_client::{
    server_client_check_nested, server_client_detach, server_client_open, server_client_set_flags,
    server_client_set_key_table, server_client_set_session,
};
pub use crate::command::cmd_find::cmd_find_state;

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::events::events_fire_client;
use crate::format::format_single;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
pub use crate::process::proc::msgtype;
use crate::process::proc::proc_send;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use crate::command::arguments::{args_get, args_has};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_find::{
    cmd_find_from_winlink, cmd_find_from_winlink_pane, cmd_find_target,
};
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_current, cmdq_get_flags};
use crate::config::cfg::{cfg_finished, cfg_show_causes};
use crate::environment::environ_update;
use crate::mux::session::{session_set_current, sessions_empty};
use crate::mux::window::window_set_active_pane;
use crate::platform::libc_bindings::{free, getuid, strcspn};
pub use crate::platform::libc_bindings::{size_t, u_char, uid_t, uint64_t};
use crate::process::proc::proc_get_peer_uid;
pub const CMD_FIND_PREFER_UNATTACHED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMDQ_STATE_REPEAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_STARTSERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_READONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_IGNORESIZE: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_attach_session_entry: cmd_entry = cmd_entry {
    name: b"attach-session\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"attach\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"c:dEf:rt:x\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-dErx] [-c working-directory] [-f flags] [-t target-session]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_STARTSERVER | CMD_READONLY,
    exec: Some(
        cmd_attach_session_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
pub(crate) unsafe fn cmd_attach_session(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut tflag: *const ::core::ffi::c_char,
    mut dflag: ::core::ffi::c_int,
    mut xflag: ::core::ffi::c_int,
    mut rflag: ::core::ffi::c_int,
    mut cflag: *const ::core::ffi::c_char,
    mut Eflag: ::core::ffi::c_int,
    mut fflag: *const ::core::ffi::c_char,
) -> cmd_retval {
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut r#type: cmd_find_type = cmd_find_type::CMD_FIND_PANE;
    let mut flags: ::core::ffi::c_int = 0;
    let mut c: *mut client = cmdq_get_client(item);
    let mut c_loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut msgtype_0: msgtype = msgtype(0);
    let mut uid: uid_t = 0;
    if sessions_empty() != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"no sessions"));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if c.is_null() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if server_client_check_nested(c) != 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"sessions should be nested with care, unset $TMUX to force")
        });
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if !tflag.is_null()
        && *tflag.offset(strcspn(tflag, b":.\0".as_ptr() as *const ::core::ffi::c_char) as isize)
            as ::core::ffi::c_int
            != '\0' as ::core::ffi::c_int
    {
        r#type = cmd_find_type::CMD_FIND_PANE;
        flags = 0 as ::core::ffi::c_int;
    } else {
        r#type = cmd_find_type::CMD_FIND_SESSION;
        flags = CMD_FIND_PREFER_UNATTACHED;
    }
    if cmd_find_target(&raw mut target, item, tflag, r#type, flags) != 0 as ::core::ffi::c_int {
        return cmd_retval::CMD_RETURN_ERROR;
    }
    s = target.s;
    wl = target.wl;
    wp = target.wp;
    if !wl.is_null() {
        if !wp.is_null() {
            window_set_active_pane((*wp).window, wp, 1 as ::core::ffi::c_int);
        }
        session_set_current(s, wl);
        if !wp.is_null() {
            cmd_find_from_winlink_pane(current, wl, wp, 0 as ::core::ffi::c_int);
        } else {
            cmd_find_from_winlink(current, wl, 0 as ::core::ffi::c_int);
        }
    }
    if !cflag.is_null() {
        cwd = format_single(core, item, cflag, c, s, wl, wp);
        free((*s).cwd as *mut ::core::ffi::c_void);
        (*s).cwd = cwd;
    }
    if !fflag.is_null() {
        server_client_set_flags(c, fflag);
    }
    if rflag != 0 {
        if (*c).flags & CLIENT_READONLY as uint64_t != 0 {
            uid = proc_get_peer_uid((*c).peer);
            if uid != getuid() {
                cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        (*c).flags |= (CLIENT_READONLY | CLIENT_IGNORESIZE) as uint64_t;
    }
    (*c).last_session = (*c).session;
    if !(*c).session.is_null() {
        if dflag != 0 || xflag != 0 {
            if xflag != 0 {
                msgtype_0 = msgtype::MSG_DETACHKILL;
            } else {
                msgtype_0 = msgtype::MSG_DETACH;
            }
            c_loop = server_clients.tqh_first;
            while !c_loop.is_null() {
                if !((*c_loop).session != s || c == c_loop) {
                    server_client_detach(c_loop, msgtype_0);
                }
                c_loop = (*c_loop).entry.tqe_next;
            }
        }
        if Eflag == 0 {
            environ_update((*s).options, (*c).environ, (*s).environ);
        }
        server_client_set_session(c, s);
        if !cmdq_get_flags(item) & CMDQ_STATE_REPEAT != 0 {
            server_client_set_key_table(c, ::core::ptr::null::<::core::ffi::c_char>());
        }
    } else {
        if server_client_open(c, &raw mut cause) != 0 as ::core::ffi::c_int {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"open terminal failed: ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if dflag != 0 || xflag != 0 {
            if xflag != 0 {
                msgtype_0 = msgtype::MSG_DETACHKILL;
            } else {
                msgtype_0 = msgtype::MSG_DETACH;
            }
            c_loop = server_clients.tqh_first;
            while !c_loop.is_null() {
                if !((*c_loop).session != s || c == c_loop) {
                    server_client_detach(c_loop, msgtype_0);
                }
                c_loop = (*c_loop).entry.tqe_next;
            }
        }
        if Eflag == 0 {
            environ_update((*s).options, (*c).environ, (*s).environ);
        }
        server_client_set_session(c, s);
        server_client_set_key_table(c, ::core::ptr::null::<::core::ffi::c_char>());
        if !(*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            proc_send(
                (*c).peer,
                msgtype::MSG_READY,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        events_fire_client(
            b"client-attached\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
        (*c).flags |= CLIENT_ATTACHED as uint64_t;
    }
    if cfg_finished != 0 {
        cfg_show_causes(s);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_attach_session_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    return cmd_attach_session(
        io.core_handle(),
        item,
        args_get(args, 't' as u_char),
        args_has(args, 'd' as u_char),
        args_has(args, 'x' as u_char),
        args_has(args, 'r' as u_char),
        args_get(args, 'c' as u_char),
        args_has(args, 'E' as u_char),
        args_get(args, 'f' as u_char),
    );
}
