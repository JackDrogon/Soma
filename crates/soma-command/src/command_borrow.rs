//! Concrete borrow bundle for command execution, assembled once by the composition root.

use soma_client::client_borrow::ClientBorrow;
use soma_format::format_borrow::FormatBorrow;
use soma_mux::mux_borrow::MuxBorrow;
use soma_server::server_borrow::ServerBorrow;
use soma_timer::timer_table::Timers;
use soma_ui::mode::list::tree_continuations::TreeContinuations;
use soma_ui::ui_borrow::UiBorrow;

use crate::pending::copy_job::CopyJobs;
use crate::pending::file_operation::FileOperations;
use crate::pending::run_shell::RunShellStore;
use crate::pending::run_shell_timer::RunShellTimers;
use crate::pending::source_file::SourceFiles;
use crate::queue::command_state::CommandState;
use crate::queue::executor::Executor;

/// Live server inputs plus the command-owned stores and the queue's handler bindings, without cell borrows,
/// sampled policy or owner pins. Copying this bundle shares the same references; each lower pack is stored once,
/// inside `server`.
#[derive(Clone, Copy)]
pub struct CommandBorrow<'a> {
    server: ServerBorrow<'a>,
    executor: &'a Executor,
    run_shells: &'a RunShellStore,
    file_operations: &'a FileOperations,
    command_state: &'a CommandState,
    source_files: &'a SourceFiles,
    copy_jobs: &'a CopyJobs,
    tree_continuations: &'a TreeContinuations,
}

/// What the composition root lends to build a `CommandBorrow`, named so the assembly point lists each input once.
pub struct CommandBorrowInit<'a> {
    /// Server services and lower-layer stores shared by command execution.
    pub server: ServerBorrow<'a>,
    /// Bindings used to dispatch commands, continuations and file events.
    pub executor: &'a Executor,
    /// Pending shell commands retained across job and timer events.
    pub run_shells: &'a RunShellStore,
    /// Business continuations indexed by client file-transfer identity.
    pub file_operations: &'a FileOperations,
    /// Role-local source-file depth and pending if-shell completions.
    pub command_state: &'a CommandState,
    /// Source-file operations retained until completion or cancellation.
    pub source_files: &'a SourceFiles,
    /// Copy-pipe jobs waiting for queued startup or cancellation.
    pub copy_jobs: &'a CopyJobs,
    /// Deferred tree-mode work retained across command-queue turns.
    pub tree_continuations: &'a TreeContinuations,
}

impl<'a> CommandBorrow<'a> {
    /// Assembles command inputs without borrowing stores or sampling policy.
    pub fn new(init: CommandBorrowInit<'a>) -> Self {
        let CommandBorrowInit {
            server,
            executor,
            run_shells,
            file_operations,
            command_state,
            source_files,
            copy_jobs,
            tree_continuations,
        } = init;
        Self {
            server,
            executor,
            run_shells,
            file_operations,
            command_state,
            source_files,
            copy_jobs,
            tree_continuations,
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

    /// Returns the run-shell owner store.
    pub fn run_shells(self) -> &'a RunShellStore {
        self.run_shells
    }

    /// The run-shell start timers with the role's shared rank issuer and the turn's time.
    pub fn run_shell_timers(self) -> RunShellTimers<'a> {
        let mux = self.mux();
        Timers::new(
            self.run_shells
                .timers(),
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

    /// Returns the pending source-file owners.
    pub fn source_files(self) -> &'a SourceFiles {
        self.source_files
    }

    /// Returns the pending copy-job owners.
    pub fn copy_jobs(self) -> &'a CopyJobs {
        self.copy_jobs
    }

    /// Returns the pending tree continuation owners.
    pub fn tree_continuations(self) -> &'a TreeContinuations {
        self.tree_continuations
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
