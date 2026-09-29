use crate::command::cmd::cmd_get_args;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::CmdCtx;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::ui::prompt::PromptKind;
use crate::ui::prompt::{prompt_type_0, prompt_type_string};
use crate::ui::prompt_history::{PROMPT_NTYPES, prompt_history_clear, prompt_history_entries};
use std::ptr;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::CmdEntryFlags;
pub static cmd_show_prompt_history_entry: CommandEntry = CommandEntry {
    name: c"show-prompt-history",
    alias: Some(c"showphist"),
    args: ArgumentParseSpec {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_prompt_history_exec,
};
pub static cmd_clear_prompt_history_entry: CommandEntry = CommandEntry {
    name: c"clear-prompt-history",
    alias: Some(c"clearphist"),
    args: ArgumentParseSpec {
        template: c"T:",
        lower: 0,
        upper: 0,
        cb: None,
    },
    usage: c"[-T prompt-type]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::AFTER_HOOK,
    exec: cmd_show_prompt_history_exec,
};
unsafe fn cmd_show_prompt_history_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args((command as *const Command).cast_mut());
    let requested_type = arguments.get(b'T');
    let core = ctx.core_handle();
    if ptr::eq(command.entry(), &cmd_clear_prompt_history_entry) {
        if requested_type.is_none() {
            for history_type in 0..PROMPT_NTYPES {
                prompt_history_clear(core, PromptKind(history_type));
            }
        } else {
            let type_name = requested_type.expect("present type flag must have a value");
            let history_type = prompt_type_0(build_c_string_or_fatal(|output| output.bytes(type_name)).as_ptr());
            if history_type.0 == PromptKind::PROMPT_TYPE_INVALID.0 {
                ctx.error_fmt(|message| {
                    message.bytes(b"invalid type: ");
                    message.bytes(type_name);
                });
                return Err(CmdError);
            }
            prompt_history_clear(core, history_type);
        }
        return Ok(CmdFlow::Normal);
    }
    if requested_type.is_none() {
        for history_type in 0..PROMPT_NTYPES {
            let history_type = PromptKind(history_type);
            print_history_heading(ctx, prompt_type_string(history_type));
            for (index, value) in prompt_history_entries(core, history_type)
                .iter()
                .enumerate()
            {
                print_history_entry(ctx, index + 1, value);
            }
            ctx.print_data(b"");
        }
    } else {
        let type_name = requested_type.expect("present type flag must have a value");
        let history_type = prompt_type_0(build_c_string_or_fatal(|output| output.bytes(type_name)).as_ptr());
        if history_type.0 == PromptKind::PROMPT_TYPE_INVALID.0 {
            ctx.error_fmt(|message| {
                message.bytes(b"invalid type: ");
                message.bytes(type_name);
            });
            return Err(CmdError);
        }
        print_history_heading(ctx, prompt_type_string(history_type));
        for (index, value) in prompt_history_entries(core, history_type)
            .iter()
            .enumerate()
        {
            print_history_entry(ctx, index + 1, value);
        }
        ctx.print_data(b"");
    }
    Ok(CmdFlow::Normal)
}

unsafe fn print_history_heading(ctx: &CmdCtx<'_, '_>, typestr: *const ::core::ffi::c_char) {
    ctx.print_fmt(|message| {
        message.bytes(b"History for ");
        message.c_str(typestr);
        message.bytes(b":\n");
    });
}

fn print_history_entry(ctx: &CmdCtx<'_, '_>, position: usize, value: &[u8]) {
    ctx.print_fmt(|message| {
        // The history position was printed with `%d`, so it keeps its signed
        // reading of the unsigned counter.
        write!(message, "{}: ", position as i32);
        message.bytes(value);
    });
}
