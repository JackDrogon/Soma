use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::environment::Environment;
use crate::format::format_single_from_target;
use bstr::ByteSlice;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SET_ENVIRONMENT_ENTRY: CommandEntry = CommandEntry {
    name: c"set-environment",
    alias: Some(c"setenv"),
    args: ArgumentParseSpec {
        template: c"Fhgrt:u",
        lower: 1,
        upper: 2,
        cb: None,
    },
    usage: c"[-Fhgru] [-t target-session] variable [value]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Session,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_set_environment_exec,
};
fn cmd_set_environment_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let name = arguments
        .string(0)
        .expect("set-environment requires a variable name");
    if name.is_empty() {
        ctx.error_fmt(|message| message.bytes(b"empty variable name"));
        return Err(CmdError);
    }
    if name.contains(&b'=') {
        ctx.error_fmt(|message| message.bytes(b"variable name contains ="));
        return Err(CmdError);
    }
    let mut value = arguments.string(1);
    let expanded = if arguments.flag_count(b'F') != 0 {
        value.map(|value| format_single_from_target(ctx.core(), ctx.item_id(), value))
    } else {
        None
    };
    if let Some(expanded) = expanded.as_ref() {
        value = Some(expanded.as_bstr());
    }
    let unset = arguments.flag_count(b'u') != 0;
    let clear = arguments.flag_count(b'r') != 0;
    if unset && value.is_some() {
        ctx.error_fmt(|message| message.bytes(b"can't specify a value with -u"));
        return Err(CmdError);
    }
    if clear && value.is_some() {
        ctx.error_fmt(|message| message.bytes(b"can't specify a value with -r"));
        return Err(CmdError);
    }
    if !unset && !clear && value.is_none() {
        ctx.error_fmt(|message| message.bytes(b"no value specified"));
        return Err(CmdError);
    }

    let hidden = arguments.flag_count(b'h') != 0;
    let apply = |environment: &mut Environment| {
        if unset {
            environment.unset(name);
        } else if clear {
            environment.clear(name);
        } else {
            environment.set(name, value.expect("the value was checked"), hidden);
        }
    };
    if arguments.flag_count(b'g') != 0 {
        let state = ctx.core();
        apply(
            &mut state
                .global_environment()
                .borrow_mut(),
        );
        return Ok(CmdFlow::Normal);
    }
    let updated = target
        .session_key()
        .is_some_and(|session_key| {
            ctx.core()
                .with_registry_mut(|registry| {
                    let Some(session) = registry.session_mut(session_key) else {
                        return false;
                    };
                    apply(session.environ_mut());
                    true
                })
        });
    if !updated {
        if let Some(target_name) = arguments.get(b't') {
            ctx.error_fmt(|message| {
                message.bytes(b"no such session: ");
                message.bytes(target_name);
            });
        } else {
            ctx.error_fmt(|message| message.bytes(b"no current session"));
        }
        return Err(CmdError);
    }
    Ok(CmdFlow::Normal)
}
