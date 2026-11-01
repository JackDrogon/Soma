use soma_command::args::prepared_command_state::args_make_commands_prepare;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_interaction::prompt::command_prompt::{configure, install_command_prompt, prompt_destination_occupied};
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;

pub(crate) const CMD_COMMAND_PROMPT_EXEC: CmdExec = cmd_command_prompt_exec;

/// Executes `command-prompt`, port of `cmd_command_prompt_exec()` in `cmd-command-prompt.c`.
/// Opens `-t` status or `-P` pane prompts using `-p`/`-I`, literal `-l`, `-T` kind, input-mode flags,
/// `-C` no-freeze, and `-F` prepared-command expansion. Existing prompts do nothing; invalid kinds fail.
/// Foreground prompts wait with teardown continuation; `-b` or incremental `-i` returns immediately.
fn cmd_command_prompt_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: leave an occupied or unavailable destination alone before creating continuation ownership.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client = ctx.target_client_key();
    let target = ctx.target();
    let pane = if arguments.flag_count(b'P') != 0 {
        target.pane_key()
    } else {
        None
    };
    let pane_prompt = arguments.flag_count(b'P') != 0;
    if prompt_destination_occupied(command_pack, pane_prompt, pane, client) {
        return Ok(QueueFlow::Normal);
    }

    // Step 2: prepare commands and configure prompts; a failure continues the item and releases them here.
    let wait = arguments.flag_count(b'b') == 0 && arguments.flag_count(b'i') == 0;
    let mut data = CommandPromptState::new(
        args_make_commands_prepare(
            command_pack,
            command,
            ctx.item_id(),
            0,
            Some(b"%1"),
            wait,
            arguments.flag_count(b'F') != 0,
        ),
        PromptFlags::empty(),
        PromptKind::PROMPT_TYPE_COMMAND,
        pane,
        Vec::new(),
        0,
        Vec::new(),
    );
    let waiting_item = wait.then_some(ctx.item_id());
    if let Err(error) = configure(&mut data, command, ctx, pane_prompt) {
        if let Some(item) = waiting_item {
            command_pack
                .clients()
                .queue()
                .continue_item(item);
        }
        PromptContinuation::CommandPrompt(data).release(
            command_pack
                .clients()
                .pins(),
        );
        return Err(error);
    }

    // Step 3: transfer policy and teardown together only after all fallible preparation has succeeded.
    install_command_prompt(command_pack, target, data, client, waiting_item);
    Ok(if wait { QueueFlow::Wait } else { QueueFlow::Normal })
}
