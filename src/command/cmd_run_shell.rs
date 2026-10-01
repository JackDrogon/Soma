use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
pub use crate::command::cmd_find::FindState;
use crate::command::command_queues::CommandQueues;

use crate::platform::bytes::c_string_bytes;
use crate::platform::libc_str::strtod;
use std::ptr;

use std::time::Duration;

use bstr::BString;
use tokio::time::Instant;

use crate::command::arguments::Args;
use crate::command::arguments::args_make_commands_prepare;
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, Command};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_command};
pub use crate::format::FormatTree;
use crate::mux::PaneId;
use crate::mux::model::{ClientKey, RunShellKey};
use crate::mux::window::window_pane_set_mode;
use crate::ui::status::status_message_set;
use crate::ui::window_copy::{window_copy_add, window_view_mode};

use crate::geometry::Size;
use crate::process::job::{JobCallbacks, JobCommand, JobFlags, job_run};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::identity::JobId;

pub use crate::command::arguments::PreparedCommandState;

pub use crate::command::arguments::{ArgumentParseKind, ArgumentParseSpec};
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

pub struct RunShellState {
    client: Option<ClientKey>,
    command: Option<BString>,
    prepared: Option<Box<PreparedCommandState>>,
    cwd: BString,
    item: Option<QueueItemId>,
    target: FindState,
    pane: Option<PaneId>,
    flags: JobFlags,
}
use crate::command::cmd::CmdEntryFlags;
pub static cmd_run_shell_entry: CommandEntry = CommandEntry {
    name: c"run-shell",
    alias: Some(c"run"),
    args: ArgumentParseSpec {
        template: c"bd:Ct:Es:c:",
        lower: 0,
        upper: -1,
        cb: Some(cmd_run_shell_args_parse),
    },
    usage: c"[-bCE] [-c start-directory] [-d delay] [-t target-pane] [shell-command [argument ...]]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_run_shell_exec,
};
fn cmd_run_shell_args_parse(
    args: &Args,
    _index: usize,
) -> Result<ArgumentParseKind, crate::command::arguments::ArgsError> {
    if args.flag_count(b'C') != 0 {
        return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING);
    }
    Ok(ArgumentParseKind::ARGS_PARSE_STRING)
}
fn cmd_run_shell_print(core: &CoreState, key: RunShellKey, message: &[u8]) {
    let message = c_string_bytes(message);
    let (mut pane, item, client) = core.with_registry_mut(|registry| {
        let state = registry
            .run_shell_mut(key)
            .expect("printing run-shell is registered");
        let (pane, item, client) = (state.pane, state.item, state.client);
        (pane.and_then(|id| registry.pane_key_by_id(id)), item, client)
    });
    if pane.is_none() {
        if let Some(item) = item {
            CommandQueues::new(core)
                .item(item)
                .print_data(message);
            return;
        }
        pane = core.with_registry(|registry| {
            let client = client?;
            registry
                .client_current_window(client)?
                .active_key()
        });
        let mut fallback = FindState::default();
        if pane.is_none() && fallback.fill_from_nothing(core, FindFlags::empty()) {
            pane = fallback.pane_key();
        }
    }
    let Some(pane) = pane else { return };
    let view_mode_active = core.with_registry(|registry| {
        registry
            .pane(pane)
            .expect("output pane is registered")
            .current_mode_descriptor()
            .is_some_and(|descriptor| ptr::eq(descriptor, &window_view_mode))
    });
    if !view_mode_active {
        window_pane_set_mode(core, pane, None, &window_view_mode, None, None, None);
    }
    window_copy_add(core, pane, 1, |line| line.bytes(message));
}
fn cmd_run_shell_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let core = ctx.core();
    let target = *ctx.target();
    let wait = arguments.flag_count(b'b') == 0;
    let delay = arguments.get(b'd');
    let mut seconds_fraction = 0.;
    if let Some(delay) = delay {
        let (number, consumed) = strtod(delay);
        seconds_fraction = number;
        if consumed != c_string_bytes(delay).len() {
            ctx.error_fmt(|message| {
                message.bytes(b"invalid delay time: ");
                message.bytes(delay);
            });
            return Err(CmdError);
        }
    } else if arguments.count() == 0 {
        return Ok(CmdFlow::Normal);
    }
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| crate::fatalx!("run-shell deadline order exhausted"));
    let mut shell_command = None;
    let mut prepared = None;
    if arguments.flag_count(b'C') == 0 {
        if let Some(command) = arguments.string(0) {
            let mut tree = FormatTree::from_target(core, ctx.item_id());
            for index in 1..arguments.count() {
                let key = index.to_string();
                let argument = arguments
                    .string(index)
                    .expect("argument index is in range");
                tree.add(key.as_bytes(), |value| value.bytes(argument));
            }
            shell_command = Some(tree.expand(command));
        }
    } else {
        prepared = Some(args_make_commands_prepare(core, command, ctx.item_id(), 0, None, wait, true));
    }
    let pane = if arguments.flag_count(b't') != 0 {
        core.with_registry(|registry| {
            Some(
                registry
                    .pane(target.pane_key()?)?
                    .id,
            )
        })
    } else {
        None
    };
    let client = if wait {
        ctx.client_key()
    } else {
        ctx.target_client_key()
    };
    if let Some(client) = client {
        core.with_registry_mut(|registry| registry.pin_client(client))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
    }
    let cwd = if let Some(cwd) = arguments.get(b'c') {
        BString::from(cwd)
    } else {
        server_client_get_cwd(core, ctx.client_key(), target.session_key())
    };
    let mut flags = if wait { JobFlags::empty() } else { JobFlags::NOWAIT };
    if arguments.flag_count(b'E') != 0 {
        flags |= JobFlags::SHOWSTDERR;
    }
    if let Some(session) = target.session_key() {
        core.sessions()
            .pin(session, b"cmd_run_shell_exec");
    }
    let start_delay = if delay.is_none() {
        Duration::ZERO
    } else {
        // C casts the delay from double to time_t, truncating toward zero.
        let seconds = seconds_fraction as i64;
        let microseconds = ((seconds_fraction - seconds as f64) * f64::from(1_000_000u32)) as i64;
        let total_microseconds = (i128::from(seconds) * 1_000_000 + i128::from(microseconds)).max(0);
        let total_microseconds =
            u64::try_from(total_microseconds).unwrap_or_else(|_| crate::fatalx!("run-shell delay too large"));
        Duration::from_micros(total_microseconds)
    };
    let owner = Box::new(RunShellState {
        client,
        command: shell_command,
        prepared,
        cwd,
        item: wait.then_some(ctx.item_id()),
        target,
        pane,
        flags,
    });
    let key = core.with_registry_mut(|registry| {
        registry
            .try_insert_run_shell(owner)
            .unwrap_or_else(|_| crate::fatalx!("run-shell registry full"))
    });
    core.try_arm(
        DeadlineOwner::RunShell(key),
        DeadlineKind::RunShell,
        deadline_order,
        Instant::now() + start_delay,
    )
    .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    if !wait {
        return Ok(CmdFlow::Normal);
    }
    Ok(CmdFlow::Wait)
}

pub(crate) fn cmd_run_shell_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::RunShell(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::RunShell {
        return;
    }
    let exists = io
        .core()
        .with_registry_mut(|registry| {
            registry
                .run_shell_mut(key)
                .is_some()
        });
    if exists {
        cmd_run_shell_start(key, io);
    }
}

fn cmd_run_shell_start(key: RunShellKey, io: &mut crate::app::driver::IoContext<'_>) {
    let core = io.core();
    let (client, command, item, mut prepared, target, cwd, flags) = core.with_registry_mut(|registry| {
        let state = registry
            .run_shell_mut(key)
            .expect("due run-shell is registered");
        (
            state.client,
            state
                .command
                .clone(),
            state.item,
            state
                .prepared
                .take(),
            state.target,
            state
                .cwd
                .clone(),
            state.flags,
        )
    });
    if prepared.is_none() {
        let Some(command) = command else {
            if let Some(item) = item {
                CommandQueues::new(core).continue_item(item);
            }
            cmd_run_shell_free(core, key);
            return;
        };
        let cleanup = core.cleanup_token();
        if job_run(
            io,
            JobCommand::Shell(&command),
            None,
            target.session_key(),
            Some(&cwd),
            JobCallbacks {
                complete: Some(Box::new(move |job, io| cmd_run_shell_callback(job, key, io))),
                on_release: Some(Box::new(move || {
                    if let Some(core) = cleanup.upgrade() {
                        cmd_run_shell_free(&core, key);
                    }
                })),
                ..JobCallbacks::default()
            },
            flags,
            Size::default(),
        )
        .is_none()
        {
            if let Some(item) = item {
                CommandQueues::new(core)
                    .item(item)
                    .error_fmt(|message| {
                        message.bytes(b"failed to run command: ");
                        message.bytes(&command);
                    });
                CommandQueues::new(core).continue_item(item);
            } else {
                status_message_set(core, client, -1, 1, 0, 0, |message| {
                    message.bytes(b"failed to run command: ");
                    message.bytes(&command);
                });
            }
            cmd_run_shell_free(core, key);
        }
        return;
    }
    let prepared = prepared
        .as_mut()
        .expect("command-mode run-shell has a prepared argument");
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
            let item = item.expect("waiting run-shell has an item");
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
    if let Some(item) = item {
        CommandQueues::new(core).continue_item(item);
    }
    cmd_run_shell_free(core, key);
}
fn cmd_run_shell_callback(job: JobId, key: RunShellKey, io: &mut crate::app::driver::IoContext<'_>) {
    let core = io.core();
    let (item, command) = core.with_registry_mut(|registry| {
        let state = registry
            .run_shell_mut(key)
            .expect("completed run-shell is registered");
        (
            state.item,
            state
                .command
                .clone()
                .expect("a completed shell job has a command"),
        )
    });
    let mut retcode = 0;
    let output = io
        .jobs
        .take_output(job)
        .expect("a completing job is still registered");
    // Upstream: evbuffer_readline per line, then the unterminated tail only
    // when it is non-empty. Empty output prints nothing.
    let mut lines = output
        .split(|byte| *byte == b'\n')
        .peekable();
    while let Some(line) = lines.next() {
        if line.is_empty()
            && lines
                .peek()
                .is_none()
        {
            break;
        }
        cmd_run_shell_print(core, key, line);
    }
    let status = io
        .jobs
        .status(job)
        .expect("a completing job is still registered");
    if status & 0x7f == 0 {
        retcode = (status & 0xff00) >> 8;
        if retcode != 0 {
            let mut message = Vec::new();
            message.extend_from_slice(b"'");
            message.extend_from_slice(&command);
            message.extend_from_slice(b"' returned ");
            message.extend_from_slice(
                retcode
                    .to_string()
                    .as_bytes(),
            );
            cmd_run_shell_print(core, key, &message);
        }
    } else if ((status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
        retcode = status & 0x7f;
        let mut message = Vec::new();
        message.extend_from_slice(b"'");
        message.extend_from_slice(&command);
        message.extend_from_slice(b"' terminated by signal ");
        message.extend_from_slice(
            retcode
                .to_string()
                .as_bytes(),
        );
        cmd_run_shell_print(core, key, &message);
        retcode += 128;
    }
    if let Some(item) = item {
        let item_client = CommandQueues::new(core)
            .item(item)
            .client_key();
        if let Some(client) = item_client {
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client)
                    .expect("queued client is retained");
                if client
                    .session_key()
                    .is_none()
                {
                    client.retval = retcode;
                }
            });
        }
        CommandQueues::new(core).continue_item(item);
    }
}
fn cmd_run_shell_free(core: &CoreState, key: RunShellKey) {
    core.remove_deadline_owner(DeadlineOwner::RunShell(key));
    let (session, client) = core.with_registry_mut(|registry| {
        let state = registry
            .run_shell_mut(key)
            .expect("run-shell is registered until final free");
        (
            state
                .target
                .session_key(),
            state.client,
        )
    });
    if let Some(session) = session {
        core.sessions()
            .unpin(session, b"cmd_run_shell_free");
    }
    if let Some(client) = client {
        server_client_unref(core, client);
    }
    let owner = core
        .with_registry_mut(|registry| registry.remove_run_shell(key))
        .expect("run-shell registry entry disappeared before final free");
    drop(owner);
}
