use crate::app::core::CoreHandle;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::client;
use crate::app::server_client::{
    server_client_check_nested, server_client_detach, server_client_open, server_client_set_flags,
    server_client_set_key_table, server_client_set_session,
};
pub use crate::command::cmd_find::cmd_find_state;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::cmdq_get_client;
pub use crate::command::cmd_queue::cmdq_item;
use crate::events::events_fire_client;
use crate::format::format_single_bytes;
pub use crate::mux::session::session;

pub use crate::mux::window::{window_pane, winlink};
pub use crate::process::proc::msgtype;
use crate::process::proc::proc_send;
use std::ffi::{CStr, CString};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_find::{cmd_find_from_winlink, cmd_find_from_winlink_pane, cmd_find_target};
use crate::command::cmd_queue::{QueueStateFlags, cmdq_error_fmt, cmdq_get_current, cmdq_get_flags};
use crate::config::cfg::{cfg_finished, cfg_show_causes};
use crate::environment::environ_update;
use crate::mux::session::{session_set_current, sessions_empty};
use crate::mux::window::window_set_active_pane;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, getuid, strcspn};

use crate::process::proc::proc_get_peer_uid;
pub const CLIENT_ATTACHED: i32 = 0x80 as i32;
pub const CLIENT_READONLY: i32 = 0x800 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_IGNORESIZE: i32 = 0x20000 as i32;
pub static cmd_attach_session_entry: cmd_entry = cmd_entry {
    name: c"attach-session",
    alias: Some(c"attach"),
    args: args_parse {
        template: c"c:dEf:rt:x",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-dErx] [-c working-directory] [-f flags] [-t target-session]",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag::NONE,
    flags: CmdEntryFlags::START_SERVER.union(CmdEntryFlags::READ_ONLY),
    exec: cmd_attach_session_exec,
};
/// Attach either an explicit client or a new-session command's existing target.
pub(crate) unsafe fn cmd_attach_session(
    core: CoreHandle,
    mut item: *mut cmdq_item,
    mut tflag: *const ::core::ffi::c_char,
    mut dflag: i32,
    mut xflag: i32,
    mut rflag: i32,
    mut cflag: *const ::core::ffi::c_char,
    mut Eflag: i32,
    mut fflag: *const ::core::ffi::c_char,
) -> CmdResult {
    let mut current: *mut cmd_find_state = cmdq_get_current(item);
    let mut target = cmd_find_state::default();
    let mut r#type: TargetKind = TargetKind::Pane;
    let mut flags: FindFlags = FindFlags::empty();
    let mut c: *mut client = cmdq_get_client(item);
    let mut c_loop: *mut client = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut msgtype_0: msgtype = msgtype(0);
    let mut uid: u32 = 0;
    if sessions_empty() != 0 {
        cmdq_error_fmt(item, |message| message.bytes(b"no sessions"));
        return Err(CmdError);
    }
    if c.is_null() {
        return Ok(CmdFlow::Normal);
    }
    if server_client_check_nested(c) != 0 {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"sessions should be nested with care, unset $TMUX to force")
        });
        return Err(CmdError);
    }
    if !tflag.is_null()
        && *tflag.offset(strcspn(tflag, b":.\0".as_ptr() as *const ::core::ffi::c_char) as isize) as i32
            != '\0' as i32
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
    if !wl.is_null() {
        if !wp.is_null() {
            let pane = &*wp;
            window_set_active_pane(pane.window(), wp, 1 as i32);
        }
        session_set_current(s, wl);
        if !wp.is_null() {
            cmd_find_from_winlink_pane(&mut *current, wl, wp, FindFlags::empty());
        } else {
            cmd_find_from_winlink(&mut *current, wl, FindFlags::empty());
        }
    }
    if !cflag.is_null() {
        let cwd = format_single_bytes(core, item, CStr::from_ptr(cflag).to_bytes(), c, s, wl, wp);
        (*s).cwd = Some(build_c_string_or_fatal(|value| value.bytes(&cwd)));
    }
    if !fflag.is_null() {
        server_client_set_flags(c, fflag);
    }
    if rflag != 0 {
        if (*c).flags & CLIENT_READONLY as u64 != 0 {
            uid = proc_get_peer_uid((*c).peer);
            if uid != getuid() {
                cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
                return Err(CmdError);
            }
        }
        (*c).flags |= (CLIENT_READONLY | CLIENT_IGNORESIZE) as u64;
    }
    (*c).last_session = (*c).session;
    if !(*c)
        .session
        .is_null()
    {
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
                c_loop = (*c_loop)
                    .entry
                    .tqe_next;
            }
        }
        if Eflag == 0 {
            environ_update(
                (*s).options,
                (*c).environ,
                (*s).environ
                    .as_mut(),
            );
        }
        server_client_set_session(c, s);
        if !cmdq_get_flags(item).contains(QueueStateFlags::REPEAT) {
            server_client_set_key_table(c, ptr::null());
        }
    } else {
        if server_client_open(c, &raw mut cause) != 0 as i32 {
            cmdq_error_fmt(item, |message| {
                message.bytes(b"open terminal failed: ");
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
            return Err(CmdError);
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
                c_loop = (*c_loop)
                    .entry
                    .tqe_next;
            }
        }
        if Eflag == 0 {
            environ_update(
                (*s).options,
                (*c).environ,
                (*s).environ
                    .as_mut(),
            );
        }
        server_client_set_session(c, s);
        server_client_set_key_table(c, ptr::null());
        if !(*c).flags & CLIENT_CONTROL as u64 != 0 {
            proc_send((*c).peer, msgtype::MSG_READY, -1 as i32, ptr::null(), 0 as usize);
        }
        events_fire_client(b"client-attached\0".as_ptr() as *const ::core::ffi::c_char, c);
        (*c).flags |= CLIENT_ATTACHED as u64;
    }
    if cfg_finished != 0 {
        cfg_show_causes(s);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_attach_session_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    // SAFETY: command arguments remain alive and immutable for this synchronous call.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let c_argument = |flag| {
        arguments
            .get(flag)
            .map(|value| build_c_string_or_fatal(|output| output.bytes(value)))
    };
    let c_pointer = |value: &Option<CString>| match value {
        Some(value) => value.as_ptr(),
        None => ptr::null(),
    };
    let target = c_argument(b't');
    let cwd = c_argument(b'c');
    let flags = c_argument(b'f');
    cmd_attach_session(
        io.core_handle(),
        item,
        c_pointer(&target),
        arguments.flag_count(b'd') as i32,
        arguments.flag_count(b'x') as i32,
        arguments.flag_count(b'r') as i32,
        c_pointer(&cwd),
        arguments.flag_count(b'E') as i32,
        c_pointer(&flags),
    )
}
