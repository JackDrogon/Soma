//! Concrete borrow bundle for command execution, assembled once by the composition root.

use soma_client::client_borrow::ClientBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_mux::mux_borrow::MuxBorrow;
use soma_server::server_borrow::ServerBorrow;
use soma_ui::ui_borrow::UiBorrow;

use crate::pending::file_operation::FileOperations;
use crate::queue::command_state::CommandState;
use crate::queue::command_timers::CommandTimerView;
use crate::queue::executor::Executor;

/// Live server inputs plus the command-owned stores and the queue's handler bindings, without cell borrows,
/// sampled policy or owner pins. Copying this bundle shares the same references; each lower pack is stored once,
/// inside `server`.
#[derive(Clone, Copy)]
pub struct CommandBorrow<'a> {
    server: ServerBorrow<'a>,
    executor: &'a Executor,
    file_operations: &'a FileOperations,
    command_state: &'a CommandState,
}

/// What the composition root lends to build a `CommandBorrow`, named so the assembly point lists each input once.
pub struct CommandBorrowInit<'a> {
    /// Server services and lower-layer stores shared by command execution.
    pub server: ServerBorrow<'a>,
    /// Bindings used to dispatch commands, continuations and file events.
    pub executor: &'a Executor,
    /// Business continuations indexed by client file-transfer identity.
    pub file_operations: &'a FileOperations,
    /// Role-local source-file depth and pending if-shell completions.
    pub command_state: &'a CommandState,
}

impl<'a> CommandBorrow<'a> {
    /// Assembles command inputs without borrowing stores or sampling policy.
    pub fn new(init: CommandBorrowInit<'a>) -> Self {
        let CommandBorrowInit {
            server,
            executor,
            file_operations,
            command_state,
        } = init;
        Self {
            server,
            executor,
            file_operations,
            command_state,
        }
    }

    /// Returns the bindings the queue runs commands and owner continuations through.
    pub fn executor(self) -> &'a Executor {
        self.executor
    }

    /// Returns the live server inputs.
    pub fn server(self) -> ServerBorrow<'a> {
        self.server
    }

    /// Async command delays paired with the shared dispatch order and sampled turn time.
    pub fn command_timers(self) -> CommandTimerView<'a> {
        let mux = self.mux();
        self.command_state
            .timers()
            .view(
                mux.ranks(),
                mux.turn_time()
                    .now(),
            )
    }

    /// Returns the command file-operation owners.
    pub fn file_operations(self) -> &'a FileOperations {
        self.file_operations
    }

    /// Returns the command execution state.
    pub fn command_state(self) -> &'a CommandState {
        self.command_state
    }

    /// Projects the presentation pack held by the server bundle.
    pub fn ui(self) -> UiBorrow<'a> {
        self.server
            .ui()
    }

    /// Projects the model/process/screen pack without duplicating it in this bundle.
    pub fn mux(self) -> MuxBorrow<'a> {
        self.server
            .mux()
    }

    /// Projects live client storage and queue/output facilities.
    pub fn clients(self) -> ClientBorrow<'a> {
        self.server
            .clients()
    }

    /// Projects formatter inputs without sampling formats or their option policy.
    pub fn formats(self) -> FormatBorrow<'a> {
        self.server
            .formats()
    }
}
