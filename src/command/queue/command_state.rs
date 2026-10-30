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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::test_support::take_group;
    use crate::queue::{QueueOwner, QueueStore};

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
        assert_eq!(take_group(moved_store.list_groups()), 1);
        assert_eq!(take_group(moved_store.list_groups()), 2);
        assert_eq!(moved_store.take_item_number(), 1);
        assert_eq!(moved_store.take_item_number(), 2);
        assert_eq!(moved.begin_source_file(2), Some(1));
        assert_eq!(moved.begin_source_file(2), Some(2));
        assert_eq!(moved.begin_source_file(2), None);
        assert_eq!(moved.finish_source_file(), 1);
        assert_eq!(moved.finish_source_file(), 0);
    }

    mod owner_teardown {
        use crate::client::ClientView;
        use crate::command::test_support::root::clients::register_test_client;
        use crate::kernel::DeferredFree;
        use crate::ui::prompt::Prompt;
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::test_support as U;
        use std::cell::RefCell;
        use std::rc::Rc;

        /// Given an unpinned retained owner with a prompt, when deferred free runs,
        /// then owner callbacks run after removal with both registries and command state borrowable.
        #[test]
        fn deferred_free_drops_the_owner_outside_registry_and_command_guards() {
            let core = crate::command::test_support::test_core();
            let key = register_test_client(&core, b"deferred-drop");
            let log = Rc::new(RefCell::new(Vec::new()));
            let callback_core = core.shared_state();
            let callback_log = Rc::clone(&log);
            // A bare owner drop runs no prompt `on_free`; the prompt's capture release marks its drop.
            let callbacks = crate::command::test_support::root::prompt_release_witness(move || {
                assert!(
                    callback_core
                        .client_borrow()
                        .with_clients(|clients| {
                            clients
                                .client(key)
                                .is_none()
                        })
                );
                callback_core
                    .mux_borrow()
                    .with_registry(|_| ());
                let _ = callback_core
                    .command_borrow()
                    .command_state();
                assert_eq!(
                    callback_core
                        .ui_borrow()
                        .with_client_view(key, |_| ()),
                    None,
                    "view removed before drop"
                );
                callback_log
                    .borrow_mut()
                    .push("owner prompt capture released");
            });
            let ui = core.ui_borrow();
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(callbacks),
                    ..PromptOptions::default()
                },
            );
            ui.with_client_view_mut(key, |view| U::client_view::install_prompt(view, prompt))
                .unwrap();
            core.client_borrow()
                .with_clients_mut(|clients| assert!(clients.detach_client(key)));
            ClientView::new(core.client_borrow(), key).release();
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            assert!(
                log.borrow()
                    .is_empty()
            );

            crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);

            assert_eq!(*log.borrow(), ["owner prompt capture released"]);
            assert!(
                ui.views()
                    .take(key)
                    .is_none(),
                "companion can only be taken once"
            );
        }
    }
}
