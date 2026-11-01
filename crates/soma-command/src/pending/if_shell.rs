use std::cell::RefCell;

use soma_client::client_view::ClientView;
use soma_kernel::model_key::{ClientPin, IfShellKey};
use soma_kernel::queue_item::QueueItemId;
use soma_queue::prepared_command::PreparedCommand;
use soma_slots::slot_map::SlotMap;

use crate::args::prepared_command_state::release_prepared;
use crate::command_borrow::CommandBorrow;

/// Command-owned branches and optional waiting queue item for `if-shell`, corresponding to
/// `cmd_if_shell_data` in `cmd-if-shell.c`. Retains a client pin until job release and owns prepared commands.
pub struct IfShellState {
    cmd_else: Option<Box<PreparedCommand>>,
    cmd_if: Option<Box<PreparedCommand>>,
    client: Option<ClientPin>,
    item: Option<QueueItemId>,
}

/// Owns prepared branches under typed keys before launch, through completion and explicit release.
#[derive(Default)]
pub struct IfShellCompletions {
    states: RefCell<SlotMap<IfShellKey, IfShellState>>,
}

impl IfShellCompletions {
    /// Registers the state before launch so startup failure can return its typed release fact too.
    pub fn insert(&self, state: IfShellState) -> IfShellKey {
        self.states
            .borrow_mut()
            .insert(state)
    }

    /// Copies or takes branch inputs before parsing, queue effects or pin release can reenter storage.
    pub fn with_state_mut<R>(&self, key: IfShellKey, update: impl FnOnce(&mut IfShellState) -> R) -> Option<R> {
        self.states
            .borrow_mut()
            .get_mut(key)
            .map(update)
    }
}

impl IfShellState {
    /// Captures the prepared branches, retained client and optional waiting item before job launch.
    pub fn new(
        cmd_if: Option<Box<PreparedCommand>>,
        cmd_else: Option<Box<PreparedCommand>>,
        client: Option<ClientPin>,
        item: Option<QueueItemId>,
    ) -> Self {
        Self {
            cmd_else,
            cmd_if,
            client,
            item,
        }
    }

    /// Lets completion take and restore the failing branch outside the store borrow.
    pub fn cmd_else_mut(&mut self) -> &mut Option<Box<PreparedCommand>> {
        &mut self.cmd_else
    }

    /// Lets completion take and restore the successful branch outside the store borrow.
    pub fn cmd_if_mut(&mut self) -> &mut Option<Box<PreparedCommand>> {
        &mut self.cmd_if
    }

    /// Borrows the retained client without transferring its pin.
    pub fn client(&self) -> Option<&ClientPin> {
        self.client
            .as_ref()
    }

    /// Returns the foreground item to resume after branch admission.
    pub fn item(&self) -> Option<QueueItemId> {
        self.item
    }

    /// Releases client, else branch and if branch in C order, then retires their lookup identity.
    pub(crate) fn release(command: CommandBorrow<'_>, key: IfShellKey) {
        // Step 1: take the retained branches without carrying a storage borrow across pin release.
        let owners = command
            .command_state()
            .if_shell_completions();
        let (client, cmd_else, cmd_if) = owners
            .with_state_mut(key, |state| {
                (
                    state
                        .client
                        .take(),
                    state
                        .cmd_else
                        .take(),
                    state
                        .cmd_if
                        .take(),
                )
            })
            .expect("released if-shell is registered");
        // Step 2: preserve client -> else -> if destruction before retiring the key.
        if let Some(client) = client {
            ClientView::new(command.clients(), client.client()).release_pin(client);
        }
        if let Some(prepared) = cmd_else {
            release_prepared(command, prepared);
        }
        if let Some(prepared) = cmd_if {
            release_prepared(command, prepared);
        }
        let owner = owners
            .states
            .borrow_mut()
            .remove(key)
            .expect("released if-shell is registered");
        drop(owner);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::rc::Rc;

    use soma_kernel::deferred_free::DeferredFree;
    use soma_kernel::model_key::{ClientKey, SessionKey};
    use soma_kernel::queue_item::QueueFlow;
    use soma_language::command_id::CommandId;
    use soma_process::job::{JobNotifications, JobOwner};
    use soma_process::job_launch::{JobCommand, JobSpec};
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_server::client_lifecycle;
    use soma_server::server_io::ServerIo;
    use soma_test_harness::local_runtime::run_local as run_role;

    use super::*;
    use crate::args::prepared_command_state::args_make_commands_prepare;
    use crate::queue::executor::Executor;
    use crate::queue::queues::cmdq_next;
    use crate::test_fixtures;
    use crate::test_fixtures::root::clients::{register_test_client, register_test_client_with_session};
    use crate::test_fixtures::{CommandFixture, IoFixture, catalogue_list, mock};

    static EXECUTOR: Executor = Executor::new(
        |id, command, context| match id {
            CommandId::IfShell => Ok(QueueFlow::Wait),
            _ => mock::command(id, command, context),
        },
        mock::continuation,
        mock::file_event,
        mock::prompt_input,
    );

    /// Prepares a real branch whose last retained client pin witnesses its destruction.
    fn prepared_branch(
        core: &CommandFixture,
        io: &mut ServerIo<'_>,
        session: SessionKey,
        name: &[u8],
    ) -> (Box<PreparedCommand>, ClientKey) {
        let clients = core.client_borrow();
        let command = core.command_borrow();
        let client = register_test_client_with_session(core, name, session);
        let list = catalogue_list(clients, &[b"if-shell", b"true", b"display-message branch"]);
        let queues = clients.admission();
        let item = queues.append(Some(client), cmdq_get_command(Rc::clone(&list), None));
        assert_eq!(cmdq_next(command, Some(client), io), 0);
        let prepared = args_make_commands_prepare(command, &list.commands()[0], item, 1, None, false, false);
        clients
            .queue()
            .continue_item(item);
        assert_eq!(cmdq_next(command, Some(client), io), 0);
        clients.with_clients_mut(|clients| assert!(clients.detach_client(client)));
        ClientView::new(clients, client).release();
        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
        (prepared, client)
    }

    fn with_state_fixture(check: impl FnOnce(&CommandFixture, &mut ServerIo<'_>, IfShellKey, [ClientKey; 3])) {
        run_role(|| async {
            let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
            let core = owner.shared_state();
            let clients = core.client_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let session = test_fixtures::indexed_session(core.mux_borrow(), b"if-shell-drop", 0, 0);
            test_fixtures::link_window(core.server_borrow(), session, 0, b"branches");
            let mut driver = IoFixture::start(owner).unwrap();
            let mut io = driver.io_context();
            let (cmd_if, if_client) = prepared_branch(&core, &mut io, session, b"if");
            let (cmd_else, else_client) = prepared_branch(&core, &mut io, session, b"else");
            let client = register_test_client(&core, b"state");
            let pin = clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap();
            ClientView::new(clients, client).release();
            clients.with_clients_mut(|clients| assert!(clients.detach_client(client)));
            let command = core.command_borrow();
            let state = command
                .command_state()
                .if_shell_completions()
                .insert(IfShellState::new(Some(cmd_if), Some(cmd_else), Some(pin), None));
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), None);
            check(&core, &mut io, state, [client, else_client, if_client]);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// Deferred-free enqueue order records the actual final pin release, not table emptiness.
    fn assert_drop_trace(core: &CommandFixture, clients: [ClientKey; 3]) {
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        let mut trace = Vec::new();
        while let Some(free) = core.pop_deferred_free(&mut cutoff) {
            trace.push(free);
        }
        eprintln!("TRACE if-shell release: {trace:?}");
        assert_eq!(trace, clients.map(DeferredFree::Client));
        for client in clients {
            assert_eq!(
                core.client_borrow()
                    .with_clients(|owners| owners.client_pins(client)),
                Some(0)
            );
            client_lifecycle::free_deferred(core.server_borrow(), client);
        }
    }

    #[test]
    fn release_unregisters_once_and_drops_client_else_if() {
        with_state_fixture(|core, _, key, clients| {
            let table = core
                .command_borrow()
                .command_state()
                .if_shell_completions();
            assert!(
                table
                    .with_state_mut(key, |_| ())
                    .is_some()
            );
            IfShellState::release(core.command_borrow(), key);
            assert!(
                table
                    .with_state_mut(key, |_| ())
                    .is_none()
            );
            assert_drop_trace(core, clients);
        });
    }

    #[test]
    fn failed_start_returns_release_without_running_completion() {
        use soma_process::job_registry;

        use crate::pending::jobs;
        with_state_fixture(|core, io, key, clients| {
            job_registry::job_kill_all(
                io.process_io()
                    .jobs_mut(),
            );
            let job = io.run_job(
                core.server_borrow(),
                JobSpec {
                    owner: JobOwner::IfShell(key),
                    ..JobSpec::new(JobCommand::Shell(b"true"))
                },
                JobNotifications::COMPLETE,
            );
            let released = job.expect_err("shutdown rejects launch");
            assert!(
                io.process_io()
                    .jobs()
                    .is_empty(),
                "failed launch cannot deliver completion"
            );
            let table = core
                .command_borrow()
                .command_state()
                .if_shell_completions();
            assert!(
                table
                    .with_state_mut(key, |_| ())
                    .is_some()
            );
            assert_eq!(
                clients.map(|client| core
                    .client_borrow()
                    .with_clients(|owners| owners.client_pins(client))),
                [Some(1); 3]
            );
            jobs::release(core.command_borrow(), released);
            assert_drop_trace(core, clients);
            assert!(
                io.process_io()
                    .jobs()
                    .is_empty(),
                "release cannot deliver completion"
            );
        });
    }

    #[test]
    fn release_fact_drop_has_no_cross_registry_side_effects() {
        use soma_process::job;
        with_state_fixture(|core, _, key, clients| {
            drop(job::JobReleased::new(JobOwner::IfShell(key)));
            assert_eq!(
                clients.map(|client| core
                    .client_borrow()
                    .with_clients(|owners| owners.client_pins(client))),
                [Some(1); 3]
            );
            IfShellState::release(core.command_borrow(), key);
            assert_drop_trace(core, clients);
        });
    }

    #[test]
    fn released_key_cannot_resolve_a_replacement_owner() {
        with_state_fixture(|core, _, key, clients| {
            IfShellState::release(core.command_borrow(), key);
            assert_drop_trace(core, clients);
            let table = core
                .command_borrow()
                .command_state()
                .if_shell_completions();
            let replacement = table.insert(IfShellState::new(None, None, None, None));
            assert_ne!(key, replacement);
            assert!(
                table
                    .with_state_mut(key, |_| ())
                    .is_none()
            );
            IfShellState::release(core.command_borrow(), replacement);
        });
    }

    #[test]
    fn table_drop_does_not_release_the_owner_client_through_the_root() {
        with_state_fixture(|core, _, key, clients| {
            let table = core
                .command_borrow()
                .command_state()
                .if_shell_completions();
            let owner = {
                let mut states = table
                    .states
                    .borrow_mut();
                states
                    .remove(key)
                    .unwrap()
            };
            let table = IfShellCompletions::default();
            table
                .states
                .borrow_mut()
                .insert(owner);
            drop(table);
            assert_eq!(
                clients.map(|client| core
                    .client_borrow()
                    .with_clients(|owners| owners.client_pins(client))),
                [Some(1); 3]
            );
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), None);
        });
    }
}
