use std::result;
use std::time::Duration;

use bstr::BString;
use soma_client::client_view::server_client_get_cwd;
use soma_command::args::prepared_command_state::{args_make_commands_prepare, commands, release_prepared};
use soma_command::command_borrow::CommandBorrow;
use soma_command::pending::jobs;
use soma_command::pending::run_shell::{RunShellInit, RunShellState};
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_deadline::deadline_state::DueDeadline;
use soma_format::format_tree::FormatTree;
use soma_interaction::mode::entry::ModeEntry;
use soma_kernel::error::{CommandError, Error, Message, ProcessError, Result};
use soma_kernel::model_key::{ClientKey, RunShellKey, SessionKey};
use soma_kernel::queue_item::{QueueFlow, QueueItemId};
use soma_language::args::Args;
use soma_language::command::Command;
use soma_mux::session::sessions::Sessions;
use soma_mux::target_navigator::SessionChoice;
use soma_process::job::{JobFlags, JobNotifications, JobOwner, JobReleased};
use soma_process::job_launch::{JobCommand, JobSpec};
use soma_queue::prepared_command::PreparedCommand;
use soma_queue::queue_item_batch::cmdq_get_command;
use soma_server::server_io::ServerIo;
use soma_text::c_string::c_string_bytes;
use soma_text::float::parse_c_float;
use soma_ui::mode::copy::mode::{WINDOW_VIEW_MODE, window_copy_add};
use soma_ui::mode::modes::Modes;
use soma_ui::status::status_line::status_message_plain;
use tokio::time::Instant;

pub(crate) const CMD_RUN_SHELL_EXEC: CmdExec = cmd_run_shell_exec;
/// Ports `cmd_run_shell_print()` from `cmd-run-shell.c`.
/// Prints a NUL-terminated output line to the selected pane's view mode, the waiting queue, or a
/// fallback pane. Requires a registered request; silently discards output when no destination exists.
fn cmd_run_shell_print(command: CommandBorrow<'_>, key: RunShellKey, message: &[u8]) {
    let mux = command.mux();
    let message = c_string_bytes(message);
    let (pane, item, client) = command
        .run_shells()
        .with_registry_mut(|run_shells| {
            let state = run_shells
                .get_mut(key)
                .expect("printing run-shell is registered");
            (state.pane(), state.item(), state.client())
        });
    let mut pane = mux.with_registry_mut(|registry| pane.and_then(|id| registry.pane_key_by_id(id)));
    if pane.is_none() {
        if let Some(item) = item {
            CommandQueues::new(command)
                .item(item)
                .print_data(message);
            return;
        }
        pane = command
            .clients()
            .with_registry_and_clients(|models, clients| {
                let client = client?;
                clients
                    .client_current_window(models, client)?
                    .active_key()
            });
        if pane.is_none() {
            pane = mux.with_registry_mut(|registry| {
                registry
                    .targets()
                    .default_target(SessionChoice::MostRecent)?
                    .pane
            });
        }
    }
    let Some(pane) = pane else { return };
    let view_mode_active = Modes::new(command.ui()).is_current(pane, &WINDOW_VIEW_MODE);
    if !view_mode_active {
        ModeEntry::new(command).set_pane(pane, None, &WINDOW_VIEW_MODE, None, None, None);
    }
    window_copy_add(command.ui(), pane, true, |line| line.bytes(message));
}
/// Executes `run-shell`, port of `cmd_run_shell_exec()` in `cmd-run-shell.c`.
/// Schedules expanded shell text or `-C` commands using `-d` delay, `-c` cwd, `-t` output pane, and
/// `-E` stderr capture. Reports invalid delay syntax; `-b` returns immediately, otherwise waits while
/// retained client/session state survives the deadline and job callbacks.
fn cmd_run_shell_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    // Step 1: validate delay syntax before taking deadline order or retaining any owners.
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let clients = command_pack.clients();
    let target = *ctx.target();
    let wait = arguments.flag_count(b'b') == 0;
    let delay = arguments.get(b'd');
    let mut seconds_fraction = 0.;
    if let Some(delay) = delay {
        seconds_fraction = parse_run_shell_seconds(delay, ctx)?;
    } else if arguments.count() == 0 {
        return Ok(QueueFlow::Normal);
    }
    let deadline_order = mux
        .deadlines()
        .new_deadline_order();
    let mut shell_command = None;
    let mut prepared = None;
    // Step 2: prepare shell text or tmux commands before selecting and retaining their destinations.
    if arguments.flag_count(b'C') == 0 {
        shell_command = expand_run_shell_command(arguments, ctx);
    } else {
        prepared = Some(args_make_commands_prepare(command_pack, command, ctx.item_id(), 0, None, wait, true));
    }
    let pane = if arguments.flag_count(b't') != 0 {
        mux.with_registry(|registry| {
            let pane = registry.pane(target.pane_key()?)?;
            Some(pane.id())
        })
    } else {
        None
    };
    let client = if wait {
        ctx.client_key()
    } else {
        ctx.target_client_key()
    };
    let client = client.map(|client| {
        clients
            .with_clients_mut(|clients| clients.retain(client))
            .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client"))
    });
    let cwd = if let Some(cwd) = arguments.get(b'c') {
        FormatTree::from_target(command_pack.formats(), ctx.item_id()).expand(cwd)
    } else {
        server_client_get_cwd(clients, ctx.client_key(), target.session_key())
    };
    let mut flags = if wait { JobFlags::empty() } else { JobFlags::NOWAIT };
    if arguments.flag_count(b'E') != 0 {
        flags |= JobFlags::SHOWSTDERR;
    }
    if let Some(session) = target.session_key() {
        Sessions::new(mux).pin(session, b"cmd_run_shell_exec");
    }
    let start_delay = if delay.is_none() {
        Duration::ZERO
    } else {
        run_shell_delay(seconds_fraction)
    };
    // Step 3: register the retained request before arming the deadline that may start it.
    let owner = RunShellState::new(RunShellInit {
        client,
        command: shell_command,
        prepared,
        cwd,
        item: wait.then_some(ctx.item_id()),
        target,
        pane,
        flags,
    });
    let key = command_pack
        .run_shells()
        .with_registry_mut(|run_shells| run_shells.insert(owner));
    mux.deadlines()
        .arm(DeadlineOwner::RunShell(key), DeadlineKind::RunShell, deadline_order, Instant::now() + start_delay);
    Ok(if wait { QueueFlow::Wait } else { QueueFlow::Normal })
}

/// Validates delay syntax and reports its original bytes before deadline ordering or owner retention.
fn parse_run_shell_seconds(delay: &[u8], ctx: &CmdCtx<'_, '_>) -> Result<f64> {
    let Some(number) = parse_c_float(c_string_bytes(delay)) else {
        let error = Error::from(CommandError::ArgumentsDelayInvalid {
            value: BString::from(delay),
        });
        ctx.report(&error);
        return Err(error);
    };
    Ok(number)
}

/// Expands `cmd_run_shell_exec()`'s shell text after adding numbered positional format arguments.
/// No shell word means a delay-only request; expansion borrows the existing command and allocates no copy of it.
/// # Panics
/// The parser must have supplied text at every in-range positional index.
fn expand_run_shell_command(arguments: &Args, ctx: &CmdCtx<'_, '_>) -> Option<BString> {
    let shell_command = arguments.string(0)?;
    let command = ctx.command_borrow();
    let mut tree = FormatTree::from_target(command.formats(), ctx.item_id());
    for index in 1..arguments.count() {
        let key = index.to_string();
        let argument = arguments
            .string(index)
            .expect("argument index is in range");
        tree.add(key.as_bytes(), |value| value.bytes(argument));
    }
    Some(tree.expand(shell_command))
}

/// Converts the parsed delay using `cmd_run_shell_exec()`'s seconds-then-microseconds truncation.
/// Negative totals become immediate deadlines, preserving the existing runtime adaptation of C timers.
fn run_shell_delay(seconds_fraction: f64) -> Duration {
    // C casts the delay from double to time_t, truncating toward zero.
    let seconds = seconds_fraction as i64;
    let microseconds = ((seconds_fraction - seconds as f64) * f64::from(1_000_000u32)) as i64;
    let total_microseconds = (i128::from(seconds) * 1_000_000 + i128::from(microseconds)).max(0);
    let total_microseconds = u64::try_from(total_microseconds)
        .unwrap_or_else(|_| soma_platform::fatalx!("run-shell delay too large"));
    Duration::from_micros(total_microseconds)
}

/// Starts a still-registered run-shell request when its matching deadline is dispatched.
/// Unrelated deadlines and requests already removed from the registry have no effect.
pub fn cmd_run_shell_handle_deadline(command: CommandBorrow<'_>, io: &mut ServerIo<'_>, due: DueDeadline) {
    let DeadlineOwner::RunShell(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::RunShell {
        return;
    }
    let exists = command
        .run_shells()
        .with_registry_mut(|run_shells| {
            run_shells
                .get_mut(key)
                .is_some()
        });
    if exists {
        cmd_run_shell_start(command, key, io);
    }
}

/// Starts the registered delayed request: launches a shell job or enqueues prepared tmux commands.
/// Reports startup/parse failures, resumes foreground items, and removes requests that need no job;
/// a launched job retains the request until explicit owner release. Ports the upstream timer path.
fn cmd_run_shell_start(command: CommandBorrow<'_>, key: RunShellKey, io: &mut ServerIo<'_>) {
    // Step 1: take prepared commands out of storage before parsing or job callbacks can reenter it.
    let clients = command.clients();
    let mux = command.mux();
    let store = clients.queue();
    let (client, shell_command, item, mut prepared, target, cwd, flags) = command
        .run_shells()
        .with_registry_mut(|run_shells| {
            let state = run_shells
                .get_mut(key)
                .expect("due run-shell is registered");
            (
                state.client(),
                state
                    .command()
                    .cloned(),
                state.item(),
                state.take_prepared(),
                state.target(),
                state
                    .cwd()
                    .clone(),
                state.flags(),
            )
        });
    // Step 2: shell jobs retain their registered request until release, including foreground waits.
    let Some(prepared) = prepared.take() else {
        let Some(shell_command) = shell_command else {
            if let Some(item) = item {
                store.continue_item(item);
            }
            RunShellState::remove(mux.deadlines(), command, key);
            return;
        };
        if let Err(released) =
            launch_run_shell_job(command, key, &shell_command, target.session_key(), &cwd, flags, io)
        {
            let error = Error::from(ProcessError::JobNotStarted {
                command: shell_command,
            });
            if let Some(item) = item {
                CommandQueues::new(command)
                    .item(item)
                    .report(&error);
                store.continue_item(item);
            } else {
                status_message_plain(command.ui(), client, |message| message.bytes(&error.message()));
            }
            jobs::release(command, released);
        }
        return;
    };
    // Step 3: prepared tmux commands enqueue before continuation, then release the request synchronously.
    finish_prepared_run_shell(command, key, client, item, prepared);
}

/// Instantiates and enqueues prepared tmux commands before resuming the item and releasing both owners.
/// Parsing and reporting run outside the request store borrow and may reenter command execution.
fn finish_prepared_run_shell(
    command: CommandBorrow<'_>,
    key: RunShellKey,
    client: Option<ClientKey>,
    item: Option<QueueItemId>,
    mut prepared: Box<PreparedCommand>,
) {
    let clients = command.clients();
    let mux = command.mux();
    let admission = clients.admission();
    match commands(command, &mut prepared, &[]) {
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
            admission.append(client, new_item);
        }
        Ok(cmdlist) => {
            let item = item.expect("waiting run-shell has an item");
            let state = CommandQueues::new(command)
                .item(item)
                .state();
            let new_item = cmdq_get_command(cmdlist, Some(state));
            admission.insert_after(item, new_item);
        }
    }
    if let Some(item) = item {
        clients
            .queue()
            .continue_item(item);
    }
    RunShellState::remove(mux.deadlines(), command, key);
    release_prepared(command, prepared);
}

/// Starts `cmd_run_shell_timer()`'s job with a completion subscription and typed owner.
/// Failure returns release data; the caller reports and resumes its queue before consuming it.
fn launch_run_shell_job(
    command: CommandBorrow<'_>,
    key: RunShellKey,
    shell_command: &[u8],
    session: Option<SessionKey>,
    cwd: &[u8],
    flags: JobFlags,
    io: &mut ServerIo<'_>,
) -> result::Result<(), JobReleased> {
    io.run_job(
        command.server(),
        JobSpec {
            owner: JobOwner::RunShell(key),
            session,
            cwd: Some(cwd),
            flags,
            ..JobSpec::new(JobCommand::Shell(shell_command))
        },
        JobNotifications::COMPLETE,
    )
    .map(|_| ())
}
/// Ports `cmd_run_shell_callback()` from `cmd-run-shell.c`.
/// Prints sampled completed job output line-by-line, interprets raw wait-status bits for diagnostics and
/// the unattached foreground client's exit status, then continues its queue; job release removes the owner.
pub(crate) fn complete(command: CommandBorrow<'_>, output: &[u8], wait_status_bits: i32, key: RunShellKey) {
    let clients = command.clients();
    let (item, shell_command) = command
        .run_shells()
        .with_registry_mut(|run_shells| {
            let state = run_shells
                .get_mut(key)
                .expect("completed run-shell is registered");
            (
                state.item(),
                state
                    .command()
                    .cloned()
                    .expect("a completed shell job has a command"),
            )
        });
    let mut retcode = 0;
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
        cmd_run_shell_print(command, key, line);
    }
    if wait_status_bits & 0x7f == 0 {
        retcode = (wait_status_bits & 0xff00) >> 8;
        if retcode != 0 {
            let mut message = Vec::new();
            message.extend_from_slice(b"'");
            message.extend_from_slice(&shell_command);
            message.extend_from_slice(b"' returned ");
            message.extend_from_slice(
                retcode
                    .to_string()
                    .as_bytes(),
            );
            cmd_run_shell_print(command, key, &message);
        }
    } else if ((wait_status_bits & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
        retcode = wait_status_bits & 0x7f;
        let mut message = Vec::new();
        message.extend_from_slice(b"'");
        message.extend_from_slice(&shell_command);
        message.extend_from_slice(b"' terminated by signal ");
        message.extend_from_slice(
            retcode
                .to_string()
                .as_bytes(),
        );
        cmd_run_shell_print(command, key, &message);
        retcode += 128;
    }
    if let Some(item) = item {
        let item_client = CommandQueues::new(command)
            .item(item)
            .client_key();
        if let Some(client) = item_client {
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(client)
                    .expect("queued client is retained");
                if client
                    .session_key()
                    .is_none()
                {
                    client.set_exit_status(retcode);
                }
            });
        }
        clients
            .queue()
            .continue_item(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod release_witnesses {
        use std::rc::Rc;

        use soma_client::client_view::ClientView;
        use soma_command::queue::queues::cmdq_next;
        use soma_command::target::find_state::FindState;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_kernel::target::ResolvedTarget;
        use soma_process::job_registry;
        use soma_process::job_registry::JobRequest;
        use soma_queue::queue_owner::QueueOwner;
        use soma_queue::queue_state::QueueState;
        use soma_test_harness::local_runtime;

        use super::*;
        use crate::test_fixtures;
        use crate::test_fixtures::root::clients;
        use crate::test_fixtures::{CommandFixture, IoFixture};

        #[derive(Clone, Copy)]
        enum ReleasePath {
            Complete,
            Cancel,
            FailedLaunch,
            Shutdown,
        }

        #[test]
        fn release_witness_normal_completion() {
            release_witness("release_witness_normal_completion", ReleasePath::Complete);
        }

        #[test]
        fn release_witness_cancellation() {
            release_witness("release_witness_cancellation", ReleasePath::Cancel);
        }

        #[test]
        fn release_witness_failed_launch() {
            release_witness("release_witness_failed_launch", ReleasePath::FailedLaunch);
        }

        #[test]
        fn release_witness_shutdown() {
            release_witness("release_witness_shutdown", ReleasePath::Shutdown);
        }

        /// The final session/client releases witness owner removal without reading private mux counters.
        fn release_witness(name: &str, path: ReleasePath) {
            let test = format!("flow::run_shell::run_shell::tests::release_witnesses::{name}");
            test_fixtures::in_job_sandbox(&test, || {
                local_runtime::run_local(|| async {
                    // Step 1: retain the final session/client pins and block a real queue item.
                    let owner = Rc::new(CommandFixture::new());
                    let core = Rc::clone(&owner);
                    let command = core.command_borrow();
                    let clients = core.client_borrow();
                    let mux = core.mux_borrow();
                    test_fixtures::initialize_options(mux);
                    let session = test_fixtures::indexed_session(mux, b"job-release", 0, 0);
                    let sessions = Sessions::new(mux);
                    let client = clients::register_test_client(&core, b"job-release");
                    let pin = clients
                        .with_clients_mut(|clients| clients.retain(client))
                        .unwrap();
                    ClientView::new(clients, client).release();
                    clients.with_clients_mut(|clients| assert!(clients.detach_client(client)));
                    let item = clients
                        .admission()
                        .append(None, test_fixtures::waiting_command(clients));
                    let continued = Rc::new(QueueState::default());
                    clients
                        .admission()
                        .append(
                            None,
                            test_fixtures::recording_command(clients, Rc::clone(&continued), b"continued"),
                        );
                    let mut target = FindState::default();
                    target.import_target(ResolvedTarget {
                        session: Some(session),
                        ..ResolvedTarget::EMPTY
                    });
                    let state = RunShellState::new(RunShellInit {
                        client: Some(pin),
                        command: Some(BString::from(if matches!(path, ReleasePath::Complete) {
                            b":".as_slice()
                        } else {
                            b"exec sleep 30".as_slice()
                        })),
                        prepared: None,
                        cwd: BString::from(b"/"),
                        item: Some(item),
                        target,
                        pane: None,
                        flags: JobFlags::empty(),
                    });
                    let key = command
                        .run_shells()
                        .with_registry_mut(|shells| shells.insert(state));
                    let mut cutoff = core.deferred_free_turn_cutoff(64);
                    while core
                        .pop_deferred_free(&mut cutoff)
                        .is_some()
                    {}
                    let mut driver = IoFixture::start(owner).unwrap();
                    assert_eq!(cmdq_next(command, None, &mut driver.io_context()), 0);
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Global),
                        None
                    );
                    assert!(
                        sessions
                            .take_reclaimable_session(session)
                            .is_none()
                    );
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));

                    // Step 2: launch through the deadline entry and choose the existing terminal boundary.
                    if matches!(path, ReleasePath::FailedLaunch) {
                        job_registry::job_kill_all(
                            driver
                                .io_context()
                                .process_io()
                                .jobs_mut(),
                        );
                    }
                    let deadlines = mux.deadlines();
                    deadlines.arm(
                        DeadlineOwner::RunShell(key),
                        DeadlineKind::RunShell,
                        deadlines.new_deadline_order(),
                        Instant::now(),
                    );
                    let due = core
                        .pop_due(Instant::now(), core.deadline_revision_cutoff())
                        .unwrap();
                    cmd_run_shell_handle_deadline(command, &mut driver.io_context(), due);
                    if !matches!(path, ReleasePath::FailedLaunch) {
                        assert!(
                            command
                                .run_shells()
                                .with_registry_mut(|shells| shells.contains_key(key))
                        );
                        assert!(
                            sessions
                                .take_reclaimable_session(session)
                                .is_none()
                        );
                        assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
                        match path {
                            ReleasePath::Cancel => {
                                let mut io = driver.io_context();
                                let io = io.process_io();
                                let job = io
                                    .jobs()
                                    .ids()[0];
                                job_registry::apply_job_request(io.jobs_mut(), JobRequest::Close(job));
                                assert!(
                                    command
                                        .run_shells()
                                        .with_registry_mut(|shells| shells.contains_key(key))
                                );
                            }
                            ReleasePath::Shutdown => {
                                core.begin_shutdown();
                                job_registry::job_kill_all(
                                    driver
                                        .io_context()
                                        .process_io()
                                        .jobs_mut(),
                                );
                            }
                            ReleasePath::Complete => {}
                            ReleasePath::FailedLaunch => unreachable!(),
                        }
                        driver
                            .finish_jobs()
                            .await;
                    }

                    // Step 3: finalization releases session before client and only completion/failure resumes.
                    assert_eq!(
                        test_fixtures::recorded_runs(&continued, b"continued"),
                        0,
                        "continuation must not execute inline with release"
                    );
                    assert!(
                        !command
                            .run_shells()
                            .with_registry_mut(|shells| shells.contains_key(key))
                    );
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(0));
                    let mut cutoff = core.deferred_free_turn_cutoff(64);
                    assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Session(session)));
                    assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(client)));
                    assert_eq!(core.pop_deferred_free(&mut cutoff), None);
                    let completes = matches!(path, ReleasePath::Complete | ReleasePath::FailedLaunch);
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Global),
                        completes.then_some(item)
                    );
                    cmdq_next(command, None, &mut driver.io_context());
                    assert_eq!(test_fixtures::recorded_runs(&continued, b"continued"), usize::from(completes));
                    if !completes {
                        clients
                            .queue()
                            .continue_item(item);
                        cmdq_next(command, None, &mut driver.io_context());
                    }
                    // Queue target lookup still needs the indexed session before deferred reclamation.
                    assert!(
                        sessions
                            .take_reclaimable_session(session)
                            .is_some()
                    );
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            });
        }
    }
}
