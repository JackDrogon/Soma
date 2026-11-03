use soma_command::args::prepared_command_state::args_make_commands_prepare;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CommandFailure, CommandResult};
use soma_error::error::Result;
use soma_interaction::prompt::command_prompt::{configure, install_command_prompt, prompt_destination_occupied};
use soma_language::command::Command;
use soma_turn::completion::Completion;
use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;
use soma_ui::prompt::prompt_wait::PromptWait;

/// Opens command-prompt in the command's block, then waits only for its last field or cancellation.
pub(crate) const COMMAND_PROMPT: CmdAsync = |cx| Box::pin(command_prompt(cx));

/// Input delivery performs substitutions and insertion before publishing closure.
async fn command_prompt(cx: CmdCx) -> CommandResult {
    let closed = cx
        .step(open)
        .await
        .map_err(CommandFailure::Reported)?;

    if let Some(closed) = closed {
        let _ = cx
            .wait(closed)
            .await;
    }

    Ok(())
}

/// Executes `command-prompt`, port of `cmd_command_prompt_exec()` in `cmd-command-prompt.c`.
/// Opens `-t` status or `-P` pane prompts using `-p`/`-I`, literal `-l`, `-T` kind, input-mode flags,
/// `-C` no-freeze, and `-F` prepared-command expansion. Existing prompts do nothing; invalid kinds fail.
/// Foreground prompts wait for closure; `-b` or incremental `-i` returns immediately.
fn open(ctx: &mut CmdCtx<'_, '_>) -> Result<Option<Completion<()>>> {
    // Step 1: leave an occupied or unavailable destination alone before creating continuation ownership.
    let command: &Command = ctx.command();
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
        return Ok(None);
    }

    // Step 2: a configuration failure releases prepared commands here without starting a wait.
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
    if let Err(error) = configure(&mut data, command, ctx, pane_prompt) {
        PromptContinuation::CommandPrompt(data).release(
            command_pack
                .clients()
                .pins(),
        );
        return Err(error);
    }

    // Step 3: transfer policy and teardown together only after all fallible preparation has succeeded.
    let (waiting, closed) = if wait {
        let (waiting, closed) = PromptWait::new(ctx.item_id());
        (Some(waiting), Some(closed))
    } else {
        (None, None)
    };

    install_command_prompt(command_pack, target, data, client, waiting);
    Ok(closed)
}
