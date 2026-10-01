use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::command::arguments::Args;
use crate::command::arguments::{args_make_commands_now, args_make_commands_prepare};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
use crate::command::command_queues::CommandQueues;
use crate::format::format_single_from_target;
use crate::mux::model::ClientKey;
use crate::ui::status::status_message_set;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Weak;

use crate::geometry::Size;
use crate::process::job::{JobCallbacks, JobCommand, JobFlags, job_run};
use crate::runtime::identity::JobId;

pub use crate::command::arguments::PreparedCommandState;
pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};
struct IfShellState {
    cmd_if: Option<Box<PreparedCommandState>>,
    cmd_else: Option<Box<PreparedCommandState>>,
    client: Option<ClientKey>,
    cleanup: Weak<crate::app::core::CoreState>,
    item: Option<QueueItemId>,
}

impl Drop for IfShellState {
    fn drop(&mut self) {
        if let (Some(core), Some(client)) = (
            self.cleanup
                .upgrade(),
            self.client,
        ) {
            server_client_unref(&core, client);
        }
        drop(
            self.cmd_else
                .take(),
        );
        drop(
            self.cmd_if
                .take(),
        );
    }
}
use crate::command::cmd::CmdEntryFlags;
pub static cmd_if_shell_entry: CommandEntry = CommandEntry {
    name: c"if-shell",
    alias: Some(c"if"),
    args: ArgumentParseSpec {
        template: c"bFt:",
        lower: 2,
        upper: 3,
        cb: Some(cmd_if_shell_args_parse),
    },
    usage: c"[-bF] [-t target-pane] shell-command command [command]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_if_shell_exec,
};
fn cmd_if_shell_args_parse(
    _args: &Args,
    index: usize,
) -> Result<ArgumentParseKind, crate::command::arguments::ArgsError> {
    if index == 1 || index == 2 {
        return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING);
    }
    Ok(ArgumentParseKind::ARGS_PARSE_STRING)
}
fn cmd_if_shell_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let target = ctx.target();
    let count = arguments.count();
    let wait = arguments.flag_count(b'b') == 0;
    let shell_format = arguments
        .string(0)
        .expect("if-shell requires a shell command");
    let shell_command = format_single_from_target(ctx.core(), ctx.item_id(), shell_format);
    if arguments.flag_count(b'F') != 0 {
        let cmdlist = if !shell_command.is_empty() && shell_command[0] != b'0' {
            args_make_commands_now(ctx.core(), command, ctx.item_id(), 1, false)
        } else if count == 3 {
            args_make_commands_now(ctx.core(), command, ctx.item_id(), 2, false)
        } else {
            return Ok(CmdFlow::Normal);
        };
        let Some(cmdlist) = cmdlist else {
            return Err(CmdError);
        };
        let new_item = cmdq_get_command(cmdlist, Some(ctx.clone_state()));
        CommandQueues::new(ctx.core()).insert_after(ctx.item_id(), new_item);
        return Ok(CmdFlow::Normal);
    }
    let cmd_if = args_make_commands_prepare(ctx.core(), command, ctx.item_id(), 1, None, wait, false);
    let cmd_else = if count == 3 {
        Some(args_make_commands_prepare(ctx.core(), command, ctx.item_id(), 2, None, wait, false))
    } else {
        None
    };
    let (client, item) = if wait {
        (ctx.client_key(), Some(ctx.item_id()))
    } else {
        let queues = ctx
            .core()
            .command_queues();
        let (client, _) = queues
            .item(ctx.item_id())
            .target_keys();
        (client, None)
    };
    let state = Rc::new(RefCell::new(Some(IfShellState {
        cmd_if: Some(cmd_if),
        cmd_else,
        client,
        cleanup: ctx
            .core()
            .cleanup_token(),
        item,
    })));
    if let Some(client) = client {
        ctx.core()
            .with_registry_mut(|registry| registry.pin_client(client))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
    }
    let completion_state = Rc::clone(&state);
    let release_state = Rc::clone(&state);
    let cwd = server_client_get_cwd(ctx.core(), ctx.client_key(), target.session_key());
    let session = target.session_key();
    let job = job_run(
        ctx.io(),
        JobCommand::Shell(&shell_command),
        None,
        session,
        Some(&cwd),
        JobCallbacks {
            complete: Some(Box::new(move |job, callback_io| {
                cmd_if_shell_callback(job, &completion_state, callback_io)
            })),
            on_release: Some(Box::new(move || {
                let released = release_state
                    .borrow_mut()
                    .take();
                drop(released);
            })),
            ..JobCallbacks::default()
        },
        JobFlags::empty(),
        Size::default(),
    );
    if job.is_none() {
        ctx.error_fmt(|message| {
            message.bytes(b"failed to run command: ");
            message.bytes(&shell_command);
        });
        drop(state);
        return Err(CmdError);
    }
    if !wait {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}
fn cmd_if_shell_callback(
    job: JobId,
    state: &RefCell<Option<IfShellState>>,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let core = io.core();
    let status = io
        .jobs
        .status(job)
        .expect("a completing job is still registered");
    let (client, item, mut prepared) = {
        let mut state = state.borrow_mut();
        let state = state
            .as_mut()
            .expect("completing if-shell still owns its state");
        let prepared = if status & 0x7f != 0 || (status & 0xff00) >> 8 != 0 {
            state
                .cmd_else
                .take()
        } else {
            state
                .cmd_if
                .take()
        };
        (state.client, state.item, prepared)
    };
    if let Some(prepared) = &mut prepared {
        match prepared.commands(core, &[]) {
            Err(error) => {
                if let Some(item) = item {
                    CommandQueues::new(core)
                        .item(item)
                        .error_fmt(|message| {
                            message.bytes(
                                error
                                    .message()
                                    .to_bytes(),
                            )
                        });
                } else {
                    let error = error.capitalized_message();
                    status_message_set(core, client, -1, 1, 0, 0, |message| message.bytes(&error));
                }
            }
            Ok(cmdlist) if item.is_none() => {
                let new_item = cmdq_get_command(cmdlist, None);
                CommandQueues::new(core).append(client, new_item);
            }
            Ok(cmdlist) => {
                let item = item.expect("waiting if-shell has an item");
                let new_item = cmdq_get_command(
                    cmdlist,
                    Some(
                        CommandQueues::new(core)
                            .item(item)
                            .state(),
                    ),
                );
                CommandQueues::new(core).insert_after(item, new_item);
            }
        }
    }
    // Keep the selected state alive until the job releases both prepared commands, as before.
    if let Some(prepared) = prepared {
        let mut state = state.borrow_mut();
        let state = state
            .as_mut()
            .expect("completed if-shell still owns its state");
        if status & 0x7f != 0 || (status & 0xff00) >> 8 != 0 {
            state.cmd_else = Some(prepared);
        } else {
            state.cmd_if = Some(prepared);
        }
    }
    if let Some(item) = item {
        CommandQueues::new(core).continue_item(item);
    }
}
