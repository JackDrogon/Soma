use crate::app::server::{server_clients, server_proc};
pub use crate::app::server_client::Client;
use crate::app::server_client::{
    server_client_check_nested, server_client_detach, server_client_open, server_client_set_flags,
    server_client_set_key_table, server_client_set_session,
};
use crate::app::tmux::c_bytes;
pub use crate::command::cmd_find::FindState;
use std::ptr;

use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::events::{Notification, NotificationData, events_fire};
use crate::format::format_single;
pub use crate::mux::session::Session;

pub use crate::mux::window::{Pane, WinLink};
pub use crate::process::proc::MessageType;
use std::ffi::{CStr, CString};

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_find::{cmd_find_from_winlink, cmd_find_from_winlink_pane, find_target};
use crate::command::cmd_queue::{CmdCtx, QueueStateFlags};
use crate::config::cfg::{ConfigState, cfg_show_causes};
use crate::environment::environ_update;
use crate::mux::session::{session_set_current, sessions_empty};
use crate::mux::window::window_set_active_pane;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::{getuid, strcspn};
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
/// Attach either an explicit client or a new-session command's existing target.
pub(crate) unsafe fn cmd_attach_session(
    ctx: &CmdCtx<'_, '_>,
    mut tflag: *const ::core::ffi::c_char,
    mut dflag: i32,
    mut xflag: i32,
    mut rflag: i32,
    mut cflag: *const ::core::ffi::c_char,
    mut Eflag: i32,
    mut fflag: *const ::core::ffi::c_char,
) -> CmdResult {
    let core = ctx.core_handle();
    let current = ctx.current();
    let mut target = FindState::default();
    let mut r#type: TargetKind = TargetKind::Pane;
    let mut flags: FindFlags = FindFlags::empty();
    let mut c: *mut Client = ctx.client();
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut msgtype_0: MessageType = MessageType(0);
    let mut uid: u32 = 0;
    if sessions_empty() != 0 {
        ctx.error_fmt(|message| message.bytes(b"no sessions"));
        return Err(CmdError);
    }
    if c.is_null() {
        return Ok(CmdFlow::Normal);
    }
    if server_client_check_nested(c) {
        ctx.error_fmt(|message| message.bytes(b"sessions should be nested with care, unset $TMUX to force"));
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
    target = find_target(ctx.core(), ctx.item_id(), *current, tflag, r#type, flags)?;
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
        let cwd = format_single(core, ctx.item_id(), CStr::from_ptr(cflag).to_bytes(), c, s, wl, wp);
        (*s).cwd = Some(BString::from(c_string_bytes(&cwd)));
    }
    if !fflag.is_null() {
        server_client_set_flags(c, c_bytes!(fflag));
    }
    if rflag != 0 {
        if (*c)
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
        (*c).flags
            .insert(
                crate::app::server_client::ClientFlags::READ_ONLY
                    | crate::app::server_client::ClientFlags::IGNORE_SIZE,
            );
    }
    let previous_session = (&*c).session();
    (&mut *c).set_last_session(previous_session.as_ref());
    if !(*c)
        .session()
        .is_null()
    {
        if dflag != 0 || xflag != 0 {
            if xflag != 0 {
                msgtype_0 = MessageType::MSG_DETACHKILL;
            } else {
                msgtype_0 = MessageType::MSG_DETACH;
            }
            for c_loop in server_clients!(snapshot) {
                if !((*c_loop).session() != s || c == c_loop) {
                    server_client_detach(c_loop, msgtype_0);
                }
            }
        }
        if Eflag == 0 {
            environ_update(
                ctx.core()
                    .options((*s).option_owner()),
                &(*c).environ,
                (*s).environ
                    .as_mut(),
            );
        }
        server_client_set_session(c, s);
        if !ctx
            .flags()
            .contains(QueueStateFlags::REPEAT)
        {
            server_client_set_key_table(c, ptr::null());
        }
    } else {
        if let Err(cause) = server_client_open(c) {
            ctx.error_fmt(|message| {
                message.bytes(b"open terminal failed: ");
                message.bytes(&cause);
            });
            return Err(CmdError);
        }
        if dflag != 0 || xflag != 0 {
            if xflag != 0 {
                msgtype_0 = MessageType::MSG_DETACHKILL;
            } else {
                msgtype_0 = MessageType::MSG_DETACH;
            }
            for c_loop in server_clients!(snapshot) {
                if !((*c_loop).session() != s || c == c_loop) {
                    server_client_detach(c_loop, msgtype_0);
                }
            }
        }
        if Eflag == 0 {
            environ_update(
                ctx.core()
                    .options((*s).option_owner()),
                &(*c).environ,
                (*s).environ
                    .as_mut(),
            );
        }
        server_client_set_session(c, s);
        server_client_set_key_table(c, ptr::null());
        if !(*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
        {
            let _ = (*c).send(&mut *server_proc(), MessageType::MSG_READY, &[]);
        }
        events_fire(Notification::ClientAttached(NotificationData::for_client(&mut *c)));
        (*c).flags
            .insert(crate::app::server_client::ClientFlags::ATTACHED);
    }
    if core
        .state()
        .with_config_state(ConfigState::is_finished)
    {
        cfg_show_causes(s);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_attach_session_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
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
        ctx,
        c_pointer(&target),
        arguments.flag_count(b'd') as i32,
        arguments.flag_count(b'x') as i32,
        arguments.flag_count(b'r') as i32,
        c_pointer(&cwd),
        arguments.flag_count(b'E') as i32,
        c_pointer(&flags),
    )
}
