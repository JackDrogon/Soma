use soma_client::client_view::server_client_get_cwd;
use soma_command::args::prepared_command_state::{args_make_commands_now, args_make_commands_prepare, commands};
use soma_command::command_borrow::CommandBorrow;
use soma_command::pending::if_shell::IfShellState;
use soma_command::pending::jobs;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_format::expander::format_single_from_target;
use soma_kernel::error::{Error, Message, ProcessError, Result};
use soma_kernel::model_key::{ClientPin, IfShellKey, SessionKey};
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_process::job::{JobNotifications, JobOwner};
use soma_process::job_launch::{JobCommand, JobSpec};
use soma_queue::queue_item_batch::cmdq_get_command;
use soma_ui::status::status_line::status_message_plain;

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
    let state = IfShellState::new(
        Some(cmd_if),
        cmd_else,
        client.map(|client| {
            clients
                .with_clients_mut(|clients| clients.retain(client))
                .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client"))
        }),
        item,
    );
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
        jobs::release(command, released);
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
                    .cmd_else_mut()
                    .take()
            } else {
                state
                    .cmd_if_mut()
                    .take()
            };
            (
                state
                    .client()
                    .map(ClientPin::client),
                state.item(),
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
                    *state.cmd_else_mut() = Some(prepared);
                } else {
                    *state.cmd_if_mut() = Some(prepared);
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
