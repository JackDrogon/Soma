use crate::command::flow::if_shell::IfShellCompletions;
use std::cell::Cell;

/// Command-domain execution state owned by one role root.
/// Owns active clientless source-file depth and if-shell completions.
pub struct CommandState {
    source_file_depth: Cell<usize>,
    if_shell_completions: IfShellCompletions,
}

impl CommandState {
    /// Borrows the role's owner store for pending if-shell completions.
    pub(crate) fn if_shell_completions(&self) -> &IfShellCompletions {
        &self.if_shell_completions
    }

    /// Creates idle role-local execution state with no pending completions.
    pub fn new() -> Self {
        Self {
            source_file_depth: Cell::new(0),
            if_shell_completions: IfShellCompletions::default(),
        }
    }

    /// Starts one clientless source-file chain and returns its active depth.
    /// At `limit`, returns `None` without changing the active depth.
    pub(crate) fn begin_source_file(&self, limit: usize) -> Option<usize> {
        let depth = Cell::get(&self.source_file_depth);
        if depth >= limit {
            return None;
        }
        let depth = depth + 1;
        Cell::set(&self.source_file_depth, depth);
        Some(depth)
    }

    /// Finishes the clientless source-file chain begun before asynchronous I/O.
    /// A successful `begin_source_file()` must precede this call; returns the remaining depth.
    pub(crate) fn finish_source_file(&self) -> usize {
        let depth = Cell::get(&self.source_file_depth) - 1;
        Cell::set(&self.source_file_depth, depth);
        depth
    }
}
