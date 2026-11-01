//! The bindings the queue runs commands and owner continuations through.

use soma_client::file::client_file::ClientFileEvent;
use soma_kernel::error::Result;
use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::{QueueFlow, QueueItemId};
use soma_language::command::Command;
use soma_language::command_id::CommandId;
use soma_queue::continuation::Continuation;
use soma_server::server_io::ServerIo;
use soma_ui::prompt::prompt::PromptResult;
use soma_ui::prompt::prompt_input::PromptFire;

use super::cmd_ctx::CmdCtx;
use crate::command_borrow::CommandBorrow;
use crate::pending::file_operation::FileOperation;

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
    file_event: fn(&mut FileOperation, CommandBorrow<'_>, ClientFileEvent<'_>) -> usize,
    prompt_input: PromptInputFn,
}

/// Interprets one prompt input taken from its owner (tmux `prompt_inputcb`).
type PromptInputFn = fn(CommandBorrow<'_>, Option<ClientKey>, &mut PromptFire) -> PromptResult;

impl Executor {
    /// Binds command dispatch, interaction continuation dispatch, command file callbacks and prompt input.
    pub const fn new(
        command: fn(CommandId, &Command, &mut CmdCtx<'_, '_>) -> CmdResult,
        continuation: fn(CommandBorrow<'_>, QueueItemId, Continuation, &mut ServerIo<'_>) -> CmdResult,
        file_event: fn(&mut FileOperation, CommandBorrow<'_>, ClientFileEvent<'_>) -> usize,
        prompt_input: PromptInputFn,
    ) -> Self {
        Self {
            command,
            continuation,
            file_event,
            prompt_input,
        }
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

    /// Runs the command's callback body for one client file event (tmux `file.c`'s `cb`).
    pub(crate) fn file_event(
        &self,
        operation: &mut FileOperation,
        command: CommandBorrow<'_>,
        event: ClientFileEvent<'_>,
    ) -> usize {
        (self.file_event)(operation, command, event)
    }
}
