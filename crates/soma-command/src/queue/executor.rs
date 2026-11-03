//! The bindings the queue runs commands and owner continuations through.

use std::future::Future;
use std::pin::Pin;
use std::result;

use soma_error::error::{Error, Result};
use soma_id::model_key::ClientKey;
use soma_id::queue_item::{QueueFlow, QueueItemId};
use soma_language::command::Command;
use soma_language::command_id::CommandId;
use soma_queue::continuation::Continuation;
use soma_server::server_io::ServerIo;
use soma_ui::prompt::prompt::PromptResult;
use soma_ui::prompt::prompt_input::PromptFire;

use super::cmd_ctx::CmdCtx;
use crate::command_borrow::CommandBorrow;
use crate::queue::cmd_cx::CmdCx;
use crate::queue::queue_item_handle::QueueItemHandle;

/// Separates a command's failure from whether its diagnostics have already been delivered.
#[derive(Debug)]
pub enum CommandFailure {
    /// The executor must report this failure once.
    Report(Error),
    /// The handler already reported its diagnostics; only the failure result remains.
    Reported(Error),
}

impl CommandFailure {
    /// Applies the handler's reporting policy without changing the queue's failure semantics.
    pub(super) fn report_if_needed(self, item: QueueItemHandle<'_>) -> Error {
        match self {
            Self::Report(error) => {
                item.report(&error);
                error
            }
            Self::Reported(error) => error,
        }
    }
}

impl From<Error> for CommandFailure {
    fn from(error: Error) -> Self {
        Self::Report(error)
    }
}

/// An async command's outcome, including responsibility for failure reporting.
pub type CommandResult = result::Result<(), CommandFailure>;

/// An owned waiting command, with role state borrowed only inside synchronous steps.
pub type CommandFuture = Pin<Box<dyn Future<Output = CommandResult>>>;

/// Builds a waiting command whose failure says whether the executor must report it.
pub type CmdAsync = fn(CmdCx) -> CommandFuture;

/// A handler binding kept outside the pure command metadata.
pub type CmdExec = fn(&Command, &mut CmdCtx<'_, '_>) -> CmdResult;

/// What a command handler gives back to the queue. Reporting a failure (tmux `cmdq_error`) is the handler's own
/// step; `Err` only fails the command (tmux `CMD_RETURN_ERROR`).
pub type CmdResult = Result<QueueFlow>;

/// The queue knows commands only by identity and owner work only by its closed `Continuation` value; the layer
/// that knows the commands supplies these bindings once, through `CommandBorrow` (tmux `cmd_entry->exec` and the
/// cmdq callback pointers).
pub struct Executor {
    command: fn(CommandId, &Command, &mut CmdCtx<'_, '_>) -> CmdResult,
    continuation: fn(CommandBorrow<'_>, QueueItemId, Continuation, &mut ServerIo<'_>) -> CmdResult,
    prompt_input: PromptInputFn,
    async_command: fn(CommandId) -> Option<CmdAsync>,
}

/// Interprets one prompt input taken from its owner (tmux `prompt_inputcb`).
type PromptInputFn = fn(CommandBorrow<'_>, Option<ClientKey>, &mut PromptFire) -> PromptResult;

impl Executor {
    /// Binds command dispatch, interaction continuation dispatch and prompt input.
    pub const fn new(
        command: fn(CommandId, &Command, &mut CmdCtx<'_, '_>) -> CmdResult,
        continuation: fn(CommandBorrow<'_>, QueueItemId, Continuation, &mut ServerIo<'_>) -> CmdResult,
        prompt_input: PromptInputFn,
    ) -> Self {
        Self {
            command,
            continuation,
            prompt_input,
            async_command: |_| None,
        }
    }

    /// Binds commands that wait as async handlers; the sync binding still serves every other command.
    pub const fn with_async(mut self, async_command: fn(CommandId) -> Option<CmdAsync>) -> Self {
        self.async_command = async_command;
        self
    }

    /// Selects an async handler before falling back to synchronous dispatch.
    pub(crate) fn async_command(&self, id: CommandId) -> Option<CmdAsync> {
        (self.async_command)(id)
    }

    /// Runs the prompt input callback for one input taken from its owner.
    pub fn prompt_input(
        &self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        fire: &mut PromptFire,
    ) -> PromptResult {
        (self.prompt_input)(command, client, fire)
    }

    /// Runs the handler bound to `id` after queue target resolution.
    pub(crate) fn command(&self, id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
        (self.command)(id, command, context)
    }

    /// Runs owner work the queue took from item storage; the queue's own continuations never come here.
    pub(crate) fn continuation(
        &self,
        command: CommandBorrow<'_>,
        id: QueueItemId,
        work: Continuation,
        io: &mut ServerIo<'_>,
    ) -> CmdResult {
        (self.continuation)(command, id, work, io)
    }
}

#[cfg(test)]
mod tests {
    use soma_error::error::CommandError;

    use super::*;

    #[test]
    fn propagated_errors_still_require_one_report() {
        let result: CommandResult = (|| {
            Err::<(), Error>(CommandError::TargetCurrentUnavailable.into())?;
            Ok(())
        })();
        assert!(matches!(result, Err(CommandFailure::Report(_))));
    }
}
