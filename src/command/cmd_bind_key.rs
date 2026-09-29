use crate::command::arguments::Args;
use crate::command::cmd::{CmdError, CmdFlow, CmdList, CmdResult, Command};

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::arguments::ArgValue;
use crate::command::cmd::CmdEntryFlags;
use crate::command::cmd::cmd_get_args;
use crate::command::cmd_parse::cmd_parse_from_arguments;
use crate::config::key_bindings::key_bindings_add;
pub use crate::config::key_string::Key;
pub static cmd_bind_key_entry: CommandEntry = CommandEntry {
    name: c"bind-key",
    alias: Some(c"bind"),
    args: ArgumentParseSpec {
        template: c"nrN:T:",
        lower: 1,
        upper: -1,
        cb: Some(cmd_bind_key_args_parse),
    },
    usage: c"[-nr] [-T key-table] [-N note] key [command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_bind_key_exec,
};
fn cmd_bind_key_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> ArgumentParseKind {
    ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING
}
unsafe fn cmd_bind_key_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: the command owns its arguments for the duration of this synchronous handler.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let note = arguments.get(b'N');
    let count = arguments.count();
    let key_name = arguments
        .string(0)
        .expect("bind-key requires a key");
    let key = Key::from_name(key_name).unwrap_or(Key::UNKNOWN);
    if key == Key::NONE || key == Key::UNKNOWN {
        ctx.error_fmt(|message| {
            message.bytes(b"unknown key: ");
            message.bytes(key_name);
        });
        return Err(CmdError);
    }
    let table_name: &[u8] = if let Some(table_name) = arguments.get(b'T') {
        table_name.as_ref()
    } else if arguments.flag_count(b'n') != 0 {
        b"root"
    } else {
        b"prefix"
    };
    let repeat = arguments.flag_count(b'r') != 0;
    let command_list = if count == 1 {
        None
    } else if count == 2
        && let Some(ArgValue::Commands {
            list,
            ..
        }) = arguments.value(1)
    {
        // The binding shares the block's list with this command.
        Some(std::rc::Rc::clone(list))
    } else {
        let parsed = if count == 2 {
            let command = arguments
                .string(1)
                .expect("second argument exists");
            CmdList::parse(command, None)
        } else {
            cmd_parse_from_arguments(&arguments.values()[1..], std::ptr::null_mut())
        };
        match parsed {
            Ok(list) => Some(list),
            Err(error) => {
                let error_message = error.message();
                ctx.error_fmt(|message| message.bytes(error_message.to_bytes()));
                return Err(CmdError);
            }
        }
    };
    key_bindings_add(table_name, key, note.map(AsRef::as_ref), repeat, command_list);
    Ok(CmdFlow::Normal)
}
