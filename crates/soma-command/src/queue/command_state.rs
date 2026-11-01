use std::cell::Cell;

use crate::pending::if_shell::IfShellCompletions;

/// Command-domain execution state owned by one role root.
/// Owns active clientless source-file depth and if-shell completions.
pub struct CommandState {
    source_file_depth: Cell<usize>,
    if_shell_completions: IfShellCompletions,
}

impl CommandState {
    /// Borrows the role's owner store for pending if-shell completions.
    pub fn if_shell_completions(&self) -> &IfShellCompletions {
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

impl Default for CommandState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use soma_language::cmd_list::CmdList;
    use soma_queue::queue_owner::QueueOwner;
    use soma_queue::queue_store::QueueStore;

    use super::*;
    use crate::test_fixtures;

    #[test]
    fn queue_store_and_command_state_keep_global_queue_and_role_counters() {
        let store = QueueStore::new();
        let moved_store = Box::new(store);
        let state = CommandState::new();
        let moved = Box::new(state);

        assert!(moved_store.with_queue(QueueOwner::Global, |queue| {
            queue
                .items()
                .is_empty()
        }));
        let core = test_fixtures::test_core();
        for expected in [1, 2] {
            let mut list = CmdList::new(
                moved_store.list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            use soma_language::arg_value::ArgValue;
            use soma_language::catalogue::registration;
            registration::append_parsed(
                &mut list,
                &mut [ArgValue::from("kill-server")],
                None,
                0,
                Default::default(),
            )
            .unwrap();
            assert_eq!(list.commands()[0].group(), expected);
        }
        assert_eq!(moved_store.take_item_number(), 1);
        assert_eq!(moved_store.take_item_number(), 2);
        assert_eq!(moved.begin_source_file(2), Some(1));
        assert_eq!(moved.begin_source_file(2), Some(2));
        assert_eq!(moved.begin_source_file(2), None);
        assert_eq!(moved.finish_source_file(), 1);
        assert_eq!(moved.finish_source_file(), 0);
    }
}
