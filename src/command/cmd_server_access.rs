pub use crate::app::server_client::Client;
use crate::app::tmux::c_bytes;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{getgrnam, getpwnam};
use bstr::BString;
use nix::unistd::{Gid, Uid};
use std::ptr;

use crate::app::server_acl::{
    ServerAclPrincipal, server_acl_allow, server_acl_allow_write, server_acl_deny, server_acl_deny_write,
    server_acl_find,
};
use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::format::format_single;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::{CommandEntry, CommandTargetSpec};

use crate::command::cmd::CmdEntryFlags;
pub static cmd_server_access_entry: CommandEntry = CommandEntry {
    name: c"server-access",
    alias: None,
    args: ArgumentParseSpec {
        template: c"adglrw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-adglrw] [-t target-pane] [user|group]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_CAN_FAIL,
    exec: cmd_server_access_exec,
};
fn cmd_server_access_deny(
    ctx: &CmdCtx<'_, '_>,
    principal: ServerAclPrincipal,
    r#type: &[u8],
    name: &[u8],
) -> CmdResult {
    if !server_acl_find(principal) {
        ctx.error_fmt(|message| {
            message.bytes(r#type);
            message.bytes(b" ");
            message.bytes(name);
            message.bytes(b" not found");
        });
        return Err(CmdError);
    }
    server_acl_deny(principal);
    Ok(CmdFlow::Normal)
}
unsafe fn cmd_server_access_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let c: *mut Client = ctx.target_client();
    let mut name = BString::default();
    let r#type: &[u8];
    let principal;
    if arguments.flag_count(b'l') != 0 {
        ctx.core()
            .display_acl(ctx.item_id());
        return Ok(CmdFlow::Normal);
    }
    if arguments.count() == 0 {
        ctx.error_fmt(|message| message.bytes(b"missing user or group argument"));
        return Err(CmdError);
    }
    let argument = format_single(
        ctx.core_handle(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("server-access requires a user or group"),
        c,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    );
    if arguments.flag_count(b'g') != 0 {
        r#type = b"group";
        let gr = getgrnam(build_c_string_or_fatal(|output| output.bytes(&argument)).as_ptr());
        if !gr.is_null() {
            principal = Some(ServerAclPrincipal::Group(Gid::from_raw((*gr).gr_gid)));
            name = BString::from(c_bytes!((*gr).gr_name));
        } else {
            principal = None;
        }
    } else {
        r#type = b"user";
        let pw = getpwnam(build_c_string_or_fatal(|output| output.bytes(&argument)).as_ptr());
        if !pw.is_null() {
            principal = Some(ServerAclPrincipal::User(Uid::from_raw((*pw).pw_uid)));
            name = BString::from(c_bytes!((*pw).pw_name));
        } else {
            principal = None;
        }
    }
    let Some(principal) = principal else {
        ctx.error_fmt(|message| {
            message.bytes(b"unknown ");
            message.bytes(r#type);
            message.bytes(b": ");
            message.bytes(&argument);
        });
        return Err(CmdError);
    };
    if matches!(principal, ServerAclPrincipal::User(uid) if uid.is_root() || uid == Uid::current()) {
        ctx.error_fmt(|message| {
            message.bytes(&name);
            message.bytes(b" owns the server, can't change access");
        });
        return Err(CmdError);
    }
    if arguments.flag_count(b'a') != 0 && arguments.flag_count(b'd') != 0 {
        ctx.error_fmt(|message| message.bytes(b"-a and -d cannot be used together"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'w') != 0 && arguments.flag_count(b'r') != 0 {
        ctx.error_fmt(|message| message.bytes(b"-r and -w cannot be used together"));
        return Err(CmdError);
    }
    if arguments.flag_count(b'd') != 0 {
        return cmd_server_access_deny(ctx, principal, r#type, &name);
    }
    if arguments.flag_count(b'a') != 0 {
        if server_acl_find(principal) {
            ctx.error_fmt(|message| {
                message.bytes(r#type);
                message.bytes(b" ");
                message.bytes(&name);
                message.bytes(b" is already added");
            });
            return Err(CmdError);
        }
        server_acl_allow(principal);
    } else if arguments.flag_count(b'r') != 0 || arguments.flag_count(b'w') != 0 {
        if !server_acl_find(principal) {
            server_acl_allow(principal);
        }
    }
    if arguments.flag_count(b'w') != 0 {
        if !server_acl_find(principal) {
            ctx.error_fmt(|message| {
                message.bytes(r#type);
                message.bytes(b" ");
                message.bytes(&name);
                message.bytes(b" not found");
            });
            return Err(CmdError);
        }
        server_acl_allow_write(principal);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'r') != 0 {
        if !server_acl_find(principal) {
            ctx.error_fmt(|message| {
                message.bytes(r#type);
                message.bytes(b" ");
                message.bytes(&name);
                message.bytes(b" not found");
            });
            return Err(CmdError);
        }
        server_acl_deny_write(principal);
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Normal)
}
