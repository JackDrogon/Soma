use soma_command::args::prepared_command_state::args_make_commands_now;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{Error, UiError};
use soma_id::queue_item::QueueFlow;
use soma_interaction::prompt::command_prompt::set_status_prompt;
use soma_language::command::Command;
use soma_ui::prompt::continuation::{ConfirmBeforeState, PromptContinuation};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;
use soma_ui::status::prompt_spec::StatusPromptSpec;
pub(crate) const CMD_CONFIRM_BEFORE_EXEC: CmdExec = cmd_confirm_before_exec;
/// Executes `confirm-before`, port of `cmd_confirm_before_exec()` in `cmd-confirm-before.c`.
/// Parses commands before opening a single-key `-t` prompt with `-c` key, `-p` label, and `-y` default.
/// Invalid keys or command syntax fail; `-b` returns immediately, otherwise confirmation waits on the item.
fn cmd_confirm_before_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let wait = arguments.flag_count(b'b') == 0;
    let cmdlist = args_make_commands_now(command_pack, command, ctx.item_id(), 0, true)?;
    let queue_item = CommandQueues::new(command_pack).item(ctx.item_id());
    let (client, _) = queue_item.target_keys();
    let client_key = client.expect("target client missing model key");
    let mut state = ConfirmBeforeState {
        item: wait.then_some(ctx.item_id()),
        cmdlist,
        confirm_key: b'y',
        default_yes: arguments.flag_count(b'y') != 0,
    };
    if let Some(confirm_key) = arguments.get(b'c') {
        if confirm_key.len() != 1 || confirm_key[0] <= 31 || confirm_key[0] >= 127 {
            let error = Error::from(UiError::PromptConfirmKeyInvalid);
            ctx.report(&error);
            return Err(error);
        }
        state.confirm_key = confirm_key[0];
    }
    let new_prompt = if let Some(prompt) = arguments.get(b'p') {
        built_bytes(|output| {
            output.bytes(prompt);
            output.bytes(b" ");
        })
    } else {
        let first_command = state
            .cmdlist
            .commands()
            .first()
            .expect("confirm-before command list is not empty");
        let command_name = first_command
            .entry()
            .name;
        built_bytes(|output| {
            output.bytes(b"Confirm '");
            output.bytes(command_name.as_bytes());
            output.bytes(b"'? (");
            output.bytes(&[state.confirm_key]);
            output.bytes(b"/n) ");
        })
    };
    let target = ctx
        .target()
        .snapshot();
    let spec = StatusPromptSpec {
        target: Some(&target),
        message: Some(&new_prompt),
        input: None,
        flags: PromptFlags::SINGLE,
        kind: PromptKind::PROMPT_TYPE_COMMAND,
    };
    set_status_prompt(
        command_pack,
        client_key,
        spec,
        PromptContinuation::Confirm {
            client: client_key,
            state,
        },
        None,
    );
    Ok(if wait { QueueFlow::Wait } else { QueueFlow::Normal })
}
