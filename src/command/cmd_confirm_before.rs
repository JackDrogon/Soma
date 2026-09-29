pub use crate::app::server_client::Client;
use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_now;
use crate::command::cmd::{CmdError, CmdFlow, CmdList, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
pub use crate::ui::prompt::{PromptKeyResult, PromptKind, PromptResult};
use std::ptr;
use std::rc::Rc;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::CommandTargetSpec;

use crate::command::cmd::cmd_get_args;
use crate::platform::bytes::build_c_string_or_fatal;
pub struct ConfirmBeforeState {
    pub core: crate::app::core::CoreHandle,
    pub item: Option<QueueItemId>,
    pub cmdlist: Rc<CmdList>,
    pub confirm_key: u8,
    pub default_yes: i32,
}
use crate::command::cmd::CmdEntryFlags;
pub const PROMPT_SINGLE: i32 = 0x1 as i32;

pub static cmd_confirm_before_entry: CommandEntry = CommandEntry {
    name: c"confirm-before",
    alias: Some(c"confirm"),
    args: ArgumentParseSpec {
        template: c"bc:p:t:y",
        lower: 1,
        upper: 1,
        cb: Some(cmd_confirm_before_args_parse),
    },
    usage: c"[-by] [-c confirm-key] [-p prompt] [-t target-client] command",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_T_FLAG,
    exec: cmd_confirm_before_exec,
};
fn cmd_confirm_before_args_parse(
    _args: *mut Args,
    _idx: u32,
    _cause: *mut *mut ::core::ffi::c_char,
) -> ArgumentParseKind {
    return ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
}
unsafe fn cmd_confirm_before_exec(
    command: &Command,
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let command_ptr = (command as *const Command).cast_mut();
    // SAFETY: command arguments remain alive and immutable for this synchronous handler.
    let arguments = &*cmd_get_args(command_ptr);
    let mut tc: *mut Client = ctx.target_client();
    let wait = (arguments.flag_count(b'b') == 0) as i32;
    let Some(cmdlist) = args_make_commands_now(ctx.core_handle(), command_ptr, ctx.item_id(), 0, 1) else {
        return Err(CmdError);
    };
    let mut cdata = Box::new(ConfirmBeforeState {
        core: ctx.core_handle(),
        item: None,
        cmdlist,
        confirm_key: 0,
        default_yes: 0,
    });
    if wait != 0 {
        cdata.item = Some(ctx.item_id());
    }
    cdata.default_yes = arguments.flag_count(b'y') as i32;
    if let Some(confirm_key) = arguments.get(b'c') {
        if confirm_key.len() == 1 && confirm_key[0] > 31 && confirm_key[0] < 127 {
            cdata.confirm_key = confirm_key[0];
        } else {
            ctx.error_fmt(|message| message.bytes(b"invalid confirm key"));
            return Err(CmdError);
        }
    } else {
        cdata.confirm_key = b'y';
    }
    let new_prompt = if let Some(prompt) = arguments.get(b'p') {
        build_c_string_or_fatal(|output| {
            output.bytes(prompt);
            output.bytes(b" ");
        })
    } else {
        let command_name = cdata
            .cmdlist
            .commands()
            .first()
            .expect("confirm-before command list is not empty")
            .entry()
            .name;
        build_c_string_or_fatal(|output| {
            output.bytes(b"Confirm '");
            output.bytes(command_name.to_bytes());
            output.bytes(b"'? (");
            output.bytes(&[cdata.confirm_key]);
            output.bytes(b"/n) ");
        })
    };
    let cdata = Box::into_raw(cdata);
    let client_key = (*tc)
        .model_key
        .expect("target client missing model key");
    ctx.core()
        .set_status_prompt(
            client_key,
            ctx.target(),
            new_prompt.as_ptr(),
            ptr::null(),
            Box::new(move |c, s, key| cmd_confirm_before_callback(c, cdata, s, key)),
            Some(Box::new(move || cmd_confirm_before_free(cdata))),
            PROMPT_SINGLE,
            PromptKind::PROMPT_TYPE_COMMAND,
        );
    if wait == 0 {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}
unsafe fn cmd_confirm_before_callback(
    mut c: *mut Client,
    cdata: *mut ConfirmBeforeState,
    mut s: *const ::core::ffi::c_char,
    _key: PromptKeyResult,
) -> PromptResult {
    let item = (*cdata).item;
    let core = (*cdata)
        .core
        .state();
    let mut retcode: i32 = 1 as i32;
    if !(*c)
        .flags
        .intersects(crate::app::server_client::ClientFlags::DEAD)
    {
        if !s.is_null() {
            if !(*s.offset(0isize) as i32 != (*cdata).confirm_key as i32
                && (*s.offset(0isize) as i32 != '\r' as i32 || (*cdata).default_yes == 0))
            {
                retcode = 0 as i32;
                if let Some(item) = item {
                    let new_item = cmdq_get_command(
                        Rc::clone(&(*cdata).cmdlist),
                        Some(
                            core.queue_item(item)
                                .state(),
                        ),
                    );
                    core.insert_after(item, new_item);
                } else {
                    let new_item = cmdq_get_command(Rc::clone(&(*cdata).cmdlist), None);
                    core.append(c, new_item);
                }
            }
        }
    }
    if let Some(item) = item {
        let item_client = core
            .queue_item(item)
            .client();
        if !item_client.is_null()
            && (*item_client)
                .session()
                .is_null()
        {
            (*item_client).retval = retcode;
        }
        core.continue_item(item);
    }
    return PromptResult::PROMPT_CLOSE;
}
unsafe fn cmd_confirm_before_free(cdata: *mut ConfirmBeforeState) {
    drop(Box::from_raw(cdata));
}
