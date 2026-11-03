use std::cell::Cell;
use std::task::{Context, Poll};

use soma_client::client_view::ClientView;
use soma_mux::session::sessions::Sessions;
use soma_turn::release_queue::{ReleaseQueue, ReleaseSender};

use crate::command_borrow::CommandBorrow;
use crate::queue::command_pins::CommandRelease;
use crate::queue::command_tasks::CommandTasks;
use crate::queue::command_timers::CommandTimers;

/// Command-domain execution state owned by one role root.
/// Owns async task scopes, timer completions and deferred pin releases alongside legacy command owners.
pub struct CommandState {
    // Drop task futures/scopes before the release mailbox and timer signals; no role state re-entry.
    tasks: CommandTasks,
    // Outlives task destructors; queued facts drop without applying domain effects at shutdown.
    releases: ReleaseQueue<CommandRelease>,
    // Drops after tasks; weak timer records have no owner-release effects.
    timers: CommandTimers,
    source_file_depth: Cell<usize>,
}

impl CommandState {
    /// Borrows pending command admission and admitted task cancellation ownership.
    pub fn tasks(&self) -> &CommandTasks {
        &self.tasks
    }

    /// Borrows async command timer records before pairing them with the role's clock.
    pub(crate) fn timers(&self) -> &CommandTimers {
        &self.timers
    }

    /// Gives async guards a weak release destination, never a role reference.
    pub(super) fn release_sender(&self) -> ReleaseSender<CommandRelease> {
        self.releases
            .sender()
    }

    /// Applies guard releases only at the role's safe boundary, outside mailbox borrows.
    pub fn apply_releases(&self, command: CommandBorrow<'_>) {
        while let Some(release) = self
            .releases
            .pop()
        {
            match release {
                CommandRelease::Client(pin) => ClientView::new(command.clients(), pin.client()).release_pin(pin),
                CommandRelease::Session(session, reason) => Sessions::new(command.mux()).unpin(session, reason),
            }
        }
    }

    /// Wakes the role when destructors have submitted releases for the next safe boundary.
    pub fn poll_releases(&self, context: &mut Context<'_>) -> Poll<()> {
        self.releases
            .poll_ready(context)
    }

    /// Creates idle role-local execution state with no pending completions or jobs.
    pub fn new() -> Self {
        Self {
            tasks: CommandTasks::default(),
            releases: ReleaseQueue::default(),
            timers: CommandTimers::default(),
            source_file_depth: Cell::new(0),
        }
    }

    /// Starts one clientless source-file chain and returns its active depth.
    /// At `limit`, returns `None` without changing the active depth.
    pub fn begin_source_file(&self, limit: usize) -> Option<usize> {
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
    pub fn finish_source_file(&self) -> usize {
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
