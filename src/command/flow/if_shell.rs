use crate::client::ClientView;
use crate::client::server_client_get_cwd;
use crate::command::CommandBorrow;
use crate::command::args::{args_make_commands_now, args_make_commands_prepare, commands, release_prepared};
use crate::kernel::model_key::{ClientPin, IfShellKey, SessionKey};
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::slots::SlotMap;

use crate::command::queue::CmdCtx;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::{CmdExec, CmdResult};
use crate::format::format_single_from_target;
use crate::kernel::error::{Error, Message, ProcessError, Result};
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::queue::{PreparedCommand, cmdq_get_command};
use crate::ui::status::status_message_plain;
use std::cell::RefCell;

use crate::process::{JobCommand, JobNotifications, JobOwner, JobSpec};

/// Command-owned branches and optional waiting queue item for `if-shell`, corresponding to
/// `cmd_if_shell_data` in `cmd-if-shell.c`. Retains a client pin until job release and owns prepared commands.
pub(crate) struct IfShellState {
    cmd_else: Option<Box<PreparedCommand>>,
    cmd_if: Option<Box<PreparedCommand>>,
    client: Option<ClientPin>,
    item: Option<QueueItemId>,
}

/// Owns prepared branches under typed keys before launch, through completion and explicit release.
#[derive(Default)]
pub(crate) struct IfShellCompletions {
    states: RefCell<SlotMap<IfShellKey, IfShellState>>,
}

impl IfShellCompletions {
    /// Registers the state before launch so startup failure can return its typed release fact too.
    fn insert(&self, state: IfShellState) -> IfShellKey {
        self.states
            .borrow_mut()
            .insert(state)
    }

    /// Copies or takes branch inputs before parsing, queue effects or pin release can reenter storage.
    fn with_state_mut<R>(&self, key: IfShellKey, update: impl FnOnce(&mut IfShellState) -> R) -> Option<R> {
        self.states
            .borrow_mut()
            .get_mut(key)
            .map(update)
    }
}

impl IfShellState {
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

pub(crate) const CMD_IF_SHELL_EXEC: CmdExec = cmd_if_shell_exec;
/// Executes `if-shell`, port of `cmd_if_shell_exec()` in `cmd-if-shell.c`.
/// Expands the condition in `-t` context; `-F` selects a branch directly, otherwise a shell job chooses
/// by exit status. `-b` runs without waiting; foreground jobs return `Wait`. Propagates branch parse
/// failures and reports job startup failure, retaining branch state and the client through completion.
fn cmd_if_shell_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: expand the condition before choosing format-only execution or a shell job.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let clients = command_pack.clients();
    let target = ctx.target();
    let count = arguments.count();
    let wait = arguments.flag_count(b'b') == 0;
    let shell_format = arguments
        .string(0)
        .expect("if-shell requires a shell command");
    let shell_command = format_single_from_target(command_pack.formats(), ctx.item_id(), shell_format);
    if arguments.flag_count(b'F') != 0 {
        let cmdlist = if !shell_command.is_empty() && shell_command[0] != b'0' {
            args_make_commands_now(command_pack, command, ctx.item_id(), 1, false)?
        } else if count == 3 {
            args_make_commands_now(command_pack, command, ctx.item_id(), 2, false)?
        } else {
            return Ok(QueueFlow::Normal);
        };
        let new_item = cmdq_get_command(cmdlist, Some(ctx.clone_state()));
        clients
            .admission()
            .insert_after(ctx.item_id(), new_item);
        return Ok(QueueFlow::Normal);
    }
    // Step 2: prepare both branches and retain their selected client before starting asynchronous work.
    let cmd_if = args_make_commands_prepare(command_pack, command, ctx.item_id(), 1, None, wait, false);
    let cmd_else = if count == 3 {
        Some(args_make_commands_prepare(command_pack, command, ctx.item_id(), 2, None, wait, false))
    } else {
        None
    };
    let (client, item) = if wait {
        (ctx.client_key(), Some(ctx.item_id()))
    } else {
        let queues = CommandQueues::new(command_pack);
        let (client, _) = queues
            .item(ctx.item_id())
            .target_keys();
        (client, None)
    };
    let state = IfShellState {
        cmd_if: Some(cmd_if),
        cmd_else,
        client: client.map(|client| {
            clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin client"))
        }),
        item,
    };
    let cwd = server_client_get_cwd(clients, ctx.client_key(), target.session_key());
    let session = target.session_key();
    // Step 3: register ownership before launch; success and failure both carry its typed release key.
    let key = command_pack
        .command_state()
        .if_shell_completions()
        .insert(state);
    launch_if_shell_job(shell_command, key, session, &cwd, ctx)?;
    if !wait {
        return Ok(QueueFlow::Normal);
    }
    Ok(QueueFlow::Wait)
}

/// Launches the registered branch owner; startup failure reports before explicitly releasing it.
/// # Errors
/// Returns the reported job-start failure, including the unchanged command bytes.
fn launch_if_shell_job(
    shell_command: bstr::BString,
    key: IfShellKey,
    session: Option<SessionKey>,
    cwd: &[u8],
    ctx: &mut CmdCtx<'_, '_>,
) -> Result<()> {
    let command = ctx.command_borrow();
    let job = ctx
        .io()
        .run_job(
            command.server(),
            JobSpec {
                owner: JobOwner::IfShell(key),
                session,
                cwd: Some(cwd),
                ..JobSpec::new(JobCommand::Shell(&shell_command))
            },
            JobNotifications::COMPLETE,
        );
    if let Err(released) = job {
        let error = Error::from(ProcessError::JobNotStarted {
            command: shell_command,
        });
        ctx.report(&error);
        crate::command::jobs::release(command, released);
        return Err(error);
    }
    Ok(())
}
/// Ports `cmd_if_shell_callback()` from `cmd-if-shell.c`.
/// Enqueues the successful or failing branch, reports preparation errors to the queue/status client,
/// and resumes a waiting item. Prepared branch state stays registered until explicit release.
pub(crate) fn cmd_if_shell_callback(status: i32, key: IfShellKey, command: CommandBorrow<'_>) {
    // Step 1: take the selected branch before parsing can reenter command state.
    let clients = command.clients();
    let owners = command
        .command_state()
        .if_shell_completions();
    let (client, item, mut prepared) = owners
        .with_state_mut(key, |state| {
            let prepared = if status & 0x7f != 0 || (status & 0xff00) >> 8 != 0 {
                state
                    .cmd_else
                    .take()
            } else {
                state
                    .cmd_if
                    .take()
            };
            (
                state
                    .client
                    .as_ref()
                    .map(ClientPin::client),
                state.item,
                prepared,
            )
        })
        .expect("completing if-shell is registered");
    // Step 2: insert the branch commands before resuming the waiting item.
    if let Some(prepared) = &mut prepared {
        match commands(command, prepared, &[]) {
            Err(error) => {
                if let Some(item) = item {
                    CommandQueues::new(command)
                        .item(item)
                        .report(&error);
                } else {
                    let error = error.capitalized_message();
                    status_message_plain(command.ui(), client, |message| message.bytes(&error));
                }
            }
            Ok(cmdlist) if item.is_none() => {
                let new_item = cmdq_get_command(cmdlist, None);
                clients
                    .admission()
                    .append(client, new_item);
            }
            Ok(cmdlist) => {
                let item = item.expect("waiting if-shell has an item");
                let new_item = cmdq_get_command(
                    cmdlist,
                    Some(
                        CommandQueues::new(command)
                            .item(item)
                            .state(),
                    ),
                );
                clients
                    .admission()
                    .insert_after(item, new_item);
            }
        }
    }
    // Keep the selected state alive until the job releases both prepared commands, as before.
    if let Some(prepared) = prepared {
        owners
            .with_state_mut(key, |state| {
                if status & 0x7f != 0 || (status & 0xff00) >> 8 != 0 {
                    state.cmd_else = Some(prepared);
                } else {
                    state.cmd_if = Some(prepared);
                }
            })
            .expect("completed if-shell is registered");
    }
    if let Some(item) = item {
        clients
            .queue()
            .continue_item(item);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::command::queue::cmdq_next;
    use crate::command::test_support::CommandFixture;
    use crate::command::test_support::root::clients::{
        register_test_client, register_test_client_with_session, session,
    };
    use crate::command::test_support::{IoFixture, run_role};
    use crate::kernel::DeferredFree;
    use crate::kernel::model_key::{ClientKey, SessionKey};
    use crate::language::ArgValue;
    use crate::language::CmdList;
    use crate::language::CommandSpec;
    use crate::language::test_support::{CMD_IF_SHELL_ENTRY, command_from_spec};
    use crate::mux::test_support::model_registry;
    use crate::server::ServerIo;
    use std::rc::Rc;

    static PREPARE_ENTRY: CommandSpec = CommandSpec {
        ..CMD_IF_SHELL_ENTRY
    };
    pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&PREPARE_ENTRY, |_, _| Ok(QueueFlow::Wait))];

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
        let args = CMD_IF_SHELL_ENTRY
            .args
            .parse(
                &mut [
                    ArgValue::from("if-shell"),
                    ArgValue::from("true"),
                    ArgValue::from("display-message branch"),
                ],
                b"if-shell",
                b"",
            )
            .unwrap();
        let mut list = CmdList::new(
            clients
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        );
        list.append(command_from_spec(&PREPARE_ENTRY, args, None, 0, Default::default()));
        let list = Rc::new(list);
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
            let owner = crate::command::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            crate::command::test_support::initialize_options(core.mux_borrow());
            let session = session(&core, b"if-shell-drop");
            // Restore the creation reference production sessions hold until destruction.
            assert_eq!(
                core.mux_borrow()
                    .with_registry_mut(|registry| model_registry::pin_session(registry, session)),
                Ok(1)
            );
            crate::command::test_support::link_window(core.server_borrow(), session, 0, b"branches");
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
                .insert(IfShellState {
                    cmd_if: Some(cmd_if),
                    cmd_else: Some(cmd_else),
                    client: Some(pin),
                    item: None,
                });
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
            crate::server::client_lifecycle::free_deferred(core.server_borrow(), client);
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
        with_state_fixture(|core, io, key, clients| {
            crate::process::job_kill_all(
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
            crate::command::jobs::release(core.command_borrow(), released);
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
        with_state_fixture(|core, _, key, clients| {
            drop(crate::process::JobReleased::new(JobOwner::IfShell(key)));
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

    #[test]
    fn released_key_cannot_resolve_a_replacement_owner() {
        with_state_fixture(|core, _, key, clients| {
            IfShellState::release(core.command_borrow(), key);
            assert_drop_trace(core, clients);
            let table = core
                .command_borrow()
                .command_state()
                .if_shell_completions();
            let replacement = table.insert(IfShellState {
                cmd_if: None,
                cmd_else: None,
                client: None,
                item: None,
            });
            assert_ne!(key, replacement);
            assert!(
                table
                    .with_state_mut(key, |_| ())
                    .is_none()
            );
            IfShellState::release(core.command_borrow(), replacement);
        });
    }
}
