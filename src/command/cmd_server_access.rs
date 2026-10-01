use crate::platform::account;
use nix::unistd::Uid;

use crate::app::server_acl::{ServerAcl, ServerAclPrincipal};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::format::FormatTree;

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
    if !ServerAcl::new(ctx.core()).contains(principal) {
        ctx.error_fmt(|message| {
            message.bytes(r#type);
            message.bytes(b" ");
            message.bytes(name);
            message.bytes(b" not found");
        });
        return Err(CmdError);
    }
    ServerAcl::new(ctx.core()).deny(principal);
    Ok(CmdFlow::Normal)
}
fn cmd_server_access_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    if arguments.flag_count(b'l') != 0 {
        ctx.core()
            .server_acl()
            .display(ctx.item_id());
        return Ok(CmdFlow::Normal);
    }
    if arguments.count() == 0 {
        ctx.error_fmt(|message| message.bytes(b"missing user or group argument"));
        return Err(CmdError);
    }
    let argument = FormatTree::expand_single(
        ctx.core(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("server-access requires a user or group"),
        ctx.target_client_key(),
        None,
        None,
        None,
    );
    let (r#type, principal) = if arguments.flag_count(b'g') != 0 {
        (
            b"group".as_slice(),
            account::group_by_name(&argument).map(|(gid, name)| (ServerAclPrincipal::Group(gid), name)),
        )
    } else {
        (
            b"user".as_slice(),
            account::user_by_name(&argument).map(|(uid, name)| (ServerAclPrincipal::User(uid), name)),
        )
    };
    let Some((principal, name)) = principal else {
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
        if ServerAcl::new(ctx.core()).contains(principal) {
            ctx.error_fmt(|message| {
                message.bytes(r#type);
                message.bytes(b" ");
                message.bytes(&name);
                message.bytes(b" is already added");
            });
            return Err(CmdError);
        }
        ServerAcl::new(ctx.core()).allow(principal);
    } else if arguments.flag_count(b'r') != 0 || arguments.flag_count(b'w') != 0 {
        if !ServerAcl::new(ctx.core()).contains(principal) {
            ServerAcl::new(ctx.core()).allow(principal);
        }
    }
    if arguments.flag_count(b'w') != 0 {
        if !ServerAcl::new(ctx.core()).contains(principal) {
            ctx.error_fmt(|message| {
                message.bytes(r#type);
                message.bytes(b" ");
                message.bytes(&name);
                message.bytes(b" not found");
            });
            return Err(CmdError);
        }
        ServerAcl::new(ctx.core()).set_read_only(principal, false);
        return Ok(CmdFlow::Normal);
    }
    if arguments.flag_count(b'r') != 0 {
        if !ServerAcl::new(ctx.core()).contains(principal) {
            ctx.error_fmt(|message| {
                message.bytes(r#type);
                message.bytes(b" ");
                message.bytes(&name);
                message.bytes(b" not found");
            });
            return Err(CmdError);
        }
        ServerAcl::new(ctx.core()).set_read_only(principal, true);
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Normal)
}
