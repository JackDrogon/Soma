//! Concrete borrow bundle for command execution, assembled once by the composition root.

use crate::client::ClientBorrow;
use crate::command::file_operations::FileOperations;
use crate::command::flow::run_shell::run_shell_store::RunShellStore;
use crate::command::flow::source_file::SourceFiles;
use crate::command::interaction::copy_jobs::CopyJobs;
use crate::command::queue::CommandState;
use crate::format::FormatBorrow;
use crate::mux::MuxBorrow;
use crate::server::ServerBorrow;
use crate::ui::UiBorrow;
use crate::ui::mode::list::tree_continuations::TreeContinuations;

/// Live server inputs plus the command-owned stores, without cell borrows, sampled policy or owner pins.
/// Copying this bundle shares the same references; each lower pack is stored once, inside `server`.
#[derive(Clone, Copy)]
pub struct CommandBorrow<'a> {
    server: ServerBorrow<'a>,
    run_shells: &'a RunShellStore,
    file_operations: &'a FileOperations,
    command_state: &'a CommandState,
    source_files: &'a SourceFiles,
    copy_jobs: &'a CopyJobs,
    tree_continuations: &'a TreeContinuations,
}

impl<'a> CommandBorrow<'a> {
    /// Assembles command inputs without borrowing stores or sampling policy.
    pub fn new(
        server: ServerBorrow<'a>,
        run_shells: &'a RunShellStore,
        file_operations: &'a FileOperations,
        command_state: &'a CommandState,
        source_files: &'a SourceFiles,
        copy_jobs: &'a CopyJobs,
        tree_continuations: &'a TreeContinuations,
    ) -> Self {
        Self {
            server,
            run_shells,
            file_operations,
            command_state,
            source_files,
            copy_jobs,
            tree_continuations,
        }
    }

    /// Returns the live server inputs.
    pub fn server(self) -> ServerBorrow<'a> {
        self.server
    }

    /// Returns the run-shell owner store.
    pub fn run_shells(self) -> &'a RunShellStore {
        self.run_shells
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
