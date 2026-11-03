use soma_command::args::prepared_command_state::args_make_commands_now;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CommandFailure, CommandResult};
use soma_command::queue::queues::CommandQueues;
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{Error, Result, UiError};
use soma_interaction::prompt::command_prompt::set_status_prompt;
use soma_language::command::Command;
use soma_turn::completion::Completion;
use soma_ui::prompt::continuation::{ConfirmBeforeState, PromptContinuation};
use soma_ui::prompt::prompt_flags::PromptFlags;
use soma_ui::prompt::prompt_kind::PromptKind;
use soma_ui::prompt::prompt_wait::PromptWait;
use soma_ui::status::prompt_spec::StatusPromptSpec;

/// Opens confirmation in the command's block, then waits only for the prompt to close.
pub(crate) const CONFIRM_BEFORE: CmdAsync = |cx| Box::pin(confirm_before(cx));

/// Prompt callbacks keep command insertion and exit-status updates at input delivery time.
async fn confirm_before(cx: CmdCx) -> CommandResult {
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

/// Executes `confirm-before`, port of `cmd_confirm_before_exec()` in `cmd-confirm-before.c`.
/// Parses commands before opening a single-key `-t` prompt with `-c` key, `-p` label, and `-y` default.
/// Invalid keys or command syntax fail; `-b` returns immediately, otherwise confirmation waits on the item.
fn open(ctx: &mut CmdCtx<'_, '_>) -> Result<Option<Completion<()>>> {
    // Step 1: preparation and validation still report inside the opening command block.
    let command: &Command = ctx.command();
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let wait = arguments.flag_count(b'b') == 0;
    let cmdlist = args_make_commands_now(command_pack, command, ctx.item_id(), 0, /* expand */ true)?;
    let queue_item = CommandQueues::new(command_pack).item(ctx.item_id());
    let (client, _) = queue_item.target_keys();
    let client_key = client.expect("target client missing model key");
    let mut state = ConfirmBeforeState {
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

    // Step 2: keep the configured confirmation policy with the input callback.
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

    // Step 3: the prompt owns closure; only the command owns the receiver it will await.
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
    let (waiting, closed) = if wait {
        let (waiting, closed) = PromptWait::new(ctx.item_id());
        (Some(waiting), Some(closed))
    } else {
        (None, None)
    };

    set_status_prompt(
        command_pack,
        client_key,
        spec,
        PromptContinuation::Confirm {
            client: client_key,
            state,
        },
        waiting,
    );
    Ok(closed)
}
